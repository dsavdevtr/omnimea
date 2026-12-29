//! SSH client engine on russh: ProxyJump chains, authentication, strict host key checking,
//! commands, PTY shells, sending a public key to a host.

use crate::model::{self, Records};
use crate::pace::Pace;
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::ssh_key::Algorithm;
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelId, ChannelMsg, Preferred};
use serde::Serialize;
use serde_json::Value;
use std::borrow::Cow;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// A ping's answer is waited for this long; after `PINGS` with none (and nothing else heard) the
/// connection is gone.
const PONG: Duration = Duration::from_secs(10);
const PINGS: u32 = 4;
/// Keep-alives start after login, so a server stalling during login needs its own limit.
const AUTH_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub enum Auth {
    Password(Zeroizing<String>),
    /// OpenSSH private key text; the passphrase is needed only if the key is encrypted.
    Key {
        private: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
}

/// One host to connect to, with everything resolved (see `chain`).
#[derive(Clone)]
pub struct Target {
    pub name: String,
    pub address: String,
    pub port: u16,
    pub user: String,
    /// Tried in order until one is accepted.
    pub auth: Vec<Auth>,
    pub keepalive: Option<Duration>,
}

impl Target {
    /// Host as written in known_hosts: `name` for port 22, `[name]:port` otherwise.
    pub fn known_name(&self) -> String {
        if self.port == 22 { self.address.clone() } else { format!("[{}]:{}", self.address, self.port) }
    }
}

/// A `known_host` record (docs/records.md).
#[derive(Clone, Debug, PartialEq)]
pub struct KnownHost {
    pub host: String,
    pub key_type: String,
    pub key: String,
}

impl KnownHost {
    /// `SHA256:...`; None if the stored key cannot be read (such a record blocks connecting).
    pub fn fingerprint(&self) -> Option<String> {
        self.public_key().map(|k| fingerprint(&k))
    }

    fn public_key(&self) -> Option<PublicKey> {
        PublicKey::from_openssh(&format!("{} {}", self.key_type, self.key)).ok()
    }
    fn new(host: String, key: &PublicKey) -> KnownHost {
        let line = key.to_openssh().unwrap_or_default();
        let mut parts = line.split_whitespace();
        KnownHost {
            host,
            key_type: parts.next().unwrap_or_default().into(),
            key: parts.next().unwrap_or_default().into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Policy {
    /// Refuse hosts with no known key.
    Strict,
    /// Trust a host seen for the first time and report its key; a changed key is always refused.
    AcceptNew,
    /// Like `AcceptNew`, but only the keys the user was shown and confirmed after a
    /// `HostKeyUnknown`: (host name, fingerprint) pairs, so a key confirmed for one hop of a jump
    /// chain is not taken from another (a jump host could present it for the next one).
    Confirmed(Vec<(String, String)>),
}

#[derive(Debug)]
pub enum Error {
    HostKeyChanged {
        host: String,
        fingerprint: String,
    },
    HostKeyUnknown {
        host: String,
        fingerprint: String,
    },
    Auth {
        host: String,
    },
    Timeout {
        host: String,
    },
    /// The host's address does not resolve (a typo, a stray space, no DNS on this network).
    Resolve {
        host: String,
        address: String,
        reason: String,
    },
    /// The address resolves but nothing answers there (refused, unreachable network).
    Unreachable {
        host: String,
        address: String,
        reason: String,
    },
    /// Missing user, unreadable key, missing passphrase, bad record.
    Config(String),
    Ssh(russh::Error),
    Sftp(String),
    /// Writing needs more rights than the login has (save with sudo).
    PermissionDenied(String),
    /// The file changed on the server since it was opened; nothing was written.
    Changed(String),
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::HostKeyChanged { host, fingerprint } => write!(
                f,
                "HOST KEY OF {host} HAS CHANGED (now {fingerprint}). Someone may be intercepting the connection; \
                 the connection was refused. If the server was reinstalled, remove its old known host entry."
            ),
            Error::HostKeyUnknown { host, fingerprint } => {
                write!(f, "{host} is not a known host (key {fingerprint}); accept its key to connect")
            }
            Error::Auth { host } => write!(f, "{host}: authentication failed"),
            Error::Timeout { host } => write!(f, "{host}: connection timed out"),
            Error::Resolve { host, address, reason } => write!(f, "{host}: address «{address}» not found ({reason})"),
            Error::Unreachable { host, address, reason } => write!(f, "{host}: {address}: {reason}"),
            Error::Config(m) | Error::Sftp(m) => f.write_str(m),
            Error::Ssh(e) => write!(f, "{e}"),
            Error::PermissionDenied(p) => write!(f, "{p}: permission denied (save with sudo)"),
            Error::Changed(p) => write!(f, "{p} was changed on the server since it was opened; not saved"),
            Error::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for Error {}

impl From<russh::Error> for Error {
    fn from(e: russh::Error) -> Self {
        Error::Ssh(e)
    }
}

fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

enum Verdict {
    Known(PublicKey),
    New(PublicKey),
    Changed(PublicKey),
    Unknown(PublicKey),
}

pub(crate) struct Checker {
    /// The target's name, as in `HostKeyUnknown`.
    host: String,
    known: Vec<PublicKey>,
    policy: Policy,
    verdict: Arc<Mutex<Option<Verdict>>>,
    forwards: crate::tunnel::Forwards,
    /// Counts what the server sent (`keep_alive`).
    heard: Arc<AtomicU64>,
}

impl client::Handler for Checker {
    type Error = russh::Error;

    async fn check_server_key(&mut self, server: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        // Host certificates are not requested (see `config`), so anything else is refused.
        let PublicKeyOrCertificate::PublicKey { key, .. } = server else { return Ok(false) };
        let verdict = if self.known.iter().any(|k| k.key_data() == key.key_data()) {
            Verdict::Known(key.clone())
        } else if !self.known.is_empty() {
            Verdict::Changed(key.clone())
        } else if match &self.policy {
            Policy::Strict => false,
            Policy::AcceptNew => true,
            Policy::Confirmed(pairs) => pairs.iter().any(|(h, f)| *h == self.host && *f == fingerprint(key)),
        } {
            Verdict::New(key.clone())
        } else {
            Verdict::Unknown(key.clone())
        };
        let ok = matches!(verdict, Verdict::Known(_) | Verdict::New(_));
        *self.verdict.lock().unwrap() = Some(verdict);
        Ok(ok)
    }

    async fn data(&mut self, _: ChannelId, _: &[u8], _: &mut client::Session) -> Result<(), Self::Error> {
        self.heard.fetch_add(1, Relaxed);
        Ok(())
    }

    async fn window_adjusted(&mut self, _: ChannelId, _: u32, _: &mut client::Session) -> Result<(), Self::Error> {
        self.heard.fetch_add(1, Relaxed);
        Ok(())
    }

    /// A connection to one of our remote forwards (-R). Channels we did not ask for are refused
    /// (russh would accept them by default).
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        if let Some(reply) = crate::tunnel::forwarded(&self.forwards, connected_port, channel, reply) {
            reply.reject(russh::ChannelOpenFailure::AdministrativelyProhibited).await;
        }
        Ok(())
    }

    // Channels the client never asks for (russh accepts them by default): refused.
    async fn server_channel_open_forwarded_streamlocal(
        &mut self,
        _: russh::Channel<client::Msg>,
        _: &str,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        _: russh::Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await
    }

    async fn server_channel_open_session(
        &mut self,
        _: russh::Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await
    }

    async fn server_channel_open_direct_tcpip(
        &mut self,
        _: russh::Channel<client::Msg>,
        _: &str,
        _: u32,
        _: &str,
        _: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await
    }

    async fn server_channel_open_direct_streamlocal(
        &mut self,
        _: russh::Channel<client::Msg>,
        _: &str,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await
    }

    async fn server_channel_open_x11(
        &mut self,
        _: russh::Channel<client::Msg>,
        _: &str,
        _: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Self::Error> {
        refuse(reply).await
    }
}

async fn refuse(reply: client::ChannelOpenHandle) -> Result<(), russh::Error> {
    reply.reject(russh::ChannelOpenFailure::AdministrativelyProhibited).await;
    Ok(())
}

fn same_type(a: &Algorithm, b: &Algorithm) -> bool {
    matches!((a, b), (Algorithm::Rsa { .. }, Algorithm::Rsa { .. })) || a == b
}

fn config(known: &[PublicKey]) -> client::Config {
    let mut preferred = Preferred::default();
    // Like OpenSSH: ask for the key types we already know, so a known host never looks "changed"
    // just because the server could also offer another type.
    let mut keys = preferred.key.to_vec();
    keys.sort_by_key(|a| !known.iter().any(|k| same_type(&k.algorithm(), a)));
    preferred.key = Cow::Owned(keys);
    preferred.host_key_certificates = Cow::Borrowed(&[]);
    client::Config {
        preferred,
        // Ours (`keep_alive`): russh's interval cannot change while the connection lives.
        keepalive_interval: None,
        ..Default::default()
    }
}

/// Prompts a stored password may answer: hidden input asking for the password, not a new one.
/// Anything else (one-time codes, password change) is left to the user, so the password does not
/// end up in a 2FA or RADIUS log.
fn asks_for_password(prompt: &str, echo: bool) -> bool {
    let p = prompt.to_lowercase();
    !echo && (p.contains("password") || p.contains("пароль")) && !p.contains("new") && !p.contains("нов")
}

async fn keyboard_interactive(h: &mut Handle<Checker>, user: &str, password: &str) -> Result<bool, Error> {
    let mut r = h.authenticate_keyboard_interactive_start(user, None::<String>).await?;
    for _ in 0..3 {
        match r {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                if !prompts.iter().all(|p| asks_for_password(&p.prompt, p.echo)) {
                    return Ok(false);
                }
                let answers = prompts.iter().map(|_| password.to_string()).collect();
                r = h.authenticate_keyboard_interactive_respond(answers).await?;
            }
        }
    }
    Ok(false)
}

/// Decrypt a stored key; Err explains why it cannot be used.
fn usable_key(t: &Target, private: &str, passphrase: Option<&Zeroizing<String>>) -> Result<PrivateKey, Error> {
    if let Ok(key) = PrivateKey::from_openssh(private.as_bytes()) {
        if !key.is_encrypted() {
            return Ok(key);
        }
        let p = passphrase.ok_or_else(|| Error::Config(format!("{}: the key needs its passphrase", t.name)))?;
        return key.decrypt(p.as_bytes()).map_err(|_| Error::Config(format!("{}: wrong key passphrase", t.name)));
    }
    russh::keys::decode_secret_key(private, passphrase.map(|p| p.as_str()))
        .map_err(|e| Error::Config(format!("{}: unreadable key: {e}", t.name)))
}

/// Try each method in order. An unusable key does not stop the next method (e.g. a password);
/// if nothing works, the key problem is reported rather than a bare "authentication failed".
async fn authenticate(h: &mut Handle<Checker>, t: &Target, say: &Say<'_>) -> Result<(), Error> {
    let mut problem = None;
    if t.auth.is_empty() {
        say(&t.name, "auth_none", String::new());
    }
    for auth in &t.auth {
        let (ok, how) = match auth {
            Auth::Key { private, passphrase } => match usable_key(t, private, passphrase.as_ref()) {
                Ok(key) => {
                    let kind = key.algorithm().to_string();
                    say(&t.name, "auth_key", kind.clone());
                    let hash = h.best_supported_rsa_hash().await?.flatten();
                    (
                        h.authenticate_publickey(&t.user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                            .await?
                            .success(),
                        kind,
                    )
                }
                Err(e) => {
                    say(&t.name, "auth_unusable", e.to_string());
                    problem.get_or_insert(e);
                    continue;
                }
            },
            Auth::Password(p) => {
                say(&t.name, "auth_password", String::new());
                if h.authenticate_password(&t.user, p.as_str()).await?.success() {
                    (true, "password".to_string())
                } else {
                    say(&t.name, "auth_no", "password".into());
                    say(&t.name, "auth_kbd", String::new());
                    (keyboard_interactive(h, &t.user, p).await?, "keyboard-interactive".to_string())
                }
            }
        };
        say(&t.name, if ok { "auth_ok" } else { "auth_no" }, how);
        if ok {
            return Ok(());
        }
    }
    Err(problem.unwrap_or(Error::Auth { host: t.name.clone() }))
}

/// Ask a silent connection now and then whether it is alive, and end it when it is not. `own`: the
/// host's own interval (some servers drop a client silent for longer); else by the app's pace, all
/// connections at the same moment. Back in front of the user it is asked at once.
async fn keep_alive(handle: std::sync::Weak<Handle<Checker>>, heard: Arc<AtomicU64>, own: Option<Duration>) {
    let mut pace = crate::pace::watch();
    let mut last = heard.load(Relaxed);
    loop {
        let now = *pace.borrow_and_update();
        let every = own.unwrap_or_else(|| now.ping());
        let back = tokio::select! {
            () = tokio::time::sleep(crate::pace::to_tick(every)) => false,
            r = pace.changed() => {
                let next = *pace.borrow();
                if r.is_err() || now != Pace::Hidden || next == Pace::Hidden {
                    continue;
                }
                true
            }
        };
        let count = heard.load(Relaxed);
        if !back && std::mem::replace(&mut last, count) != count {
            continue;
        }
        let mut tries = 0;
        loop {
            // Held only while asking: a connection nobody uses any more ends.
            let Some(h) = handle.upgrade() else { return };
            if h.is_closed() {
                return;
            }
            let answered = tokio::time::timeout(PONG.min(every), h.send_ping()).await.is_ok();
            if answered || heard.load(Relaxed) != last {
                break;
            }
            tries += 1;
            if tries == PINGS {
                let _ = tokio::time::timeout(PONG, h.disconnect(russh::Disconnect::ConnectionLost, "", "en")).await;
                return;
            }
        }
        last = heard.load(Relaxed);
    }
}

/// An authenticated connection. Jump host connections live as long as it does.
pub struct Session {
    handle: Arc<Handle<Checker>>,
    _hops: Vec<Handle<Checker>>,
    /// Remote forwards of this connection, shared with its handler.
    forwards: crate::tunnel::Forwards,
}

pub struct Connected {
    pub session: Session,
    /// Keys of hosts seen for the first time (`Policy::AcceptNew` or `Confirmed`); store them as `known_host`.
    pub new_keys: Vec<KnownHost>,
}

/// One step of making a connection, for the connection log the user can read when it does not
/// work: `step` is a code the interface puts in words, `detail` its subject (an address, a key's
/// fingerprint, a sign-in method; never a secret).
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Step {
    /// Unix time, milliseconds.
    pub at: u64,
    /// The hop it is about (its name): a chain has several.
    pub host: String,
    pub step: &'static str,
    pub detail: String,
}

type Say<'a> = dyn Fn(&str, &'static str, String) + Send + Sync + 'a;

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Connect to the last target of `chain` through the ones before it (ProxyJump).
pub async fn connect(chain: &[Target], known: &[KnownHost], policy: Policy) -> Result<Connected, Error> {
    connect_logged(chain, known, policy, &|_| {}).await
}

/// `connect`, telling `log` each step.
pub async fn connect_logged(
    chain: &[Target],
    known: &[KnownHost],
    policy: Policy,
    log: &(dyn Fn(Step) + Send + Sync),
) -> Result<Connected, Error> {
    let say = |host: &str, step: &'static str, detail: String| {
        log(Step { at: now_ms(), host: host.to_string(), step, detail })
    };
    let mut hops: Vec<Handle<Checker>> = Vec::new();
    let mut new_keys = Vec::new();
    let mut forwards = crate::tunnel::Forwards::default();
    let mut heard = Arc::<AtomicU64>::default();
    for t in chain {
        let host = t.known_name();
        // Host names are case-insensitive. A damaged record fails closed: it must not read as "unknown".
        let records: Vec<&KnownHost> = known.iter().filter(|k| k.host.eq_ignore_ascii_case(&host)).collect();
        let known_keys = records
            .iter()
            .map(|k| k.public_key().ok_or_else(|| Error::Config(format!("{}: damaged known host record", t.name))))
            .collect::<Result<Vec<PublicKey>, Error>>()?;
        let verdict = Arc::new(Mutex::new(None));
        forwards = crate::tunnel::Forwards::default();
        heard = Arc::default();
        let checker = Checker {
            host: t.name.clone(),
            known: known_keys.clone(),
            policy: policy.clone(),
            verdict: verdict.clone(),
            forwards: forwards.clone(),
            heard: heard.clone(),
        };
        let config = Arc::new(config(&known_keys));
        let target = format!("{}:{}", t.address, t.port);
        let attempt = async {
            match hops.last() {
                None => {
                    // Resolved here rather than by russh: a name that does not resolve is told as
                    // such, with the address as written (a stray space shows), not as a bare OS error.
                    say(&t.name, "resolve", target.clone());
                    let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((t.address.as_str(), t.port))
                        .await
                        .map_err(|e| Error::Resolve {
                            host: t.name.clone(),
                            address: t.address.clone(),
                            reason: e.to_string(),
                        })?
                        .collect();
                    if addrs.is_empty() {
                        return Err(Error::Resolve {
                            host: t.name.clone(),
                            address: t.address.clone(),
                            reason: "no addresses".into(),
                        });
                    }
                    say(&t.name, "resolved", addrs.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "));
                    let stream = tokio::net::TcpStream::connect(&addrs[..]).await.map_err(|e| Error::Unreachable {
                        host: t.name.clone(),
                        address: target.clone(),
                        reason: e.to_string(),
                    })?;
                    say(&t.name, "tcp", stream.peer_addr().map_or_else(|_| target.clone(), |a| a.to_string()));
                    Ok(client::connect_stream(config, stream, checker).await?)
                }
                Some(prev) => {
                    say(&t.name, "tunnel", target.clone());
                    let ch =
                        prev.channel_open_direct_tcpip(t.address.as_str(), u32::from(t.port), "127.0.0.1", 0).await?;
                    Ok(client::connect_stream(config, ch.into_stream(), checker).await?)
                }
            }
        };
        let result: Result<Handle<Checker>, Error> = tokio::time::timeout(CONNECT_TIMEOUT, attempt)
            .await
            .map_err(|_| Error::Timeout { host: t.name.clone() })?;
        let verdict = verdict.lock().unwrap().take();
        let mut handle = match (result, verdict) {
            (Ok(h), Some(Verdict::New(k))) => {
                say(&t.name, "key_new", fingerprint(&k));
                new_keys.push(KnownHost::new(host, &k));
                h
            }
            (Ok(h), Some(Verdict::Known(k))) => {
                say(&t.name, "key_known", fingerprint(&k));
                h
            }
            (Ok(h), _) => h,
            (Err(_), Some(Verdict::Changed(k))) => {
                say(&t.name, "key_changed", fingerprint(&k));
                return Err(Error::HostKeyChanged { host: t.name.clone(), fingerprint: fingerprint(&k) });
            }
            (Err(_), Some(Verdict::Unknown(k))) => {
                say(&t.name, "key_unknown", fingerprint(&k));
                return Err(Error::HostKeyUnknown { host: t.name.clone(), fingerprint: fingerprint(&k) });
            }
            (Err(e), _) => return Err(e),
        };
        tokio::time::timeout(AUTH_TIMEOUT, authenticate(&mut handle, t, &say))
            .await
            .map_err(|_| Error::Timeout { host: t.name.clone() })??;
        hops.push(handle);
    }
    let handle = Arc::new(hops.pop().ok_or_else(|| Error::Config("nothing to connect to".into()))?);
    // Through its jump hosts, so theirs are kept by it too.
    let own = chain.iter().filter_map(|t| t.keepalive).min();
    tokio::spawn(keep_alive(Arc::downgrade(&handle), heard, own));
    Ok(Connected { session: Session { handle, _hops: hops, forwards }, new_keys })
}

/// `'...'` for the login shell, POSIX or fish: fish also reads `\'` and `\\` inside single
/// quotes, so `'` and `\` are written outside them, escaped (the same text in both).
pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\'' => out.push_str(r"'\''"),
            '\\' => out.push_str(r"'\\'"),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// A command of ours (POSIX syntax) run by `sh`, whatever the login shell is (fish, ...).
pub(crate) fn sh(cmd: &str) -> String {
    format!("sh -c {}", quote(cmd))
}

impl Session {
    /// Run a command; output is streamed to `sink(is_stderr, bytes)`. Returns the exit status.
    pub async fn exec(&self, command: &str, sink: impl FnMut(bool, &[u8])) -> Result<Option<u32>, Error> {
        self.exec_input(command, None, sink).await
    }

    /// `exec` that also feeds `input` to the command's stdin, then closes it. Input is written
    /// while output is read, so a command that exits early or stops reading cannot block us.
    pub async fn exec_input(
        &self,
        command: &str,
        input: Option<&[u8]>,
        mut sink: impl FnMut(bool, &[u8]),
    ) -> Result<Option<u32>, Error> {
        let (mut rd, wr) = self.handle.channel_open_session().await?.split();
        wr.exec(true, command).await?;
        let feed = async {
            if let Some(input) = input {
                wr.data(input).await?;
                wr.eof().await?;
            }
            Ok::<(), russh::Error>(())
        };
        let read = async {
            let mut status = None;
            while let Some(msg) = rd.wait().await {
                match msg {
                    ChannelMsg::Data { data } => sink(false, &data),
                    ChannelMsg::ExtendedData { data, ext: 1 } => sink(true, &data),
                    ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
                    // E.g. sshd could not fork, or a device that only offers a shell.
                    ChannelMsg::Failure => return Err(Error::Config("the server refused to run the command".into())),
                    _ => {}
                }
            }
            Ok(status)
        };
        tokio::pin!(feed, read);
        let mut feeding = true;
        loop {
            tokio::select! {
                // A write error means the command stopped reading; its exit status says how it ended.
                _ = &mut feed, if feeding => feeding = false,
                status = &mut read => return status,
            }
        }
    }

    /// Bidirectional non-PTY exec channel (e.g. JSON-RPC 2.0 ACP over SSH stdio).
    pub async fn exec_channel(&self, command: &str) -> Result<russh::Channel<client::Msg>, Error> {
        let ch = self.handle.channel_open_session().await?;
        ch.exec(true, command).await?;
        Ok(ch)
    }

    /// Interactive shell on a PTY; the caller reads and writes the channel (terminal UI).
    pub async fn shell(&self, term: &str, cols: u32, rows: u32) -> Result<russh::Channel<client::Msg>, Error> {
        let ch = self.handle.channel_open_session().await?;
        ch.request_pty(true, term, cols, rows, 0, 0, &[]).await?;
        // 24-bit colours are drawn here: programs ask for this name. A server that takes no
        // variables from outside (sshd's default) drops it without a word.
        ch.set_env(false, "COLORTERM", "truecolor").await?;
        ch.request_shell(true).await?;
        Ok(ch)
    }

    /// Add `public` to the host's authorized keys (ssh-copy-id). False if it was already there.
    /// `path` may start with `~/`.
    pub async fn copy_id(&self, public: &str, path: &str) -> Result<bool, Error> {
        let key = PublicKey::from_openssh(public.trim()).map_err(|e| Error::Config(format!("public key: {e}")))?;
        let line = key.to_openssh().map_err(|e| Error::Config(e.to_string()))?;
        if line.chars().any(char::is_control) {
            return Err(Error::Config("public key comment contains control characters".into()));
        }
        let blob = line.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
        let p = match path.strip_prefix("~/") {
            Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
            None => quote(path),
        };
        let cmd = format!(
            // printf, not echo: dash and zsh echo interpret backslashes in the comment.
            "umask 077; mkdir -p \"$(dirname {p})\" && touch {p} && if grep -v '^[[:space:]]*#' {p} | grep -qF {b}; \
             then echo present; else if [ -n \"$(tail -c1 {p})\" ]; then echo >> {p}; fi; \
             printf '%s\\n' {l} >> {p} && echo added; fi",
            b = quote(&blob),
            l = quote(&line),
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status =
            self.exec(&sh(&cmd), |e, d| if e { err.extend_from_slice(d) } else { out.extend_from_slice(d) }).await?;
        match (status, String::from_utf8_lossy(&out).trim()) {
            (Some(0), "added") => Ok(true),
            (Some(0), "present") => Ok(false),
            _ => Err(Error::Config(format!("could not update {path}: {}", String::from_utf8_lossy(&err).trim()))),
        }
    }

    pub(crate) fn handle(&self) -> &Handle<Checker> {
        &self.handle
    }

    pub(crate) fn forwards(&self) -> &crate::tunnel::Forwards {
        &self.forwards
    }

    /// The connection (or a jump host under it) is gone.
    pub fn is_closed(&self) -> bool {
        self.handle.is_closed() || self._hops.iter().any(Handle::is_closed)
    }

    pub async fn close(&self) -> Result<(), Error> {
        self.handle.disconnect(russh::Disconnect::ByApplication, "", "en").await?;
        Ok(())
    }
}

pub(crate) fn text<'a>(fields: &'a std::collections::BTreeMap<String, Value>, f: &str) -> Option<&'a str> {
    fields.get(f).and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn secret(v: Option<&str>) -> Option<Zeroizing<String>> {
    v.map(|s| Zeroizing::new(s.to_string()))
}

/// A number field; a numeric string (as typed in the CLI) is accepted, anything else is an error.
pub(crate) fn number(
    fields: &std::collections::BTreeMap<String, Value>,
    f: &str,
    name: &str,
) -> Result<Option<u64>, Error> {
    match fields.get(f) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) if n.as_u64().is_some() => Ok(n.as_u64()),
        Some(Value::String(s)) if s.parse::<u64>().is_ok() => Ok(s.parse().ok()),
        Some(v) => Err(Error::Config(format!("{name}: bad {f} {v}"))),
    }
}

/// Resolve one host record into a target. Precedence (docs/records.md, "host"): the host's own
/// fields, then its identity, then values inherited from groups.
fn target(records: &Records, id: &str) -> Result<Target, Error> {
    let own = records
        .get(id)
        .filter(|r| text(r, "kind") == Some("host"))
        .ok_or_else(|| Error::Config(format!("no host {id}")))?;
    let e = model::effective(records, id);
    let name = text(own, "name").unwrap_or(id).to_string();
    let identity = text(&e, "identity").and_then(|i| records.get(i)).cloned().unwrap_or_default();
    let pick = |f: &str| text(own, f).or_else(|| text(&identity, f)).or_else(|| text(&e, f));
    // Trimmed: a phone keyboard adds a space after a word, and «192.0.2.1 » does not resolve.
    let user = pick("user")
        .map(|u| u.trim().to_string())
        .or_else(|| std::env::var("USER").or_else(|_| std::env::var("USERNAME")).ok())
        .ok_or_else(|| Error::Config(format!("{name}: no user")))?;
    let mut auth = Vec::new();
    if let Some(key) = pick("key").and_then(|k| records.get(k))
        && let Some(private) = text(key, "private")
    {
        auth.push(Auth::Key { private: Zeroizing::new(private.into()), passphrase: secret(text(key, "passphrase")) });
    }
    if let Some(p) = secret(pick("password")) {
        auth.push(Auth::Password(p));
    }
    let port = number(&e, "port", &name)?.map_or(Ok(22), u16::try_from);
    Ok(Target {
        address: text(&e, "address").map(str::trim).filter(|a| !a.is_empty()).unwrap_or(&name).trim().to_string(),
        port: port.map_err(|_| Error::Config(format!("{name}: bad port")))?,
        user,
        auth,
        keepalive: number(&e, "keepalive", &name)?.filter(|s| *s > 0).map(Duration::from_secs),
        name,
    })
}

/// Connection chain for host `id`, as OpenSSH builds it for `ProxyJump h1,h2,...`: the chain of
/// `h1` (following its own jump hosts), then `h2`... as given, then the host itself.
/// A missing hop or a loop is an error.
pub fn chain(records: &Records, id: &str) -> Result<Vec<Target>, Error> {
    fn walk(records: &Records, id: &str, seen: &mut Vec<String>, out: &mut Vec<Target>) -> Result<(), Error> {
        if seen.iter().any(|s| s == id) || seen.len() > 16 {
            return Err(Error::Config(format!("jump hosts loop through {id}")));
        }
        seen.push(id.to_string());
        if let Some(Value::Array(hops)) = model::effective(records, id).get("jump") {
            for (i, hop) in hops.iter().enumerate() {
                let hop = hop.as_str().ok_or_else(|| Error::Config(format!("{id}: bad jump entry")))?;
                if i == 0 {
                    walk(records, hop, seen, out)?;
                } else {
                    if seen.iter().any(|s| s == hop) {
                        return Err(Error::Config(format!("jump hosts loop through {hop}")));
                    }
                    out.push(target(records, hop)?);
                }
            }
        }
        out.push(target(records, id)?);
        Ok(())
    }
    let mut out = Vec::new();
    walk(records, id, &mut Vec::new(), &mut out)?;
    Ok(out)
}

pub fn known_hosts(records: &Records) -> Vec<KnownHost> {
    records
        .values()
        .filter(|r| text(r, "kind") == Some("known_host"))
        // A record without key fields is kept: it fails closed in `connect`.
        .filter_map(|r| {
            Some(KnownHost {
                host: text(r, "host")?.into(),
                key_type: text(r, "key_type").unwrap_or_default().into(),
                key: text(r, "key").unwrap_or_default().into(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::{quote, sh};

    /// Quoted text reads back the same in sh, and has no backslash inside quotes (fish reads one
    /// there as an escape, which would end the quoting elsewhere).
    #[cfg(unix)] // runs the quoted commands in sh (and fish, when there is one)
    #[test]
    fn quoting_for_sh_and_fish() {
        for s in ["plain", "it's", r"ends\", r"a\'b", "$(touch x) `y` \"z\" ; | & *", "two\nlines", ""] {
            let q = quote(s);
            let (mut inside, mut chars) = (false, q.chars());
            while let Some(c) = chars.next() {
                match (inside, c) {
                    (false, '\\') => assert!(chars.next().is_some(), "{q}"),
                    (_, '\'') => inside = !inside,
                    (true, '\\') => panic!("backslash inside quotes: {q}"),
                    (true, _) => {}
                    (false, c) => panic!("unquoted {c:?}: {q}"),
                }
            }
            assert!(!inside, "{q}");
            let out = std::process::Command::new("sh").arg("-c").arg(sh(&format!("printf %s {q}"))).output().unwrap();
            assert_eq!(String::from_utf8(out.stdout).unwrap(), s);
        }
    }
}
