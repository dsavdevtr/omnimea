//! Port forwarding over an SSH session (docs/records.md, `tunnel`): local (-L), remote (-R) and
//! dynamic SOCKS5 (-D), with live traffic counters.

use crate::ssh::{Error, Session, number, text};
use russh::ChannelOpenFailure;
use russh::client::{ChannelOpenHandle, Msg};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Local,
    Remote,
    Dynamic,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub kind: Kind,
    /// Where to listen: here for local and dynamic, on the server for remote.
    pub bind_address: String,
    /// 0 picks a free port; `Tunnel::port` tells which.
    pub bind_port: u16,
    /// Where to connect: from the server for local, from here for remote. None for dynamic.
    pub target: Option<(String, u16)>,
}

impl Rule {
    /// Rule from a `tunnel` record.
    pub fn from_record(fields: &BTreeMap<String, Value>) -> Result<Rule, Error> {
        let name = text(fields, "name").unwrap_or("tunnel");
        let bad = |what: &str| Error::Config(format!("{name}: {what}"));
        let port = |f: &str| -> Result<Option<u16>, Error> {
            number(fields, f, name)?.map(u16::try_from).transpose().map_err(|_| bad(&format!("bad {f}")))
        };
        let kind = match text(fields, "type") {
            Some("local") => Kind::Local,
            Some("remote") => Kind::Remote,
            Some("dynamic") => Kind::Dynamic,
            _ => return Err(bad("type must be local, remote or dynamic")),
        };
        let target = match (kind, text(fields, "target_host"), port("target_port")?) {
            (Kind::Dynamic, ..) => None,
            (_, Some(h), Some(p)) => Some((h.to_string(), p)),
            _ => return Err(bad("needs target_host and target_port")),
        };
        Ok(Rule {
            kind,
            bind_address: text(fields, "bind_address").unwrap_or("127.0.0.1").to_string(),
            bind_port: port("bind_port")?.ok_or_else(|| bad("needs bind_port"))?,
            target,
        })
    }
}

/// Live counters for the tunnels screen.
#[derive(Debug, Default)]
pub struct Stats {
    /// Bytes from the local side into the SSH connection.
    pub sent: AtomicU64,
    /// Bytes from the SSH connection to the local side.
    pub received: AtomicU64,
    pub active: AtomicU64,
    pub total: AtomicU64,
    pub failed: AtomicU64,
    last_error: Mutex<Option<String>>,
}

impl Stats {
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap().clone()
    }
    fn fail(&self, e: impl std::fmt::Display) {
        self.failed.fetch_add(1, Relaxed);
        *self.last_error.lock().unwrap() = Some(e.to_string());
    }
}

/// Counts one connection as active while alive.
struct Active(Arc<Stats>);

impl Active {
    fn new(stats: &Arc<Stats>) -> Active {
        stats.total.fetch_add(1, Relaxed);
        stats.active.fetch_add(1, Relaxed);
        Active(stats.clone())
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Relaxed);
    }
}

pub(crate) struct RemoteForward {
    target: (String, u16),
    stats: Arc<Stats>,
    /// Dropped (and so aborted) when the forward stops.
    conns: JoinSet<()>,
}

/// Remote forwards of one connection by the port the server listens on.
pub(crate) type Forwards = Arc<Mutex<HashMap<u32, RemoteForward>>>;

/// The server opened a channel for a connection to `port`: connect to the forward's target here.
/// Gives the reply back when no forward of ours listens on `port`, for the caller to refuse.
pub(crate) fn forwarded(
    forwards: &Forwards,
    port: u32,
    channel: russh::Channel<Msg>,
    reply: ChannelOpenHandle,
) -> Option<ChannelOpenHandle> {
    let mut map = forwards.lock().unwrap();
    let Some(fw) = map.get_mut(&port) else { return Some(reply) };
    while fw.conns.try_join_next().is_some() {} // forget finished connections
    let (target, stats) = (fw.target.clone(), fw.stats.clone());
    // Connect before confirming, like OpenSSH, without holding up the session loop.
    fw.conns.spawn(async move {
        let _active = Active::new(&stats);
        match TcpStream::connect((target.0.as_str(), target.1)).await {
            Ok(local) => {
                reply.accept().await;
                if let Err(e) = pump(local, channel.into_stream(), &stats).await {
                    stats.fail(e);
                }
            }
            Err(e) => {
                stats.fail(format!("{}:{}: {e}", target.0, target.1));
                reply.reject(ChannelOpenFailure::ConnectFailed).await;
            }
        }
    });
    None
}

