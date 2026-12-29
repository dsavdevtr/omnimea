//! Live connections: terminal sessions and running tunnels. The vault part (`App`) sits behind a
//! plain mutex and is held only briefly, never across network waits.

mod acp;
pub use acp::RunningAcpView;
mod files;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod local;
mod tmux;
pub use files::{
    EntryView, FilesOpened, MatchView, SearchView, TextFile, TreeCopied, list_local, local_mkdir, local_remove,
    local_rename,
};
pub use sb_core::tmux::{AgentKind, PaneCapture, TmuxPane};

use crate::{App, Error, Result};
use sb_core::ssh::{self, KnownHost, Policy};
use sb_core::tunnel::{self, Rule};
use sbvault::Value;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

impl From<ssh::Error> for Error {
    fn from(e: ssh::Error) -> Self {
        Error::Ssh(e)
    }
}

/// Terminal output held while the window is out of sight, at most.
const HELD_MAX: usize = 256 << 10;
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

pub(crate) fn lock(app: &Mutex<App>) -> std::sync::MutexGuard<'_, App> {
    app.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    /// Connection chain and known host keys for a host (taken under the lock, used without it).
    fn plan(&self, host: &str) -> Result<(Vec<ssh::Target>, Vec<KnownHost>)> {
        let records = self.records()?;
        Ok((ssh::chain(&records, host)?, ssh::known_hosts(&records)))
    }

    fn route(&self, host: &str) -> Result<Route> {
        Ok(self.plan(host)?.0.into_iter().map(|t| (t.address, t.port, t.user)).collect())
    }

    /// Store keys of hosts the user agreed to trust (the fingerprints in `accept`).
    fn remember_host_keys(&mut self, keys: &[KnownHost]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        for k in keys {
            let field = |v: &str| Value::String(v.to_string());
            let fields = [("name", &k.host), ("host", &k.host), ("key_type", &k.key_type), ("key", &k.key)];
            o.vault.add("known_host", fields.iter().map(|(f, v)| (f.to_string(), field(v))).collect())?;
        }
        self.persist()
    }
}

/// Connect to a host through its jump hosts. An unknown host key is an error
/// (`ssh::Error::HostKeyUnknown` with its fingerprint) until the user confirms that fingerprint
/// (`accept`: every confirmed (host, fingerprint) pair, a chain can have several); a changed key
/// is always refused.
/// Each step goes to the host's connection log (`connlog`).
async fn connect(app: &Mutex<App>, host: &str, accept: &[(String, String)]) -> Result<ssh::Session> {
    let note = |step: &'static str, detail: String| {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        crate::connlog::push(host, ssh::Step { at, host: String::new(), step, detail });
    };
    let result: Result<ssh::Session> = async {
        let (chain, known) = lock(app).plan(host)?;
        note("start", chain.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(" → "));
        let policy = if accept.is_empty() { Policy::Strict } else { Policy::Confirmed(accept.to_vec()) };
        let c = ssh::connect_logged(&chain, &known, policy, &|s| crate::connlog::push(host, s)).await?;
        lock(app).remember_host_keys(&c.new_keys)?;
        Ok(c.session)
    }
    .await;
    match &result {
        Ok(_) => note("ready", String::new()),
        Err(e) => note("failed", e.to_string()),
    }
    result
}

/// The vault file read whole from an SFTP copy: larger is not a vault.
const COPY_LIMIT: u64 = 256 << 20;

impl Runtime {
    /// One pass with this device's SFTP copy, if it has one (as `sync_webdav`, the app's lock only
    /// to merge): read the file, merge, write what it lacks if the file is still the one read.
    pub async fn sync_sftp(&self, app: &Mutex<App>) {
        let Ok(Some((_, host, path))) = lock(app).sftp_copy_settings() else { return };
        let r = sftp_pass(app, &host, &path).await.map_err(|e| e.to_string());
        lock(app).sftp_done(r);
    }
}