/// A running tunnel. Dropping it stops it; `stop` also waits until the port is free again.
pub struct Tunnel {
    pub rule: Rule,
    /// The port actually listened on (differs from the rule when it asked for 0).
    pub port: u16,
    pub stats: Arc<Stats>,
    listener: Option<JoinHandle<()>>,
    session: Arc<Session>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        if let Some(task) = &self.listener {
            task.abort();
        }
        if self.rule.kind == Kind::Remote
            && self.session.forwards().lock().unwrap().remove(&u32::from(self.port)).is_some()
        {
            // Dropped without `stop`: still ask the server to stop listening, if a runtime is around.
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                let (session, address, port) =
                    (self.session.clone(), self.rule.bind_address.clone(), u32::from(self.port));
                rt.spawn(async move { session.handle().cancel_tcpip_forward(address, port).await });
            }
        }
    }
}

impl Tunnel {
    pub async fn stop(mut self) -> Result<(), Error> {
        if let Some(task) = self.listener.take() {
            task.abort();
            let _ = task.await; // the listener is closed once the task is gone
        }
        if self.rule.kind == Kind::Remote {
            self.session.forwards().lock().unwrap().remove(&u32::from(self.port));
            self.session.handle().cancel_tcpip_forward(self.rule.bind_address.as_str(), u32::from(self.port)).await?;
        }
        Ok(())
    }
}

pub async fn start(session: &Arc<Session>, rule: Rule) -> Result<Tunnel, Error> {
    let stats = Arc::new(Stats::default());
    let (port, listener) = match rule.kind {
        Kind::Local | Kind::Dynamic => {
            let addr = (rule.bind_address.as_str(), rule.bind_port);
            let listener = TcpListener::bind(addr).await.map_err(|e| {
                Error::Config(format!("cannot listen on {}:{}: {e}", rule.bind_address, rule.bind_port))
            })?;
            let port = listener.local_addr().map_err(|e| Error::Config(e.to_string()))?.port();
            (port, Some(tokio::spawn(accept_loop(listener, session.clone(), rule.clone(), stats.clone()))))
        }
        Kind::Remote => {
            let target = rule.target.clone().ok_or_else(|| Error::Config("remote tunnel needs a target".into()))?;
            let given = session.handle().tcpip_forward(rule.bind_address.as_str(), u32::from(rule.bind_port)).await?;
            let port = if rule.bind_port == 0 { given } else { u32::from(rule.bind_port) };
            let fw = RemoteForward { target, stats: stats.clone(), conns: JoinSet::new() };
            session.forwards().lock().unwrap().insert(port, fw);
            (u16::try_from(port).map_err(|_| Error::Config("server gave a bad port".into()))?, None)
        }
    };
    Ok(Tunnel { rule, port, stats, listener, session: session.clone() })
}

async fn accept_loop(listener: TcpListener, session: Arc<Session>, rule: Rule, stats: Arc<Stats>) {
    // Dropping the set (when the tunnel stops) aborts its open connections too.
    let mut conns = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((sock, peer)) => drop(conns.spawn(serve(sock, peer, session.clone(), rule.clone(), stats.clone()))),
                Err(e) => {
                    // E.g. out of file descriptors: report and retry instead of spinning.
                    stats.fail(e);
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            },
            Some(_) = conns.join_next() => {}
        }
    }
}

async fn serve(mut sock: TcpStream, peer: SocketAddr, session: Arc<Session>, rule: Rule, stats: Arc<Stats>) {
    let _active = Active::new(&stats);
    let result = async {
        let (host, port) = match &rule.target {
            Some(t) => t.clone(),
            None => socks5_request(&mut sock).await?,
        };
        let opened = session
            .handle()
            .channel_open_direct_tcpip(host.as_str(), u32::from(port), peer.ip().to_string(), u32::from(peer.port()))
            .await;
        if rule.kind == Kind::Dynamic {
            // Reply 0 = succeeded, 5 = connection refused (RFC 1928, 6).
            let code = if opened.is_ok() { 0 } else { 5 };
            sock.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        }
        let ch = opened.map_err(|e| std::io::Error::other(format!("{host}:{port}: {e}")))?;
        pump(sock, ch.into_stream(), &stats).await
    }
    .await;
    if let Err(e) = result {
        stats.fail(e);
    }
}