async fn sftp_pass(app: &Mutex<App>, host: &str, path: &str) -> Result<bool> {
    // Known host keys only: no one is there to confirm a new one.
    let session = Arc::new(connect(app, host, &[]).await?);
    let sftp = sb_core::sftp::open(&session).await?;
    let mut wrote = false;
    for _ in 0..5 {
        let got = sftp.read_if_any(path, COPY_LIMIT).await?;
        let bytes = {
            let mut a = lock(app);
            let o = a.open.as_mut().ok_or(Error::Locked)?;
            sb_core::remote::step(&mut o.vault, got.as_deref())?
        };
        let Some(bytes) = bytes else { return Ok(wrote) };
        let read = sb_core::sftp::content_hash(got.as_deref().unwrap_or_default());
        match sftp.save(path, &bytes, Some(read), None).await {
            Ok(_) => wrote = true,
            // Written meanwhile by another device: read and merge again.
            Err(ssh::Error::Changed(_)) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Invalid("the copy on the server kept changing during sync; it is merged again next time".into()))
}

/// What a terminal sends to the interface.
#[derive(Debug, Serialize, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum TermEvent {
    Data { bytes: Vec<u8> },
    Closed { exit: Option<u32> },
}

type Writer = Arc<russh::ChannelWriteHalf<russh::client::Msg>>;

/// The addresses and logins of a host and its jump hosts: a connection made to the same ones may
/// serve another use of the host.
type Route = Vec<(String, u16, String)>;

struct Terminal {
    route: Route,
    writer: Writer,
    session: Arc<ssh::Session>,
    reader: tokio::task::JoinHandle<()>,
    /// Set on close: ends a write still waiting for the server (russh does not wake it).
    closed: tokio::sync::watch::Sender<bool>,
}

/// Live connections, for the phone's background service: sessions are terminals and file panels.
#[derive(Debug, Serialize, Clone, Copy, PartialEq, Default)]
pub struct Counts {
    pub sessions: usize,
    pub tunnels: usize,
}

type Watch = Box<dyn Fn(Counts) + Send + Sync>;
type AcpEntry =
    (Arc<sb_core::acp::AcpHandle>, Arc<ssh::Session>, u64, Arc<dyn Fn(sb_core::acp::AcpEvent) + Send + Sync>);

/// Running terminals and tunnels of the app.
#[derive(Default)]
pub struct Runtime {
    /// Told the counts after every change (`on_change`).
    watch: Mutex<Option<Watch>>,
    next: AtomicU64,
    /// Changes on every `close_all`: a connection made across it is ended, not put in a table
    /// (it would keep running while the vault is locked).
    epoch: AtomicU64,
    terminals: tokio::sync::Mutex<HashMap<u64, Terminal>>,
    acp: tokio::sync::Mutex<HashMap<u64, AcpEntry>>,
    /// SSH sessions kept alive after their originating PTY tab closed because an ACP session still uses them.
    detached_sessions: tokio::sync::Mutex<HashMap<u64, Arc<ssh::Session>>>,
    /// Per SSH terminal: whether its host runs a herdr-core, and when that was last checked.
    herdr: Mutex<HashMap<u64, (std::time::Instant, Option<sb_core::herdr::Launcher>)>>,
    tunnels: tokio::sync::Mutex<HashMap<String, tunnel::Tunnel>>,
    /// File panels: their SFTP session and the host it is for (the editor's history needs it).
    files: tokio::sync::Mutex<HashMap<u64, (Arc<sb_core::sftp::Sftp>, String)>>,
    transfers: Mutex<HashMap<u64, Arc<std::sync::atomic::AtomicBool>>>,
    /// Shells on this computer; their ids come from the same counter as the SSH terminals'.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    locals: Mutex<HashMap<u64, local::Local>>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct TunnelStatus {
    pub id: String,
    pub port: u16,
    pub sent: u64,
    pub received: u64,
    pub active: u64,
    pub total: u64,
    pub failed: u64,
    pub last_error: Option<String>,
}