/// SOCKS5 greeting and CONNECT request without authentication (RFC 1928). Returns the target.
async fn socks5_request(sock: &mut TcpStream) -> std::io::Result<(String, u16)> {
    let refuse = |m: &str| std::io::Error::other(format!("SOCKS: {m}"));
    let mut head = [0u8; 2];
    sock.read_exact(&mut head).await?;
    if head[0] != 5 {
        return Err(refuse("only SOCKS5 is supported"));
    }
    let mut methods = vec![0u8; usize::from(head[1])];
    sock.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        sock.write_all(&[5, 0xff]).await?;
        return Err(refuse("client offers no method without authentication"));
    }
    sock.write_all(&[5, 0]).await?;
    let mut req = [0u8; 4];
    sock.read_exact(&mut req).await?;
    if req[0] != 5 || req[1] != 1 {
        sock.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?; // 7 = command not supported
        return Err(refuse("only CONNECT is supported"));
    }
    let host = match req[3] {
        1 => {
            let mut ip = [0u8; 4];
            sock.read_exact(&mut ip).await?;
            std::net::Ipv4Addr::from(ip).to_string()
        }
        3 => {
            let len = sock.read_u8().await?;
            let mut name = vec![0u8; usize::from(len)];
            sock.read_exact(&mut name).await?;
            String::from_utf8(name).map_err(|_| refuse("bad host name"))?
        }
        4 => {
            let mut ip = [0u8; 16];
            sock.read_exact(&mut ip).await?;
            std::net::Ipv6Addr::from(ip).to_string()
        }
        _ => {
            sock.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await?; // 8 = address type not supported
            return Err(refuse("bad address type"));
        }
    };
    Ok((host, sock.read_u16().await?))
}

/// Data from the SSH side waiting for a slow local client, per connection. russh grants the
/// window as data arrives and then blocks its whole session on a full channel queue, so a client
/// that stops reading would freeze every channel of the connection; past this limit that one
/// connection is dropped instead.
const BACKLOG: usize = 16 << 20;
/// After the SSH side has finished, how long the local side may still send.
const DRAIN: std::time::Duration = std::time::Duration::from_secs(5);

/// Copy both ways until both sides are done, counting bytes.
async fn pump(
    local: impl AsyncRead + AsyncWrite,
    remote: impl AsyncRead + AsyncWrite,
    stats: &Stats,
) -> std::io::Result<()> {
    let (mut lr, mut lw) = tokio::io::split(local);
    let (mut rr, mut rw) = tokio::io::split(remote);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(BACKLOG / 32768);
    // Owns the sender: when it ends, `to_local` drains what is queued and finishes.
    let from_ssh = async move {
        let mut buf = vec![0u8; 32768];
        loop {
            let n = rr.read(&mut buf).await?;
            if n == 0 {
                return Ok(());
            }
            tx.try_send(buf[..n].to_vec())
                .map_err(|_| std::io::Error::other("local side stopped reading; connection dropped"))?;
        }
    };
    let to_local = async {
        while let Some(chunk) = rx.recv().await {
            // Counted first, so a status read after the peer got the bytes includes them.
            stats.received.fetch_add(chunk.len() as u64, Relaxed);
            lw.write_all(&chunk).await?;
        }
        let _ = lw.shutdown().await;
        Ok::<(), std::io::Error>(())
    };
    let down = async { tokio::try_join!(from_ssh, to_local).map(|_| ()) };
    let up = copy(&mut lr, &mut rw, &stats.sent);
    tokio::pin!(up, down);
    tokio::select! {
        r = &mut up => { r?; down.await }
        r = &mut down => {
            r?;
            // russh never wakes a writer waiting for window on a closed channel: give up after a while.
            tokio::time::timeout(DRAIN, up).await.unwrap_or(Ok(()))
        }
    }
}

async fn copy(
    r: &mut (impl AsyncRead + Unpin),
    w: &mut (impl AsyncWrite + Unpin),
    counter: &AtomicU64,
) -> std::io::Result<()> {
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = r.read(&mut buf).await?;
        if n == 0 {
            // Pass the end of the stream on (half-close), the other direction may still be busy.
            let _ = w.shutdown().await;
            return Ok(());
        }
        counter.fetch_add(n as u64, Relaxed);
        w.write_all(&buf[..n]).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule(v: Value) -> Result<Rule, Error> {
        Rule::from_record(&serde_json::from_value(v).unwrap())
    }

    #[test]
    fn rules_from_records() {
        let l = rule(json!({"type": "local", "bind_port": 8080, "target_host": "db", "target_port": "5432"})).unwrap();
        assert_eq!(
            l,
            Rule {
                kind: Kind::Local,
                bind_address: "127.0.0.1".into(),
                bind_port: 8080,
                target: Some(("db".into(), 5432))
            }
        );
        let d = rule(json!({"type": "dynamic", "bind_address": "0.0.0.0", "bind_port": 1080})).unwrap();
        assert_eq!((d.kind, d.bind_address.as_str(), d.target), (Kind::Dynamic, "0.0.0.0", None));
        assert!(rule(json!({"type": "remote", "bind_port": 9000})).is_err());
        assert!(rule(json!({"type": "local", "target_host": "x", "target_port": 1})).is_err());
        assert!(rule(json!({"type": "sideways", "bind_port": 1})).is_err());
        assert!(rule(json!({"type": "local", "bind_port": 70000, "target_host": "x", "target_port": 1})).is_err());
    }
}