impl Runtime {
    /// Open a shell on a PTY. Output and the end of the session go to `events`.
    pub async fn open_terminal(
        &self,
        app: &Mutex<App>,
        host: &str,
        accept: &[(String, String)],
        (cols, rows): (u32, u32),
        events: impl Fn(TermEvent) + Send + 'static,
    ) -> Result<u64> {
        let epoch = self.epoch.load(SeqCst);
        let route = lock(app).route(host)?;
        let session = Arc::new(connect(app, host, accept).await?);
        let (mut rd, writer) = session.shell("xterm-256color", cols, rows).await?.split();
        let reader = tokio::spawn(async move {
            let mut exit = None;
            let mut pace = sb_core::pace::watch();
            let mut held: Vec<u8> = Vec::new();
            let mut since = tokio::time::Instant::now();
            loop {
                // Out of sight, output waits a little and goes together.
                let wait = pace.borrow_and_update().output();
                if !held.is_empty() && (since.elapsed() >= wait || held.len() >= HELD_MAX) {
                    events(TermEvent::Data { bytes: std::mem::take(&mut held) });
                }
                let msg = tokio::select! {
                    m = rd.wait() => m,
                    () = tokio::time::sleep_until(since + wait), if !held.is_empty() => continue,
                    _ = pace.changed(), if !held.is_empty() => continue,
                };
                match msg {
                    Some(russh::ChannelMsg::Data { data } | russh::ChannelMsg::ExtendedData { data, .. }) => {
                        if held.is_empty() {
                            since = tokio::time::Instant::now();
                        }
                        held.extend_from_slice(&data);
                    }
                    Some(russh::ChannelMsg::ExitStatus { exit_status }) => exit = Some(exit_status),
                    Some(_) => {}
                    None => break,
                }
            }
            if !held.is_empty() {
                events(TermEvent::Data { bytes: held });
            }
            events(TermEvent::Closed { exit });
        });
        let id = self.next.fetch_add(1, Relaxed) + 1;
        let mut terminals = self.terminals.lock().await;
        if self.epoch.load(SeqCst) != epoch {
            drop(terminals);
            reader.abort();
            let _ = tokio::time::timeout(STOP_WAIT, session.close()).await;
            return Err(Error::Locked);
        }
        terminals.insert(
            id,
            Terminal {
                route,
                writer: Arc::new(writer),
                session,
                reader,
                closed: tokio::sync::watch::Sender::new(false),
            },
        );
        drop(terminals);
        self.changed().await;
        Ok(id)
    }

    /// A shell on this computer (desktops only). Output and its end go to `events`.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    pub fn open_local_terminal(
        &self,
        (cols, rows): (u32, u32),
        events: impl Fn(TermEvent) + Send + 'static,
    ) -> Result<u64> {
        let l = local::open(cols, rows, events)?;
        let id = self.next.fetch_add(1, Relaxed) + 1;
        self.locals.lock().unwrap_or_else(|e| e.into_inner()).insert(id, l);
        Ok(id)
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    fn local_writer(&self, id: u64) -> Option<Arc<Mutex<Box<dyn std::io::Write + Send>>>> {
        self.locals.lock().unwrap_or_else(|e| e.into_inner()).get(&id).map(|l| l.writer.clone())
    }

    /// Called with the counts after every change (the phone keeps connections alive in the
    /// background while there are any).
    pub fn on_change(&self, f: impl Fn(Counts) + Send + Sync + 'static) {
        *self.watch.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }

    pub async fn counts(&self) -> Counts {
        let mut used: Vec<_> = self.terminals.lock().await.values().map(|t| t.session.clone()).collect();
        used.extend(self.acp.lock().await.values().map(|(_, s, _, _)| s.clone()));
        // File panels over a terminal's connection are part of it.
        let files = self.files.lock().await;
        let own = files.values().filter(|(f, _)| !used.iter().any(|s| Arc::ptr_eq(s, f.session()))).count();
        Counts { sessions: used.len() + own, tunnels: self.tunnels.lock().await.len() }
    }

    async fn changed(&self) {
        let c = self.counts().await;
        if let Some(f) = self.watch.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            f(c);
        }
    }

    /// A terminal's writer, taken out of the table: sending waits on that server only, never on
    /// the table, so a server that stops reading holds up just its own terminal.
    async fn writer(&self, id: u64) -> Result<(Writer, tokio::sync::watch::Receiver<bool>)> {
        let terminals = self.terminals.lock().await;
        let t = terminals.get(&id).ok_or_else(|| Error::Invalid(format!("no terminal {id}")))?;
        Ok((t.writer.clone(), t.closed.subscribe()))
    }

    /// Keyboard input or a paste. The interface sends one write at a time per terminal, in order.
    pub async fn write(&self, id: u64, bytes: &[u8]) -> Result<()> {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(w) = self.local_writer(id) {
            let bytes = bytes.to_vec();
            return tokio::task::spawn_blocking(move || local::write(&w, &bytes))
                .await
                .map_err(|e| Error::Invalid(e.to_string()))?;
        }
        let (writer, mut closed) = self.writer(id).await?;
        tokio::select! {
            r = writer.data(bytes) => Ok(r.map_err(ssh::Error::Ssh)?),
            _ = closed.wait_for(|c| *c) => Err(Error::Invalid(format!("terminal {id} is closed"))),
        }
    }

    pub async fn resize(&self, id: u64, cols: u32, rows: u32) -> Result<()> {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(l) = self.locals.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
            return l.resize(cols, rows);
        }
        Ok(self.writer(id).await?.0.window_change(cols, rows, 0, 0).await.map_err(ssh::Error::Ssh)?)
    }

    pub async fn close_terminal(&self, id: u64) -> Result<()> {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        if let Some(l) = self.locals.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
            l.close();
            return Ok(());
        }
        self.herdr.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        let t = self.terminals.lock().await.remove(&id);
        if let Some(t) = t {
            t.closed.send_replace(true);
            t.reader.abort();
            let used_by_acp = self.acp.lock().await.values().any(|(_, sess, _, _)| Arc::ptr_eq(sess, &t.session));
            let used_by_files = self.files_use(&t.session).await;
            if used_by_acp {
                // Keep the underlying SSH transport alive while an active ACP session uses it!
                self.detached_sessions.lock().await.insert(id, t.session);
            } else if !used_by_files {
                // Ending the connection also ends a write still waiting on a server that stopped reading.
                let _ = tokio::time::timeout(STOP_WAIT, t.session.close()).await;
            }
        }
        self.changed().await;
        Ok(())
    }

    /// Add a vault key to the host's authorized keys (ssh-copy-id; the app passes
    /// `~/.ssh/authorized_keys`). False if it was there already. With `use_it`, the host then
    /// logs in with that key.
    pub async fn copy_id(
        &self,
        app: &Mutex<App>,
        host: &str,
        key: &str,
        accept: &[(String, String)],
        path: &str,
        use_it: bool,
    ) -> Result<bool> {
        let public = lock(app).keys()?.into_iter().find(|k| k.id == key).map(|k| k.public);
        let public = public.filter(|p| !p.is_empty()).ok_or_else(|| Error::Invalid(format!("no key {key}")))?;
        let session = connect(app, host, accept).await?;
        let added = session.copy_id(&public, path).await;
        let _ = tokio::time::timeout(STOP_WAIT, session.close()).await;
        let added = added?;
        if use_it {
            lock(app).set_host_key(host, key)?;
        }
        Ok(added)
    }

    /// Start a tunnel record of the vault over its own connection to the tunnel's host.
    pub async fn start_tunnel(&self, app: &Mutex<App>, id: &str, accept: &[(String, String)]) -> Result<TunnelStatus> {
        let (rule, host) = {
            let records = lock(app).records()?;
            let r = records.get(id).filter(|r| r.get("kind").and_then(Value::as_str) == Some("tunnel"));
            let r = r.ok_or_else(|| Error::Invalid(format!("no tunnel {id}")))?;
            let host = r.get("host").and_then(Value::as_str).unwrap_or_default().to_string();
            (Rule::from_record(r)?, host)
        };
        if self.tunnels.lock().await.contains_key(id) {
            return Err(Error::Invalid("the tunnel is already running".into()));
        }
        let epoch = self.epoch.load(SeqCst);
        let session = Arc::new(connect(app, &host, accept).await?);
        let t = tunnel::start(&session, rule).await?;
        let status = status(id, &t);
        let mut tunnels = self.tunnels.lock().await;
        // Started twice at once: keep the first, so none runs unseen. Locked meanwhile: stop it.
        let refused = if self.epoch.load(SeqCst) != epoch {
            Some(Error::Locked)
        } else if tunnels.contains_key(id) {
            Some(Error::Invalid("the tunnel is already running".into()))
        } else {
            None
        };
        if let Some(e) = refused {
            drop(tunnels);
            let _ = tokio::time::timeout(STOP_WAIT, t.stop()).await;
            return Err(e);
        }
        tunnels.insert(id.to_string(), t);
        drop(tunnels);
        self.changed().await;
        Ok(status)
    }

    /// Never waits on the server under the table lock; one that does not answer the cancel of a
    /// remote forward gets its connection dropped after `STOP_WAIT`.
    pub async fn stop_tunnel(&self, id: &str) -> Result<()> {
        let t = self.tunnels.lock().await.remove(id);
        if let Some(t) = t {
            self.changed().await;
            tokio::time::timeout(STOP_WAIT, t.stop()).await.unwrap_or(Ok(()))?;
        }
        Ok(())
    }

    /// Counters of running tunnels, for the tunnels screen.
    pub async fn tunnel_status(&self) -> Vec<TunnelStatus> {
        let mut out: Vec<TunnelStatus> = self.tunnels.lock().await.iter().map(|(id, t)| status(id, t)).collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// The window's page went and a new one starts (Android ended the activity while the process
    /// lived on, a reload): nobody sees the old one's connections, so they end. Their agents go on
    /// on the hosts, to be joined again; tunnels stay, their screen shows them.
    pub async fn drop_page(&self) {
        self.epoch.fetch_add(1, SeqCst);
        for c in self.transfers.lock().unwrap_or_else(|e| e.into_inner()).values() {
            c.store(true, Relaxed);
        }
        self.files.lock().await.clear();
        let mut sessions: Vec<Arc<ssh::Session>> = Vec::new();
        for (_, (h, session, _, _)) in self.acp.lock().await.drain() {
            if let Ok(h) = Arc::try_unwrap(h) {
                h.close();
            }
            sessions.push(session);
        }
        sessions.extend(self.detached_sessions.lock().await.drain().map(|(_, s)| s));
        self.herdr.lock().unwrap_or_else(|e| e.into_inner()).clear();
        for (_, t) in self.terminals.lock().await.drain() {
            t.closed.send_replace(true);
            t.reader.abort();
            sessions.push(t.session);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        for (_, l) in self.locals.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            l.close();
        }
        self.changed().await;
        for s in sessions {
            let _ = tokio::time::timeout(STOP_WAIT, s.close()).await;
        }
    }

    /// Locking the vault ends every connection: lock the `App` first, so that no new one starts,
    /// then call this; one still being made is ended when it is ready (`epoch`).
    pub async fn close_all(&self) {
        self.epoch.fetch_add(1, SeqCst);
        for c in self.transfers.lock().unwrap_or_else(|e| e.into_inner()).values() {
            c.store(true, Relaxed);
        }
        self.files.lock().await.clear();
        // Their agents end on the hosts too (they would wait there for a client), all at once and
        // briefly: an unreachable host does not hold the lock up.
        let stops: Vec<_> = self
            .acp
            .lock()
            .await
            .drain()
            .map(|(_, (h, session, _, _))| {
                tokio::spawn(async move {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), h.stop(&session)).await;
                    if let Ok(handle) = Arc::try_unwrap(h) {
                        handle.close();
                    }
                })
            })
            .collect();
        for s in stops {
            let _ = s.await;
        }
        self.detached_sessions.lock().await.clear();
        crate::connlog::clear();
        self.herdr.lock().unwrap_or_else(|e| e.into_inner()).clear();
        for (_, t) in self.terminals.lock().await.drain() {
            t.closed.send_replace(true);
            t.reader.abort();
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        for (_, l) in self.locals.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            l.close();
        }
        let tunnels: Vec<_> = self.tunnels.lock().await.drain().collect();
        self.changed().await;
        for (_, t) in tunnels {
            let _ = tokio::time::timeout(STOP_WAIT, t.stop()).await;
        }
    }
}

fn status(id: &str, t: &tunnel::Tunnel) -> TunnelStatus {
    let s = &t.stats;
    TunnelStatus {
        id: id.to_string(),
        port: t.port,
        sent: s.sent.load(Relaxed),
        received: s.received.load(Relaxed),
        active: s.active.load(Relaxed),
        total: s.total.load(Relaxed),
        failed: s.failed.load(Relaxed),
        last_error: s.last_error(),
    }
}
