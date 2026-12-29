//! SSH engine against real OpenSSH servers started on localhost as the current user, plus a
//! small russh server for password and keyboard-interactive login (an unprivileged sshd cannot
//! check passwords). Tests are skipped when /usr/sbin/sshd is missing; Unix only (file modes,
//! symlinks, the servers themselves).
#![cfg(unix)]

use sb_core::keys;
use sb_core::sftp::{self, content_hash};
use sb_core::ssh::{self, Auth, Error, KnownHost, Policy, Target};
use sb_core::tunnel::{self, Kind};
use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeroize::Zeroizing;

const SSHD: &str = "/usr/sbin/sshd";

struct Sshd {
    dir: PathBuf,
    port: u16,
    child: Child,
    /// `type base64` of the host key.
    host_key: String,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Sshd {
    fn log(&self) -> String {
        fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }
    fn target(&self, auth: Vec<Auth>) -> Target {
        Target {
            name: format!("sshd:{}", self.port),
            address: "127.0.0.1".into(),
            port: self.port,
            user: user(),
            auth,
            keepalive: None,
        }
    }
    fn known(&self) -> KnownHost {
        let mut p = self.host_key.split_whitespace();
        KnownHost {
            host: format!("[127.0.0.1]:{}", self.port),
            key_type: p.next().unwrap().into(),
            key: p.next().unwrap().into(),
        }
    }
}

fn user() -> String {
    String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap().trim().to_string()
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn start_sshd(name: &str, authorized: &str) -> Option<Sshd> {
    start_sshd_with(name, authorized, "Subsystem sftp internal-sftp\n")
}

/// `extra` is appended to sshd_config; `{dir}` in it is replaced by the server's directory.
fn start_sshd_with(name: &str, authorized: &str, extra: &str) -> Option<Sshd> {
    if !Path::new(SSHD).exists() {
        eprintln!("{SSHD} not found: test skipped");
        return None;
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sshd-{name}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let key = dir.join("host_key");
    let ok = Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key).status().unwrap();
    assert!(ok.success());
    fs::write(dir.join("authorized_keys"), authorized).unwrap();
    let port = free_port();
    let d = dir.display();
    fs::write(
        dir.join("sshd_config"),
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/host_key\nPidFile {d}/pid\n\
             AuthorizedKeysFile {d}/authorized_keys\nUsePAM no\nPasswordAuthentication no\n\
             KbdInteractiveAuthentication no\nStrictModes no\nAllowTcpForwarding yes\nLogLevel DEBUG1\n{}",
            extra.replace("{dir}", &d.to_string())
        ),
    )
    .unwrap();
    let log = fs::File::create(dir.join("log")).unwrap();
    let child = Command::new(SSHD)
        .args(["-D", "-e", "-f"])
        .arg(dir.join("sshd_config"))
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .unwrap();
    let host_key =
        fs::read_to_string(dir.join("host_key.pub")).unwrap().split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    let sshd = Sshd { dir, port, child, host_key };
    for _ in 0..100 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some(sshd);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("sshd did not start: {}", sshd.log());
}

/// Encrypted ed25519 client key: (auth, public line).
fn client_key() -> (Auth, String) {
    let (private, info) = keys::generate("ed25519", None, "client", Some("key pass")).unwrap();
    (Auth::Key { private, passphrase: Some(Zeroizing::new("key pass".into())) }, info.public)
}

async fn run(session: &ssh::Session, cmd: &str) -> (Option<u32>, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status =
        session.exec(cmd, |e, d| if e { err.extend_from_slice(d) } else { out.extend_from_slice(d) }).await.unwrap();
    (status, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn host_keys_auth_and_exec() {
    let (auth, public) = client_key();
    let Some(server) = start_sshd("direct", &public) else { return };
    let target = server.target(vec![auth.clone()]);
    let fp = keys::import(&fs::read_to_string(server.dir.join("host_key")).unwrap(), None).unwrap().1.fingerprint;

    // Unknown host, strict policy: refused before authentication.
    match ssh::connect(std::slice::from_ref(&target), &[], Policy::Strict).await {
        Err(Error::HostKeyUnknown { fingerprint, .. }) => assert_eq!(fingerprint, fp),
        other => panic!("expected unknown host, got {:?}", other.err()),
    }
    // Confirmed: only the fingerprint the user was shown is accepted.
    let other_fp = keys::generate("ed25519", None, "x", None).unwrap().1.fingerprint;
    let r = ssh::connect(std::slice::from_ref(&target), &[], Policy::Confirmed(vec![(target.name.clone(), other_fp)]))
        .await;
    assert!(matches!(r, Err(Error::HostKeyUnknown { .. })), "{:?}", r.err());
    let confirmed = Policy::Confirmed(vec![(target.name.clone(), fp.clone())]);
    let c = ssh::connect(std::slice::from_ref(&target), &[], confirmed).await.unwrap();
    assert_eq!(c.new_keys, [server.known()]);
    c.session.close().await.unwrap();
    // First contact with AcceptNew reports the key to store.
    let c = ssh::connect(std::slice::from_ref(&target), &[], Policy::AcceptNew).await.unwrap();
    assert_eq!(c.new_keys, [server.known()]);
    assert_eq!(run(&c.session, "echo out; echo err >&2; exit 3").await, (Some(3), "out\n".into(), "err\n".into()));
    c.session.close().await.unwrap();

    // Known key: connects with the strict policy and stores nothing new.
    let c = ssh::connect(std::slice::from_ref(&target), &[server.known()], Policy::Strict).await.unwrap();
    assert!(c.new_keys.is_empty());

    // A different key on record: refused, even with AcceptNew, before any login attempt.
    let accepted = server.log().matches("Accepted publickey").count();
    let (_, other) = keys::generate("ed25519", None, "x", None).unwrap();
    let mut p = other.public.split_whitespace();
    let wrong =
        KnownHost { host: server.known().host, key_type: p.next().unwrap().into(), key: p.next().unwrap().into() };
    match ssh::connect(std::slice::from_ref(&target), &[wrong], Policy::AcceptNew).await {
        Err(e @ Error::HostKeyChanged { .. }) => assert!(e.to_string().contains("HAS CHANGED")),
        other => panic!("expected changed key, got {:?}", other.err()),
    }
    assert_eq!(server.log().matches("Accepted publickey").count(), accepted);

    // A damaged record for this host fails closed, even with AcceptNew.
    let damaged = KnownHost { host: server.known().host, key_type: "ssh-ed25519".into(), key: "garbage".into() };
    let r = ssh::connect(std::slice::from_ref(&target), &[damaged], Policy::AcceptNew).await;
    assert!(matches!(r, Err(Error::Config(ref m)) if m.contains("damaged")), "{:?}", r.err());

    // Key not in authorized_keys, and an encrypted key without its passphrase.
    let (stranger, _) = client_key();
    let r = ssh::connect(&[server.target(vec![stranger])], &[server.known()], Policy::Strict).await;
    assert!(matches!(r, Err(Error::Auth { .. })), "{:?}", r.err());
    let Auth::Key { private, .. } = auth else { unreachable!() };
    let r = ssh::connect(
        &[server.target(vec![Auth::Key { private, passphrase: None }])],
        &[server.known()],
        Policy::Strict,
    )
    .await;
    assert!(matches!(r, Err(Error::Config(m)) if m.contains("passphrase")));
}

#[tokio::test(flavor = "multi_thread")]
async fn proxy_jump_chain_of_three() {
    let (auth, public) = client_key();
    let (Some(a), Some(b), Some(c)) =
        (start_sshd("jump-a", &public), start_sshd("jump-b", &public), start_sshd("jump-c", &public))
    else {
        return;
    };
    let chain = [a.target(vec![auth.clone()]), b.target(vec![auth.clone()]), c.target(vec![auth])];
    let conn = ssh::connect(&chain, &[], Policy::AcceptNew).await.unwrap();
    assert_eq!(conn.new_keys, [a.known(), b.known(), c.known()]);
    assert_eq!(run(&conn.session, "echo end of chain").await.1, "end of chain\n");
    // Each hop really carried the next connection.
    assert!(a.log().contains(&format!("target 127.0.0.1 port {}", b.port)), "{}", a.log());
    assert!(b.log().contains(&format!("target 127.0.0.1 port {}", c.port)), "{}", b.log());

    // A confirmed key counts only for the host it was shown for: with a's and b's keys swapped,
    // the first hop is still unknown.
    let fp = |s: &Sshd| keys::import(&fs::read_to_string(s.dir.join("host_key")).unwrap(), None).unwrap().1.fingerprint;
    let swapped = Policy::Confirmed(vec![(chain[0].name.clone(), fp(&b)), (chain[1].name.clone(), fp(&a))]);
    match ssh::connect(&chain[..2], &[], swapped).await {
        Err(Error::HostKeyUnknown { host, .. }) => assert_eq!(host, chain[0].name),
        other => panic!("expected unknown host, got {:?}", other.err()),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn pty_shell_and_copy_id() {
    let (auth, public) = client_key();
    let Some(server) = start_sshd("shell", &public) else { return };
    let conn = ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap();

    let mut ch = conn.session.shell("xterm-256color", 80, 24).await.unwrap();
    ch.data(&b"echo $((6*7)); exit\n"[..]).await.unwrap();
    let mut out = Vec::new();
    while let Some(msg) = ch.wait().await {
        if let russh::ChannelMsg::Data { data } = msg {
            out.extend_from_slice(&data);
        }
    }
    assert!(String::from_utf8_lossy(&out).contains("42"));

    let file = server.dir.join("copy-id").join("authorized_keys");
    let path = file.to_str().unwrap();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIE0ther other@host").unwrap(); // no trailing newline
    let (_, new_key) = keys::generate("ed25519", None, "it's me", None).unwrap();
    assert!(conn.session.copy_id(&new_key.public, path).await.unwrap());
    assert!(!conn.session.copy_id(&new_key.public, path).await.unwrap());
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert_eq!(text.lines().nth(1), Some(new_key.public.as_str()));
    assert!(conn.session.copy_id("not a key", path).await.is_err());
    // A backslash in the comment is written as is (echo in dash/zsh would cut the line at \c).
    let (_, windows) = keys::generate("ed25519", None, r"CONTOSO\carol@WS01", None).unwrap();
    assert!(conn.session.copy_id(&windows.public, path).await.unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap().lines().last(), Some(windows.public.as_str()));
    // A comment with a line break cannot smuggle in a second key.
    let (_, k) = keys::generate("ed25519", None, "x", None).unwrap();
    let two_lines = format!("{}\nssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIE0ther evil", k.public);
    assert!(conn.session.copy_id(&two_lines, path).await.is_err());
    // A commented-out copy of the key does not count as present.
    let (_, commented) = keys::generate("ed25519", None, "c", None).unwrap();
    fs::write(&file, format!("# {}\n", commented.public)).unwrap();
    assert!(conn.session.copy_id(&commented.public, path).await.unwrap());
}

// --- password and keyboard-interactive, against an in-process russh server ---

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Password,
    KeyboardOnly,
    /// keyboard-interactive asking for a one-time code: a stored password must not be sent.
    OneTimeCode,
    /// Password login works, exec requests are refused.
    RefuseExec,
}

#[derive(Clone)]
struct PasswordServer {
    mode: Mode,
}

impl russh::server::Handler for PasswordServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<russh::server::Auth, Self::Error> {
        let ok = matches!(self.mode, Mode::Password | Mode::RefuseExec) && password == "s3cret";
        Ok(if ok { russh::server::Auth::Accept } else { russh::server::Auth::reject() })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        response: Option<russh::server::Response<'a>>,
    ) -> Result<russh::server::Auth, Self::Error> {
        Ok(match response {
            None if self.mode == Mode::KeyboardOnly => russh::server::Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            },
            None if self.mode == Mode::OneTimeCode => russh::server::Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Verification code: ".into(), false)].into(),
            },
            Some(mut r) => match r.next().as_deref() == Some(b"s3cret") {
                true => russh::server::Auth::Accept,
                false => russh::server::Auth::reject(),
            },
            None => russh::server::Auth::reject(),
        })
    }

    async fn channel_open_session(
        &mut self,
        _: russh::Channel<russh::server::Msg>,
        reply: russh::server::ChannelOpenHandle,
        _: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: russh::ChannelId,
        _: &[u8],
        session: &mut russh::server::Session,
    ) -> Result<(), Self::Error> {
        if self.mode == Mode::RefuseExec {
            return session.channel_failure(channel);
        }
        session.data(channel, "pong")?;
        session.exit_status_request(channel, 0)?;
        session.eof(channel)?;
        session.close(channel)
    }
}

async fn password_server(mode: Mode) -> u16 {
    let (private, _) = keys::generate("ed25519", None, "host", None).unwrap();
    let key = russh::keys::PrivateKey::from_openssh(private.as_bytes()).unwrap();
    let config = Arc::new(russh::server::Config { keys: vec![key], ..Default::default() });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let config = config.clone();
            tokio::spawn(async move {
                if let Ok(session) = russh::server::run_stream(config, socket, PasswordServer { mode }).await {
                    let _ = session.await;
                }
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn password_and_keyboard_interactive() {
    let pw = |p: &str| Auth::Password(Zeroizing::new(p.into()));
    for mode in [Mode::Password, Mode::KeyboardOnly] {
        let port = password_server(mode).await;
        let t = |p: &str| Target {
            name: "pw".into(),
            address: "127.0.0.1".into(),
            port,
            user: "u".into(),
            auth: vec![pw(p)],
            keepalive: None,
        };
        let conn = ssh::connect(&[t("s3cret")], &[], Policy::AcceptNew).await.unwrap();
        assert_eq!(run(&conn.session, "ping").await, (Some(0), "pong".into(), String::new()));
        let r = ssh::connect(&[t("wrong")], &[], Policy::AcceptNew).await;
        assert!(matches!(r, Err(Error::Auth { .. })), "{:?}", r.err());
    }
}

#[test]
fn chain_from_records() {
    use serde_json::json;
    let rec = |v: serde_json::Value| -> std::collections::BTreeMap<String, serde_json::Value> {
        serde_json::from_value(v).unwrap()
    };
    let records: sb_core::model::Records = [
        ("g", json!({"kind": "group", "user": "admin", "key": "k1"})),
        ("k1", json!({"kind": "key", "private": "PRIVATE-1", "passphrase": "pp"})),
        ("i", json!({"kind": "identity", "user": "ops", "password": "pw"})),
        ("bastion", json!({"kind": "host", "name": "bastion", "address": "b.example", "port": 2222, "group": "g"})),
        ("web", json!({"kind": "host", "name": "web", "address": "192.0.2.5", "jump": ["bastion"], "identity": "i", "keepalive": 30})),
        ("loop", json!({"kind": "host", "name": "loop", "jump": ["loop"]})),
    ]
    .into_iter()
    .map(|(id, v)| (id.to_string(), rec(v)))
    .collect();
    let chain = ssh::chain(&records, "web").unwrap();
    assert_eq!(chain.len(), 2);
    let (b, w) = (&chain[0], &chain[1]);
    assert_eq!(
        (b.address.as_str(), b.port, b.user.as_str(), b.known_name()),
        ("b.example", 2222, "admin", "[b.example]:2222".into())
    );
    assert!(
        matches!(&b.auth[..], [Auth::Key { private, passphrase: Some(p) }] if private.as_str() == "PRIVATE-1" && p.as_str() == "pp")
    );
    assert_eq!(
        (w.address.as_str(), w.port, w.user.as_str(), w.known_name()),
        ("192.0.2.5", 22, "ops", "192.0.2.5".into())
    );
    assert!(matches!(&w.auth[..], [Auth::Password(p)] if p.as_str() == "pw"));
    assert_eq!(w.keepalive, Some(Duration::from_secs(30)));
    assert!(ssh::chain(&records, "loop").is_err());
    assert!(ssh::chain(&records, "g").is_err());

    let mut records = records;
    for (id, v) in [
        // Identity beats the group; the group's key still applies.
        ("g-web", json!({"kind": "host", "name": "g-web", "group": "g", "identity": "i"})),
        // Nested ProxyJump: app -> b2 -> b1.
        ("b1", json!({"kind": "host", "name": "b1", "user": "u"})),
        ("b2", json!({"kind": "host", "name": "b2", "user": "u", "jump": ["b1"]})),
        ("app", json!({"kind": "host", "name": "app", "user": "u", "jump": ["b2"], "port": "2200"})),
        ("x", json!({"kind": "host", "name": "x", "user": "u", "jump": ["y"]})),
        ("y", json!({"kind": "host", "name": "y", "user": "u", "jump": ["x"]})),
        ("badport", json!({"kind": "host", "name": "badport", "user": "u", "port": "ssh"})),
        ("gone", json!({"kind": "host", "name": "gone", "user": "u", "jump": ["deleted-id"]})),
    ] {
        records.insert(id.to_string(), rec(v));
    }
    let gw = &ssh::chain(&records, "g-web").unwrap()[0];
    assert_eq!(gw.user, "ops");
    assert!(
        matches!(&gw.auth[..], [Auth::Key { private, .. }, Auth::Password(p)] if private.as_str() == "PRIVATE-1" && p.as_str() == "pw")
    );
    let names: Vec<String> = ssh::chain(&records, "app").unwrap().iter().map(|t| t.name.clone()).collect();
    assert_eq!(names, ["b1", "b2", "app"]);
    assert_eq!(ssh::chain(&records, "app").unwrap()[2].port, 2200);
    assert!(ssh::chain(&records, "x").is_err());
    assert!(ssh::chain(&records, "badport").is_err());
    assert!(ssh::chain(&records, "gone").is_err());

    // Typed on a phone: a space after the address (and the user) is not part of them (2026-12-14:
    // «192.0.2.1 » did not resolve on Windows, os error 11001).
    records.insert(
        "router".into(),
        rec(json!({"kind": "host", "name": "router", "address": "192.0.2.1 ", "user": " root "})),
    );
    let r = &ssh::chain(&records, "router").unwrap()[0];
    assert_eq!((r.address.as_str(), r.user.as_str()), ("192.0.2.1", "root"));
}

/// The steps of a connection, for the connection log; a name that does not resolve says so, with
/// the address as written.
#[tokio::test(flavor = "multi_thread")]
async fn connection_steps_and_unresolvable_names() {
    let (auth, public) = client_key();
    let Some(server) = start_sshd("steps", &public) else { return };
    let steps = std::sync::Mutex::new(Vec::new());
    let log = |s: ssh::Step| steps.lock().unwrap().push((s.step, s.detail));
    let c = ssh::connect_logged(&[server.target(vec![auth.clone()])], &[server.known()], Policy::Strict, &log)
        .await
        .unwrap();
    c.session.close().await.unwrap();
    let got: Vec<&str> = steps.lock().unwrap().iter().map(|(s, _)| *s).collect();
    assert_eq!(got, ["resolve", "resolved", "tcp", "key_known", "auth_key", "auth_ok"]);
    let fp = server.known().fingerprint().unwrap();
    assert!(steps.lock().unwrap().iter().any(|(s, d)| *s == "key_known" && *d == fp));

    let mut nowhere = server.target(vec![auth]);
    nowhere.address = "no-such-host.invalid".into();
    steps.lock().unwrap().clear();
    match ssh::connect_logged(&[nowhere], &[], Policy::Strict, &log).await {
        Err(e @ Error::Resolve { .. }) => assert!(e.to_string().contains("«no-such-host.invalid»"), "{e}"),
        other => panic!("expected a resolve error, got {:?}", other.err()),
    }
    let got: Vec<&str> = steps.lock().unwrap().iter().map(|(s, _)| *s).collect();
    assert_eq!(got, ["resolve"]);

    // Nothing listening: unreachable, with the address.
    let mut closed = server.target(vec![]);
    closed.port = free_port();
    let r = ssh::connect(&[closed], &[], Policy::Strict).await;
    assert!(matches!(r, Err(Error::Unreachable { .. })), "{:?}", r.err());
}

#[tokio::test(flavor = "multi_thread")]
async fn password_edge_cases() {
    let target = |port: u16, auth: Vec<Auth>| Target {
        name: "pw".into(),
        address: "127.0.0.1".into(),
        port,
        user: "u".into(),
        auth,
        keepalive: None,
    };
    let pw = || Auth::Password(Zeroizing::new("s3cret".into()));

    // An unusable key (encrypted, no passphrase) does not stop the password that follows.
    let port = password_server(Mode::Password).await;
    let (locked, _) = keys::generate("ed25519", None, "k", Some("pp")).unwrap();
    let auth = vec![Auth::Key { private: locked, passphrase: None }, pw()];
    let conn = ssh::connect(&[target(port, auth)], &[], Policy::AcceptNew).await.unwrap();
    assert_eq!(run(&conn.session, "ping").await.1, "pong");

    // A one-time-code prompt is not answered with the stored password.
    let port = password_server(Mode::OneTimeCode).await;
    let r = ssh::connect(&[target(port, vec![pw()])], &[], Policy::AcceptNew).await;
    assert!(matches!(r, Err(Error::Auth { .. })), "{:?}", r.err());

    // A refused exec request is an error, not a hang.
    let port = password_server(Mode::RefuseExec).await;
    let conn = ssh::connect(&[target(port, vec![pw()])], &[], Policy::AcceptNew).await.unwrap();
    let r =
        tokio::time::timeout(Duration::from_secs(10), conn.session.exec("ping", |_, _| {})).await.expect("exec hung");
    assert!(matches!(r, Err(Error::Config(m)) if m.contains("refused")));
}

// --- tunnels: curl through each kind, like a user would ---

/// Minimal HTTP server answering every request with `body`.
async fn http_server(body: &'static str) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut buf, mut got) = (vec![0u8; 4096], Vec::new());
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let resp =
                    format!("HTTP/1.0 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    port
}

/// (success, body) of `curl -s`; None when curl is not installed.
async fn curl(args: Vec<String>) -> Option<(bool, String)> {
    tokio::task::spawn_blocking(move || {
        let o = Command::new("curl").args(["-s", "--max-time", "10"]).args(&args).output().ok()?;
        Some((o.status.success(), String::from_utf8_lossy(&o.stdout).into_owned()))
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn tunnels_local_remote_dynamic() {
    let (auth, public) = client_key();
    let Some(server) = start_sshd("tunnels", &public) else { return };
    if curl(vec!["--version".into()]).await.is_none() {
        eprintln!("curl not found: test skipped");
        return;
    }
    let web = http_server("hello via tunnel").await;
    let conn = ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap();
    let session = Arc::new(conn.session);
    let rule = |kind, target: Option<(String, u16)>| tunnel::Rule {
        kind,
        bind_address: "127.0.0.1".into(),
        bind_port: 0,
        target,
    };
    let to_web = Some(("127.0.0.1".to_string(), web));
    let ok = (true, "hello via tunnel".to_string());

    // -L: here -> server -> web.
    let local = tunnel::start(&session, rule(Kind::Local, to_web.clone())).await.unwrap();
    assert_eq!(curl(vec![format!("http://127.0.0.1:{}/", local.port)]).await.unwrap(), ok);
    assert_eq!(local.stats.total.load(Relaxed), 1);
    assert!(local.stats.sent.load(Relaxed) > 0 && local.stats.received.load(Relaxed) > 0);

    // -D: SOCKS5, the name is resolved on the server side.
    let socks = tunnel::start(&session, rule(Kind::Dynamic, None)).await.unwrap();
    let proxy = format!("127.0.0.1:{}", socks.port);
    assert_eq!(
        curl(vec!["--socks5-hostname".into(), proxy.clone(), format!("http://localhost:{web}/")]).await.unwrap(),
        ok
    );
    let closed = free_port();
    assert!(!curl(vec!["--socks5-hostname".into(), proxy, format!("http://127.0.0.1:{closed}/")]).await.unwrap().0);
    for _ in 0..50 {
        if socks.stats.failed.load(Relaxed) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(socks.stats.failed.load(Relaxed), 1);
    assert!(socks.stats.last_error().unwrap().contains(&closed.to_string()));

    // -R: the server listens; connections come back here to the web server.
    let remote = tunnel::start(&session, rule(Kind::Remote, to_web.clone())).await.unwrap();
    assert_ne!(remote.port, 0);
    assert_eq!(curl(vec![format!("http://127.0.0.1:{}/", remote.port)]).await.unwrap(), ok);
    assert_eq!(remote.stats.total.load(Relaxed), 1);

    // Stopping closes the ports.
    let (lp, rp) = (local.port, remote.port);
    local.stop().await.unwrap();
    remote.stop().await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!curl(vec![format!("http://127.0.0.1:{lp}/")]).await.unwrap().0);
    assert!(!curl(vec![format!("http://127.0.0.1:{rp}/")]).await.unwrap().0);
}

// --- SFTP ---

/// A fresh key, added to the server's authorized keys.
fn client_key_for(server: &Sshd) -> Auth {
    let (auth, public) = client_key();
    let mut keys = fs::read_to_string(server.dir.join("authorized_keys")).unwrap();
    keys += &format!("\n{public}\n");
    fs::write(server.dir.join("authorized_keys"), keys).unwrap();
    auth
}

/// The partial file `name.<tag>.part` in `dir`, if any.
fn part_of(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).find(|p| {
        let f = p.file_name().unwrap().to_string_lossy();
        f.starts_with(&format!("{name}.")) && f.ends_with(".part")
    })
}

async fn sftp_to(server: &Sshd, auth: Auth) -> sftp::Sftp {
    let conn = ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap();
    sftp::open(&Arc::new(conn.session)).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn sftp_browse_transfer_and_resume() {
    use std::os::unix::fs::PermissionsExt;
    let (auth, public) = client_key();
    let Some(server) = start_sshd("sftp", &public) else { return };
    let fs_ = sftp_to(&server, auth).await;
    let root = server.dir.join("files");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "aaa").unwrap();
    let r = root.to_str().unwrap();
    let at = |name: &str| format!("{r}/{name}");

    assert!(fs_.home().await.unwrap().starts_with('/'));
    let list = fs_.list(r).await.unwrap();
    let names: Vec<(&str, sftp::Kind, u64)> =
        list.iter().map(|e| (e.name.as_str(), e.kind, if e.kind == sftp::Kind::File { e.size } else { 0 })).collect();
    assert_eq!(names, [("sub", sftp::Kind::Dir, 0), ("a.txt", sftp::Kind::File, 3)]);
    fs_.chmod(&at("a.txt"), 0o640).await.unwrap();
    assert_eq!(fs_.stat(&at("a.txt")).await.unwrap().mode, 0o640);

    // 3 MiB up and back down; a cancelled download resumes from its .part file.
    let data: Vec<u8> = (0..3u32 << 20).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let local = server.dir.join("big.bin");
    fs::write(&local, &data).unwrap();
    fs_.upload(&local, &at("big.bin"), &AtomicBool::new(false), |_, _| {}).await.unwrap();
    assert!(fs::read(root.join("big.bin")).unwrap() == data && part_of(&root, "big.bin").is_none());

    let back = server.dir.join("back.bin");
    let cancel = AtomicBool::new(false);
    let first = fs_.download(&at("big.bin"), &back, &cancel, |done, _| cancel.store(done > 0, Relaxed)).await;
    assert!(matches!(first, Err(Error::Cancelled)));
    let part = part_of(&server.dir, "back.bin").unwrap();
    assert_eq!(fs::metadata(&part).unwrap().permissions().mode() & 0o777, 0o600); // private while incomplete
    let partial = fs::metadata(&part).unwrap().len();
    assert!(!back.exists() && partial > 0 && partial < data.len() as u64);
    let mut resumed_at = None;
    fs_.download(&at("big.bin"), &back, &AtomicBool::new(false), |done, total| {
        resumed_at.get_or_insert(done);
        assert_eq!(total, data.len() as u64);
    })
    .await
    .unwrap();
    assert_eq!(resumed_at, Some(partial));
    assert!(fs::read(&back).unwrap() == data && !part.exists());

    // A cancelled upload resumes from the remote .part file, which stays private meanwhile.
    let cancel = AtomicBool::new(false);
    let first = fs_.upload(&local, &at("up.bin"), &cancel, |done, _| cancel.store(done > 0, Relaxed)).await;
    assert!(matches!(first, Err(Error::Cancelled)));
    let rpart = part_of(&root, "up.bin").unwrap();
    let have = fs::metadata(&rpart).unwrap().len();
    assert!(have > 0 && have < data.len() as u64);
    assert_eq!(fs::metadata(&rpart).unwrap().permissions().mode() & 0o777, 0o600);
    let mut resumed_at = None;
    fs_.upload(&local, &at("up.bin"), &AtomicBool::new(false), |done, _| {
        resumed_at.get_or_insert(done);
    })
    .await
    .unwrap();
    assert_eq!(resumed_at, Some(have));
    assert!(fs::read(root.join("up.bin")).unwrap() == data);

    // Server to server (here both ends are the same server, over two connections).
    let other = sftp_to(&server, client_key_for(&server)).await;
    fs_.copy_to(&at("big.bin"), &other, &at("copy.bin"), &AtomicBool::new(false), |_, _| {}).await.unwrap();
    assert!(fs::read(root.join("copy.bin")).unwrap() == data && part_of(&root, "copy.bin").is_none());

    fs_.mkdir(&at("new")).await.unwrap();
    fs_.rename(&at("a.txt"), &at("new/b.txt")).await.unwrap();
    assert_eq!(fs::read_to_string(root.join("new/b.txt")).unwrap(), "aaa");
    fs_.remove(&at("new/b.txt")).await.unwrap();
    fs_.remove(&at("new")).await.unwrap();
    assert!(!root.join("new").exists());
}

/// Stand-in for sudo on the test server: `-S -p '' --` checks the password line on stdin,
/// `-n --` fails as sudo does when a password is needed. It runs the command as the same user;
/// the test server's SFTP is read-only, so only the sudo path can write.
const FAKE_SUDO: &str = r#"#!/bin/sh
case "$1" in
  -S) IFS= read -r pw; [ "$pw" = "pw" ] || { echo "Sorry, try again." >&2; exit 1; }; shift 3 ;;
  -n) echo "sudo: a password is required" >&2; exit 1 ;;
esac
[ "$1" = "--" ] && shift
exec "$@"
"#;

#[tokio::test(flavor = "multi_thread")]
async fn sftp_save_atomic_conflict_and_sudo() {
    use std::os::unix::fs::PermissionsExt;
    let (auth, public) = client_key();
    let Some(server) = start_sshd("save", &public) else { return };
    let fs_ = sftp_to(&server, auth.clone()).await;
    let root = server.dir.join("etc");
    fs::create_dir_all(&root).unwrap();
    let conf = root.join("app.conf");
    fs::write(&conf, "old\n").unwrap();
    fs::set_permissions(&conf, fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink(&conf, root.join("link.conf")).unwrap();
    let (c, link) = (conf.to_str().unwrap().to_string(), root.join("link.conf").to_str().unwrap().to_string());

    // Saved through the symlink: link kept, target updated, permissions kept, old content returned.
    let prev = fs_.save(&link, b"new\n", Some(content_hash(b"old\n")), None).await.unwrap();
    assert_eq!(prev, b"old\n");
    assert!(fs::symlink_metadata(root.join("link.conf")).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_to_string(&conf).unwrap(), "new\n");
    assert_eq!(fs::metadata(&conf).unwrap().permissions().mode() & 0o777, 0o640);
    // A file whose group is not the login's primary group keeps it (written in place).
    let groups = String::from_utf8(Command::new("id").arg("-G").output().unwrap().stdout).unwrap();
    if let Some(other) = groups.split_whitespace().nth(1) {
        assert!(Command::new("chgrp").arg(other).arg(&conf).status().unwrap().success());
        let gid = || std::os::unix::fs::MetadataExt::gid(&fs::metadata(&conf).unwrap());
        let before = gid();
        fs_.save(&c, b"new\n", None, None).await.unwrap();
        assert_eq!(gid(), before);
    }
    // Changed on the server since it was opened: nothing written.
    let r = fs_.save(&c, b"mine\n", Some(content_hash(b"old\n")), None).await;
    assert!(matches!(r, Err(Error::Changed(_))));
    assert_eq!(fs::read_to_string(&conf).unwrap(), "new\n");
    // A new file; size limit for the editor; no temp files left.
    assert_eq!(fs_.save(&format!("{}/fresh.conf", root.display()), b"hi", None, None).await.unwrap(), b"");
    assert!(fs_.read_file(&c, 2).await.is_err());
    assert_eq!(fs_.read_file(&c, 100).await.unwrap(), b"new\n");
    let names: Vec<String> =
        fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert!(names.iter().all(|n| !n.contains("sbsave")), "{names:?}");

    // Read-only SFTP: only sudo can write.
    // A login shell that talks (BASH_ENV) must not confuse the sudo path.
    let extra = "Subsystem sftp internal-sftp -R\nSetEnv PATH={dir}/bin:/usr/bin:/bin BASH_ENV={dir}/chatty.sh\n";
    let Some(ro) = start_sshd_with("save-sudo", &public, extra) else { return };
    fs::create_dir_all(ro.dir.join("bin")).unwrap();
    fs::write(ro.dir.join("bin/sudo"), FAKE_SUDO).unwrap();
    fs::write(ro.dir.join("chatty.sh"), "echo Welcome to the server\n").unwrap();
    fs::set_permissions(ro.dir.join("bin/sudo"), fs::Permissions::from_mode(0o755)).unwrap();
    let target = ro.dir.join("root-owned.conf");
    fs::write(&target, "root content\n").unwrap();
    let t = target.to_str().unwrap();
    let fs_ = sftp_to(&ro, auth).await;
    let opened = Some(content_hash(b"root content\n"));
    assert!(matches!(fs_.save(t, b"edited\n", opened, None).await, Err(Error::PermissionDenied(_))));
    assert!(fs_.save(t, b"edited\n", opened, Some("wrong")).await.is_err());
    assert!(fs_.save(t, b"edited\n", opened, Some("")).await.is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "root content\n");
    assert_eq!(fs_.save(t, b"edited\n", opened, Some("pw")).await.unwrap(), b"root content\n");
    assert_eq!(fs::read_to_string(&target).unwrap(), "edited\n");
    let left: Vec<_> = fs::read_dir("/tmp")
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".sbsave-"))
        .collect();
    assert!(left.is_empty(), "temp files left: {left:?}");
    // Bigger than a channel window, with the first step failing: an error, not a hang.
    let big = vec![b'x'; 4 << 20];
    let r = tokio::time::timeout(Duration::from_secs(20), fs_.save(t, &big, None, Some("wrong"))).await.expect("hung");
    assert!(r.is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "edited\n");
}

/// TCP proxy to `port` whose connections can all be cut at once, to simulate a network drop.
async fn cuttable_proxy(port: u16) -> (u16, tokio::sync::watch::Sender<bool>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = listener.local_addr().unwrap().port();
    let (cut, watch) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let mut watch = watch.clone();
            tokio::spawn(async move {
                let mut server = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut client, &mut server) => {}
                    _ = watch.wait_for(|c| *c) => {}
                }
            });
        }
    });
    (proxy, cut)
}

#[tokio::test(flavor = "multi_thread")]
async fn transfer_resumes_after_connection_drop() {
    let (auth, public) = client_key();
    let Some(server) = start_sshd("drop", &public) else { return };
    let data: Vec<u8> = (0..4u32 << 20).map(|i| (i.wrapping_mul(2_246_822_519) >> 11) as u8).collect();
    let remote = server.dir.join("big.bin");
    fs::write(&remote, &data).unwrap();
    let remote = remote.to_str().unwrap().to_string();
    let local = server.dir.join("copy.bin");

    let (proxy, cut) = cuttable_proxy(server.port).await;
    let mut via_proxy = server.target(vec![auth.clone()]);
    via_proxy.port = proxy;
    let known = KnownHost { host: format!("[127.0.0.1]:{proxy}"), ..server.known() };
    let conn = ssh::connect(&[via_proxy], &[known], Policy::Strict).await.unwrap();
    let files = sftp::open(&Arc::new(conn.session)).await.unwrap();
    let dropped = files
        .download(&remote, &local, &AtomicBool::new(false), |done, _| {
            if done > 0 {
                let _ = cut.send(true); // the network goes away after the first chunk
            }
        })
        .await;
    assert!(dropped.is_err() && !matches!(dropped, Err(Error::Cancelled)), "{:?}", dropped.err());
    let partial = part_of(&server.dir, "copy.bin").map_or(0, |p| fs::metadata(p).unwrap().len());
    assert!(partial > 0 && partial < data.len() as u64, "{partial}");

    // A new connection picks up where the old one stopped.
    let files = sftp_to(&server, auth).await;
    let mut resumed_at = None;
    files
        .download(&remote, &local, &AtomicBool::new(false), |done, _| {
            resumed_at.get_or_insert(done);
        })
        .await
        .unwrap();
    assert_eq!(resumed_at, Some(partial));
    assert!(fs::read(&local).unwrap() == data);
}

// --- regressions from the review of steps 5-6 ---

#[tokio::test(flavor = "multi_thread")]
async fn sftp_permissions_parts_and_limits() {
    use std::os::unix::fs::PermissionsExt;
    let (auth, public) = client_key();
    let Some(server) = start_sshd("sftp-perms", &public) else { return };
    let files = sftp_to(&server, auth).await;
    let root = server.dir.join("data");
    fs::create_dir_all(&root).unwrap();
    let r = root.to_str().unwrap();
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let never = AtomicBool::new(false);

    // A private key stays private both ways; an existing remote file keeps its mode.
    let key = server.dir.join("id_test");
    fs::write(&key, "secret").unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    files.upload(&key, &format!("{r}/id_test"), &never, |_, _| {}).await.unwrap();
    assert_eq!(mode(&root.join("id_test")), 0o600);
    fs::write(root.join("shared.txt"), "x").unwrap();
    fs::set_permissions(root.join("shared.txt"), fs::Permissions::from_mode(0o640)).unwrap();
    files.upload(&key, &format!("{r}/shared.txt"), &never, |_, _| {}).await.unwrap();
    assert_eq!(mode(&root.join("shared.txt")), 0o640);
    files.download(&format!("{r}/id_test"), &server.dir.join("got"), &never, |_, _| {}).await.unwrap();
    assert_eq!(mode(&server.dir.join("got")), 0o600);

    // A .part left by another file is not continued.
    let a: Vec<u8> = vec![b'a'; 3 << 20];
    let b: Vec<u8> = vec![b'b'; 3 << 20];
    fs::write(root.join("a.sql"), &a).unwrap();
    fs::write(root.join("b.sql"), &b).unwrap();
    let out = server.dir.join("dump.sql");
    let cancel = AtomicBool::new(false);
    let first = files.download(&format!("{r}/a.sql"), &out, &cancel, |done, _| cancel.store(done > 0, Relaxed)).await;
    assert!(matches!(first, Err(Error::Cancelled)));
    files.download(&format!("{r}/b.sql"), &out, &never, |_, _| {}).await.unwrap();
    assert!(fs::read(&out).unwrap() == b);

    // A file growing while it is read downloads fine.
    let log = root.join("app.log");
    fs::write(&log, vec![b'l'; 1 << 20]).unwrap();
    files
        .download(&format!("{r}/app.log"), &server.dir.join("app.log"), &never, |done, _| {
            if done > 0 && done < 1 << 20 {
                let mut f = fs::OpenOptions::new().append(true).open(&log).unwrap();
                std::io::Write::write_all(&mut f, b"more lines\n").unwrap();
            }
        })
        .await
        .unwrap();

    // Sizes from stat are not trusted for the limit.
    assert!(files.read_file("/proc/self/status", 10).await.is_err());

    // remove() deletes symlinks themselves, also dangling ones.
    fs::create_dir(root.join("dir")).unwrap();
    std::os::unix::fs::symlink(root.join("dir"), root.join("to-dir")).unwrap();
    std::os::unix::fs::symlink(root.join("gone"), root.join("dangling")).unwrap();
    files.remove(&format!("{r}/to-dir")).await.unwrap();
    files.remove(&format!("{r}/dangling")).await.unwrap();
    assert!(root.join("dir").is_dir() && fs::symlink_metadata(root.join("to-dir")).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn exec_input_does_not_block_on_early_exit() {
    let (auth, public) = client_key();
    let Some(server) = start_sshd("exec-input", &public) else { return };
    let conn = ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap();
    let input = vec![b'x'; 8 << 20];
    let r = tokio::time::timeout(Duration::from_secs(20), conn.session.exec_input("exit 1", Some(&input), |_, _| {}))
        .await
        .expect("hung");
    assert_eq!(r.unwrap(), Some(1));
    let mut n = 0;
    let r = conn
        .session
        .exec_input("wc -c", Some(&input), |e, d| {
            if !e {
                n += String::from_utf8_lossy(d).trim().parse::<usize>().unwrap_or(0)
            }
        })
        .await;
    assert_eq!((r.unwrap(), n), (Some(0), 8 << 20));
}

/// Sends `size` bytes to every connection, never reads.
async fn firehose(size: usize) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            tokio::spawn(async move {
                let chunk = vec![b'z'; 1 << 16];
                for _ in 0..size / chunk.len() {
                    if s.write_all(&chunk).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread")]
async fn tunnel_slow_clients_and_closed_targets() {
    let (auth, public) = client_key();
    let Some(server) = start_sshd("tunnel-slow", &public) else { return };
    let conn = ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap();
    let session = Arc::new(conn.session);
    let rule = |port: u16, target: u16| tunnel::Rule {
        kind: Kind::Local,
        bind_address: "127.0.0.1".into(),
        bind_port: port,
        target: Some(("127.0.0.1".into(), target)),
    };

    // A client that never reads must not freeze the rest of the connection.
    let hose = tunnel::start(&session, rule(0, firehose(64 << 20).await)).await.unwrap();
    let _idle = tokio::net::TcpStream::connect(("127.0.0.1", hose.port)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let r = tokio::time::timeout(Duration::from_secs(10), run(&session, "echo alive")).await.expect("session frozen");
    assert_eq!(r.1, "alive\n");
    for _ in 0..100 {
        if hose.stats.failed.load(Relaxed) > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(hose.stats.last_error().unwrap_or_default().contains("stopped reading"));

    // The target closes while the client keeps sending: the connection still ends.
    let closer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closer_port = closer.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((s, _)) = closer.accept().await {
            drop(s);
        }
    });
    let t = tunnel::start(&session, rule(0, closer_port)).await.unwrap();
    let mut client = tokio::net::TcpStream::connect(("127.0.0.1", t.port)).await.unwrap();
    let pusher = tokio::spawn(async move {
        let chunk = vec![0u8; 1 << 16];
        while client.write_all(&chunk).await.is_ok() {}
    });
    let mut ended = false;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if t.stats.total.load(Relaxed) == 1 && t.stats.active.load(Relaxed) == 0 {
            ended = true;
            break;
        }
    }
    pusher.abort();
    assert!(ended, "connection still active");

    // stop() frees the port at once.
    let port = t.port;
    t.stop().await.unwrap();
    let again = tunnel::start(&session, rule(port, closer_port)).await.unwrap();
    assert_eq!(again.port, port);
}

// --- ACP agents outlive their connection (2026-12-13) ---

/// A stand-in ACP agent: answers `initialize`, `session/new` and `session/set_model`; a prompt `N`
/// sleeps N seconds, says "done N" and ends the turn; the prompt `ask` asks a permission and says
/// which option it got (the first answer; later ones are left unread, as agents do); the prompt
/// `exit` says goodbye on stderr and ends.
const FAKE_AGENT: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
sid, dirs = "s1", []
def update(u):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": sid, "update": u}})
def send(o):
    sys.stdout.write(json.dumps(o) + "\n"); sys.stdout.flush()
def say(text):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
def options(mode):
    return [{"id": "mode", "name": "Mode", "category": "mode", "type": "select", "currentValue": mode, "options": [{"value": "ask", "name": "Ask"}, {"value": "auto", "name": "Auto"}]}]
while True:
    line = sys.stdin.readline()
    if not line:
        break
    m = json.loads(line)
    mid, meth = m.get("id"), m.get("method")
    if meth == "initialize":
        send({"jsonrpc": "2.0", "id": mid, "result": {"protocolVersion": 1, "agentInfo": {"name": "fake", "version": "9.8.7"}, "agentCapabilities": {"loadSession": True, "promptCapabilities": {"image": True}, "sessionCapabilities": {"fork": {}, "title": {}, "delete": {}, "list": {}, "additionalDirectories": {}}}, "_meta": {"steering": {"supported": True}}}})
    elif meth == "session/new":
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": "s1", "configOptions": options("ask")}})
        send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1", "update": {"sessionUpdate": "available_commands_update", "availableCommands": [{"name": "compact", "description": "Compact"}]}}})
        dirs = m["params"].get("additionalDirectories", [])
    elif meth == "session/fork":
        sid = "s2"
        p = m["params"]
        kept = "%s up to %s in %s" % (p["sessionId"], p.get("cursorId"), ",".join(p.get("additionalDirectories", [])))
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessionId": sid}})
    elif meth == "session/load":
        update({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": kept}})
        update({"sessionUpdate": "cursor_update", "cursorId": "after:1", "capabilities": {"fork": {}}})
        send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": options("ask")}})
    elif meth in ("session/set_title", "session/delete", "_session/goal", "_session/async_task/stop"):
        with open(os.path.expanduser("~/calls"), "a") as f:
            f.write(json.dumps([meth, m["params"]], sort_keys=True) + "\n")
        if m["params"].get("title") == "bad":
            send({"jsonrpc": "2.0", "id": mid, "error": {"code": -1, "message": "no such session"}})
        else:
            send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif meth == "session/list":
        send({"jsonrpc": "2.0", "id": mid, "result": {"sessions": [{"sessionId": "old", "cwd": "/x", "title": "Old", "additionalDirectories": ["/y"]}]}})
    elif meth == "session/set_config_option":
        # As OpenCode: the change is only in the answer.
        send({"jsonrpc": "2.0", "id": mid, "result": {"configOptions": options(m["params"]["value"])}})
    elif meth == "_session/steering":
        send({"jsonrpc": "2.0", "id": mid, "result": {"outcome": "injected"}})
    elif meth == "session/set_model":
        send({"jsonrpc": "2.0", "id": mid, "result": {}})
    elif meth == "session/prompt":
        text = m["params"]["prompt"][0]["text"]
        if text == "exit":
            sys.stderr.write("fake agent: bye\n"); sys.stderr.flush(); sys.exit(1)
        if text == "ask":
            send({"jsonrpc": "2.0", "id": 900, "method": "session/request_permission", "params": {"sessionId": "s1", "toolCall": {"title": "rm"}, "options": [{"optionId": "yes", "name": "Yes", "kind": "allow_once"}, {"optionId": "no", "name": "No", "kind": "reject_once"}]}})
            while True:
                a = json.loads(sys.stdin.readline())
                if a.get("id") == 900 and "result" in a:
                    break
            say("got " + a["result"]["outcome"]["optionId"])
        elif text == "look":
            say("dirs %s, blocks %s" % (",".join(dirs), ",".join(b["type"] + ":" + b.get("mimeType", "") + ":" + str(len(b.get("data", ""))) for b in m["params"]["prompt"][1:])))
        elif text == "work":
            update({"sessionUpdate": "async_task_spawned", "asyncTaskId": "t1", "name": "sleep 300", "canStop": True})
            update({"sessionUpdate": "session_info_update", "_meta": {"jetbrains": {"air": {"version": 1, "goal": {"objective": "Ship", "status": "active"}}}}})
            say("working")
        else:
            time.sleep(float(text))
            say("done " + text)
        send({"jsonrpc": "2.0", "id": mid, "result": {"stopReason": "end_turn"}})
"#;

type Events = Arc<std::sync::Mutex<Vec<sb_core::acp::AcpEvent>>>;

fn recorder() -> (Events, Arc<dyn Fn(sb_core::acp::AcpEvent) + Send + Sync>) {
    let events: Events = Arc::default();
    let sink = events.clone();
    (events, Arc::new(move |e| sink.lock().unwrap().push(e)))
}

async fn wait_count(events: &Events, what: &str, n: usize, ok: impl Fn(&sb_core::acp::AcpEvent) -> bool) {
    for _ in 0..200 {
        if events.lock().unwrap().iter().filter(|e| ok(e)).count() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no {n} {what}: {:?}", events.lock().unwrap());
}

async fn wait_for(events: &Events, what: &str, ok: impl Fn(&sb_core::acp::AcpEvent) -> bool) {
    for _ in 0..200 {
        if events.lock().unwrap().iter().any(&ok) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no {what}: {:?}", events.lock().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn acp_agent_outlives_its_connection() {
    use sb_core::acp::{AcpEvent, AcpHandle, AcpOpen};
    use sb_core::tmux::AgentKind;
    if Command::new("python3").arg("-V").output().is_err() {
        eprintln!("python3 not found: test skipped");
        return;
    }
    let (auth, public) = client_key();
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("acp-home");
    let _ = fs::remove_dir_all(&home);
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("vibe-acp"), FAKE_AGENT).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(bin.join("vibe-acp"), fs::Permissions::from_mode(0o755)).unwrap();
    let Some(server) = start_sshd_with("acp", &public, &format!("SetEnv HOME={}\n", home.display())) else { return };
    let keeps = home.join(".cache/omnimea/acp");
    let kept = || fs::read_dir(&keeps).map_or(0, |d| d.count());

    // Over a connection that will be cut.
    let (proxy, cut) = cuttable_proxy(server.port).await;
    let mut via_proxy = server.target(vec![auth.clone()]);
    via_proxy.port = proxy;
    let known = KnownHost { host: format!("[127.0.0.1]:{proxy}"), ..server.known() };
    let first = ssh::connect(&[via_proxy], &[known], Policy::Strict).await.unwrap().session;
    let (events, on_event) = recorder();
    let acp = AcpHandle::start(&first, 1, AgentKind::Vibe, "~", &AcpOpen::default(), on_event.clone()).await.unwrap();
    assert_eq!(acp.session_id, "s1");
    assert_eq!(kept(), 1, "the agent's folder on the host");

    // A turn is under way when the network goes: the agent goes on.
    acp.send_prompt("2", &[], on_event.clone()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = cut.send(true);
    wait_for(&events, "detached", |e| matches!(e, AcpEvent::Detached { .. })).await;
    assert!(!events.lock().unwrap().iter().any(|e| matches!(e, AcpEvent::TurnDone { .. } | AcpEvent::Closed { .. })));
    tokio::time::sleep(Duration::from_secs(3)).await; // the turn ends meanwhile, nobody attached

    // A new connection: what the agent said meanwhile arrives, once, and the turn ends.
    let second =
        Arc::new(ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap().session);
    acp.reattach(second.clone()).await.unwrap();
    wait_for(&events, "turn end", |e| matches!(e, AcpEvent::TurnDone { .. })).await;
    let said = |t: &str| {
        events.lock().unwrap().iter().filter(|e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == t)).count()
    };
    assert_eq!(said("done 2"), 1);
    assert!(events.lock().unwrap().iter().any(|e| matches!(e, AcpEvent::Attached { .. })));

    // It works on over the new connection.
    acp.send_prompt("0", &[], on_event.clone()).await.unwrap();
    wait_for(&events, "second answer", |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0")).await;
    assert_eq!(said("done 2"), 1, "not replayed again");

    // Closing the chat ends the agent and its folder (no other device is joined to it).
    acp.leave(&second).await;
    acp.close();
    assert_eq!(kept(), 0);

    // An agent that ends by itself: the session is closed, with its last words.
    let (events, on_event) = recorder();
    let acp = AcpHandle::start(&second, 2, AgentKind::Vibe, "~", &AcpOpen::default(), on_event.clone()).await.unwrap();
    acp.send_prompt("exit", &[], on_event.clone()).await.unwrap();
    wait_for(&events, "closed", |e| matches!(e, AcpEvent::Closed { reason, .. } if reason.contains("fake agent: bye")))
        .await;
    // …and cannot be joined again.
    assert!(acp.reattach(second.clone()).await.is_err());
    acp.stop(&second).await;
    acp.close();
    assert_eq!(kept(), 0);
}

// --- A running ACP agent is joined from another device (2026-12-14), used from several at once
// (2026-12-16) ---

/// Against the agents installed on this computer, signed in as they are (it spends a little of their
/// limits): `LIVE_AGENTS=claude=haiku,codex=gpt-6-luna cargo test live_agents -- --ignored`.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn live_agents_copy_rename_and_delete() {
    use sb_core::acp::{self, AcpEvent, AcpHandle, AcpImage, AcpOpen};
    use sb_core::tmux::AgentKind;
    let (auth, public) = client_key();
    let Some(server) = start_sshd("live", &public) else { return };
    let host = ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap().session;
    let dir = std::env::temp_dir().join("omnimea-live");
    fs::create_dir_all(dir.join("more")).unwrap();
    let (cwd, more) = (dir.display().to_string(), dir.join("more").display().to_string());
    // A red square.
    let red = "iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAAAS0lEQVR42u3PQQkAAAgAsetfWiP4FgYrsKZeS0BAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEDgsqnc8OJg6Ln3AAAAAElFTkSuQmCC";
    let text = |events: &Events| {
        let e = events.lock().unwrap();
        e.iter()
            .filter_map(|e| if let AcpEvent::MessageChunk { text, .. } = e { Some(text.as_str()) } else { None })
            .collect::<String>()
    };
    for spec in std::env::var("LIVE_AGENTS").unwrap_or_default().split(',').filter(|s| !s.is_empty()) {
        let (name, model) = spec.split_once('=').unwrap_or((spec, ""));
        let agent: AgentKind = serde_json::from_value(serde_json::json!(name)).unwrap();
        let (events, cb) = recorder();
        // OpenCode works in one folder only.
        let dirs = if name == "opencode" { vec![] } else { vec![more.clone()] };
        let open = AcpOpen { dirs, ..Default::default() };
        let started = std::time::Instant::now();
        let a = AcpHandle::start(&host, 1, agent, &cwd, &open, cb.clone()).await.unwrap();
        println!("{name}: started in {:?}, {:?}", started.elapsed(), a.features);
        if !model.is_empty() {
            a.set_model(model).await.unwrap();
        }
        let image = AcpImage { mime: "image/png".into(), data: red.into() };
        let turns = |n| {
            let events = events.clone();
            async move {
                wait_count(&events, "turns", n, |e| matches!(e, AcpEvent::TurnDone { .. } | AcpEvent::Error { .. }))
                    .await
            }
        };
        a.send_prompt("What colour is this picture? One word.", &[image], cb.clone()).await.unwrap();
        turns(1).await;
        a.send_prompt("Now say MANGO.", &[], cb.clone()).await.unwrap();
        turns(2).await;
        println!("{name}: {}", text(&events));
        let cursor = events.lock().unwrap().iter().find_map(|e| match e {
            AcpEvent::Cursor { cursor, .. } if cursor.starts_with("before:") => Some(cursor.clone()),
            _ => None,
        });
        println!("{name}: cut at {cursor:?}");
        let (copied, copied_cb) = recorder();
        let open = AcpOpen { fork: Some(a.session_id.clone()), cursor, dirs: open.dirs, ..Default::default() };
        let c = AcpHandle::start(&host, 2, agent, &cwd, &open, copied_cb).await.unwrap();
        let said = text(&copied);
        println!("{name}: the copy says: {said}");
        assert!(!said.is_empty() && said.matches("MANGO").count() <= 1, "the conversation comes once");
        if a.features.title {
            c.set_title("Live copy").await.unwrap();
        }
        let ids = [a.session_id.clone(), c.session_id.clone()];
        for h in [c, a] {
            h.leave(&host).await;
            h.close();
        }
        let list = acp::list_acp_sessions(&host, agent, &cwd).await.unwrap();
        for s in list.iter().filter(|s| ids.contains(&s.session_id)) {
            println!("{name}: kept: {s:?}");
            if s.can_rename {
                acp::change_acp_session(&host, agent, &s.session_id, Some("Live renamed")).await.unwrap();
            }
            if s.can_delete {
                acp::change_acp_session(&host, agent, &s.session_id, None).await.unwrap();
            }
        }
        let left = acp::list_acp_sessions(&host, agent, &cwd).await.unwrap();
        println!("{name}: left {}", left.iter().filter(|s| ids.contains(&s.session_id)).count());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn acp_session_is_copied_renamed_and_deleted() {
    use sb_core::acp::{self, AcpEvent, AcpGoal, AcpHandle, AcpImage, AcpOpen};
    use sb_core::tmux::AgentKind;
    if Command::new("python3").arg("-V").output().is_err() {
        eprintln!("python3 not found: test skipped");
        return;
    }
    let (auth, public) = client_key();
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("acp-fork-home");
    let _ = fs::remove_dir_all(&home);
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(home.join("more")).unwrap();
    fs::write(bin.join("vibe-acp"), FAKE_AGENT).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(bin.join("vibe-acp"), fs::Permissions::from_mode(0o755)).unwrap();
    let Some(server) = start_sshd_with("acp-fork", &public, &format!("SetEnv HOME={}\n", home.display())) else {
        return;
    };
    let host = ssh::connect(&[server.target(vec![auth])], &[server.known()], Policy::Strict).await.unwrap().session;
    let more = home.join("more").canonicalize().unwrap().display().to_string();

    // Another folder and a picture (a large one) reach the agent; one of an unknown kind does not.
    let (events, cb) = recorder();
    let open = AcpOpen { dirs: vec!["~/more".into(), "~".into()], ..Default::default() };
    let a = AcpHandle::start(&host, 1, AgentKind::Vibe, "~", &open, cb.clone()).await.unwrap();
    assert_eq!((a.features.version.as_str(), a.features.dirs.as_slice()), ("9.8.7", &[more.clone()][..]));
    assert!(a.features.fork && a.features.image && a.features.title);
    let image = |mime: &str| AcpImage { mime: mime.into(), data: "QUJD".repeat(300_000) };
    a.send_prompt("look", &[image("image/png"), image("text/html")], cb.clone()).await.unwrap();
    let want = format!("dirs {more}, blocks image:image/png:1200000");
    wait_for(&events, "the picture", |e| matches!(e, AcpEvent::MessageChunk { text, .. } if *text == want)).await;

    // The goal and the background task are told, to a device that reads on from its end as well.
    a.send_prompt("work", &[], cb.clone()).await.unwrap();
    wait_for(&events, "work", |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "working")).await;
    wait_count(&events, "checkpoints", 2, |e| matches!(e, AcpEvent::Checkpoint { .. })).await;
    let end = events.lock().unwrap().iter().rev().find_map(|e| match e {
        AcpEvent::Checkpoint { offset, .. } => Some(*offset),
        _ => None,
    });
    let (joined, joined_cb) = recorder();
    let b = AcpHandle::join(&host, 2, a.keep(), end.unwrap(), joined_cb).await.unwrap();
    wait_for(&joined, "ready", |e| matches!(e, AcpEvent::Ready { .. })).await;
    let goal = Some(AcpGoal { objective: "Ship".into(), status: "active".into() });
    for ev in [
        AcpEvent::Goal { acp_id: 2, goal },
        AcpEvent::Task { acp_id: 2, id: "t1".into(), name: "sleep 300".into(), state: "running".into() },
        AcpEvent::Features { acp_id: 2, features: a.features.clone() },
    ] {
        assert!(joined.lock().unwrap().contains(&ev), "{ev:?} in {:?}", joined.lock().unwrap());
    }
    b.stop_task("t1").await.unwrap();
    b.goal("pause").await.unwrap();
    assert!(b.goal("set").await.is_err(), "that is a turn of its own");
    b.set_title("New name").await.unwrap();

    // A copy up to a place: an agent of its own, its conversation read before it is ready.
    let (copied, copied_cb) = recorder();
    let open =
        AcpOpen { fork: Some("s1".into()), cursor: Some("before:2".into()), dirs: open.dirs, ..Default::default() };
    let c = AcpHandle::start(&host, 3, AgentKind::Vibe, "~", &open, copied_cb).await.unwrap();
    assert_eq!(c.session_id, "s2");
    assert_ne!(c.keep(), a.keep());
    let told = copied.lock().unwrap().clone();
    let at = |ok: &dyn Fn(&AcpEvent) -> bool| told.iter().position(ok).unwrap_or_else(|| panic!("{told:?}"));
    let past = format!("s1 up to before:2 in {more}");
    let past = at(&|e| matches!(e, AcpEvent::UserMessageChunk { text, .. } if *text == past));
    let cursor = at(&|e| matches!(e, AcpEvent::Cursor { cursor, .. } if cursor == "after:1"));
    assert!(past < cursor && cursor < at(&|e| matches!(e, AcpEvent::Ready { .. })));

    // Kept sessions: what can be done with them, a new name, an error in the agent's words, away.
    let list = acp::list_acp_sessions(&host, AgentKind::Vibe, "~").await.unwrap();
    assert!(list.len() == 1 && list[0].can_rename && list[0].can_delete && list[0].dirs == ["/y"], "{list:?}");
    acp::change_acp_session(&host, AgentKind::Vibe, "old", Some(" Newer ")).await.unwrap();
    let e = acp::change_acp_session(&host, AgentKind::Vibe, "old", Some("bad")).await.unwrap_err();
    assert!(e.to_string().contains("no such session"), "{e}");
    acp::change_acp_session(&host, AgentKind::Vibe, "old", None).await.unwrap();
    let calls = fs::read_to_string(home.join("calls")).unwrap();
    let calls: Vec<&str> = calls.lines().collect();
    assert_eq!(
        calls,
        [
            r#"["_session/async_task/stop", {"asyncTaskId": "t1", "sessionId": "s1"}]"#,
            r#"["_session/goal", {"action": "pause", "sessionId": "s1"}]"#,
            r#"["session/set_title", {"sessionId": "s1", "title": "New name"}]"#,
            r#"["session/set_title", {"sessionId": "old", "title": "Newer"}]"#,
            r#"["session/set_title", {"sessionId": "old", "title": "bad"}]"#,
            r#"["session/delete", {"sessionId": "old"}]"#,
        ]
    );
    for h in [b, a, c] {
        h.leave(&host).await;
        h.close();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn acp_agent_is_used_from_several_devices_at_once() {
    use sb_core::acp::{self, AcpEvent, AcpHandle, AcpOpen};
    use sb_core::tmux::AgentKind;
    if Command::new("python3").arg("-V").output().is_err() {
        eprintln!("python3 not found: test skipped");
        return;
    }
    let (auth, public) = client_key();
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("acp-join-home");
    let _ = fs::remove_dir_all(&home);
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("vibe-acp"), FAKE_AGENT).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(bin.join("vibe-acp"), fs::Permissions::from_mode(0o755)).unwrap();
    let Some(server) = start_sshd_with("acp-join", &public, &format!("SetEnv HOME={}\n", home.display())) else {
        return;
    };
    let connect = || async {
        Arc::new(
            ssh::connect(&[server.target(vec![auth.clone()])], &[server.known()], Policy::Strict)
                .await
                .unwrap()
                .session,
        )
    };
    let said = |events: &Events, user: bool, t: &str| {
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| match e {
                AcpEvent::UserMessageChunk { text, .. } => user && text == t,
                AcpEvent::MessageChunk { text, .. } => !user && text == t,
                _ => false,
            })
            .count()
    };
    let count =
        |events: &Events, ok: &dyn Fn(&AcpEvent) -> bool| events.lock().unwrap().iter().filter(|e| ok(e)).count();
    let turn_ends = |e: &AcpEvent| matches!(e, AcpEvent::TurnDone { .. } | AcpEvent::OtherTurnDone { .. });

    // The PC starts an agent over a connection that will be cut, and talks to it.
    let (proxy, cut) = cuttable_proxy(server.port).await;
    let mut via_proxy = server.target(vec![auth.clone()]);
    via_proxy.port = proxy;
    let known = KnownHost { host: format!("[127.0.0.1]:{proxy}"), ..server.known() };
    let pc = ssh::connect(&[via_proxy], &[known], Policy::Strict).await.unwrap().session;
    let (pc_events, pc_cb) = recorder();
    let a = AcpHandle::start(&pc, 1, AgentKind::Vibe, "~", &AcpOpen::default(), pc_cb.clone()).await.unwrap();
    a.send_prompt("0", &[], pc_cb.clone()).await.unwrap();
    wait_for(&pc_events, "pc answer", |e| matches!(e, AcpEvent::TurnDone { .. })).await;
    assert_eq!(said(&pc_events, true, "0"), 0, "own prompts are not echoed");
    a.set_model("big").await.unwrap();

    // The phone sees the agent running and joins it: the whole conversation first, then Ready
    // (with the model chosen since it started).
    let phone = connect().await;
    let running = acp::list_running(&phone).await.unwrap();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].keep, a.keep());
    assert_eq!(running[0].meta.session_id, "s1");
    let (ph_events, ph_cb) = recorder();
    let b = AcpHandle::join(&phone, 7, a.keep(), 0, ph_cb.clone()).await.unwrap();
    assert_eq!(b.session_id, "s1");
    wait_for(&ph_events, "ready", |e| matches!(e, AcpEvent::Ready { .. })).await;
    {
        let ev = ph_events.lock().unwrap();
        let at = |ok: &dyn Fn(&AcpEvent) -> bool| ev.iter().position(ok).unwrap();
        let asked = at(&|e| matches!(e, AcpEvent::UserMessageChunk { text, .. } if text == "0"));
        let answered = at(&|e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0"));
        let ready = at(&|e| matches!(e, AcpEvent::Ready { .. }));
        assert!(asked < answered && answered < ready, "{ev:?}");
        assert!(matches!(&ev[ready], AcpEvent::Ready { current_model: Some(m), .. } if m == "big"), "{ev:?}");
        assert!(!ev.iter().any(|e| matches!(e, AcpEvent::TurnStarted { .. })), "that turn is over: {ev:?}");
    }

    // Both devices go on at once: each sees the other's prompt, the work on it and its end.
    b.send_prompt("0.5", &[], ph_cb.clone()).await.unwrap();
    wait_count(&pc_events, "phone's turn", 1, |e| matches!(e, AcpEvent::TurnStarted { .. })).await;
    assert_eq!(said(&pc_events, true, "0.5"), 1);
    wait_count(&pc_events, "phone's turn end", 1, |e| matches!(e, AcpEvent::OtherTurnDone { .. })).await;
    assert_eq!(said(&pc_events, false, "done 0.5"), 1);
    wait_for(&ph_events, "phone's own turn end", |e| matches!(e, AcpEvent::TurnDone { .. })).await;
    assert_eq!(said(&ph_events, true, "0.5"), 0, "own prompts are not echoed");
    a.set_model("small").await.unwrap();
    wait_for(&ph_events, "model", |e| matches!(e, AcpEvent::ModelChanged { model, .. } if model == "small")).await;

    // The permission mode chosen on one device shows on the other, and on one that joins from a
    // checkpoint past all of it; so do the agent's commands.
    let set = b.set_option("mode", "auto").await.unwrap().unwrap();
    assert_eq!(set[0].current.as_deref(), Some("auto"));
    let auto = |e: &AcpEvent| matches!(e, AcpEvent::OptionChanged { id, value, .. } if id == "mode" && value == "auto");
    wait_for(&pc_events, "mode", auto).await;
    let (late_events, late_cb) = recorder();
    let late = AcpHandle::join(&phone, 8, a.keep(), 0, late_cb.clone()).await.unwrap();
    wait_for(&late_events, "ready", |e| matches!(e, AcpEvent::Ready { .. })).await;
    {
        let ev = late_events.lock().unwrap();
        let opts = ev.iter().position(|e| matches!(e, AcpEvent::Options { .. })).unwrap();
        assert!(opts < ev.iter().position(auto).unwrap(), "{ev:?}");
        assert!(ev.iter().any(|e| matches!(e, AcpEvent::Commands { commands, .. } if commands[0].name == "compact")));
        assert!(ev.iter().any(|e| matches!(e, AcpEvent::CanSteer { .. })));
    }
    late.leave(&phone).await;
    late.close();
    // A message into the turn under way: the other device sees it, no turn of its own.
    let turns = count(&pc_events, &|e| matches!(e, AcpEvent::TurnStarted { .. }));
    assert!(b.steer("and this", &[]).await.unwrap());
    wait_for(&pc_events, "steered", |e| matches!(e, AcpEvent::UserMessageChunk { text, .. } if text == "and this"))
        .await;
    assert_eq!(count(&pc_events, &|e| matches!(e, AcpEvent::TurnStarted { .. })), turns);

    // A permission is asked on both; the first answer counts, the other device is told it is answered.
    a.send_prompt("ask", &[], pc_cb.clone()).await.unwrap();
    let asked = |e: &AcpEvent| matches!(e, AcpEvent::PermissionRequest { request_id, .. } if request_id == "900");
    wait_count(&pc_events, "pc permission", 1, asked).await;
    wait_count(&ph_events, "phone permission", 1, asked).await;
    b.respond_permission("900", Some("no")).unwrap();
    wait_for(&pc_events, "answered", |e| matches!(e, AcpEvent::Answered { request_id, .. } if request_id == "900"))
        .await;
    a.respond_permission("900", Some("yes")).unwrap();
    wait_for(
        &pc_events,
        "the agent's answer",
        |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "got no"),
    )
    .await;
    wait_count(&pc_events, "pc turn end", 2, |e| matches!(e, AcpEvent::TurnDone { .. })).await;
    assert_eq!(count(&pc_events, &|e| matches!(e, AcpEvent::Answered { .. })), 1, "its own answer is no news");

    // The PC's network goes while the phone talks on; back on a new connection it catches up,
    // and the phone kept going all along.
    let _ = cut.send(true);
    wait_for(&pc_events, "detached", |e| matches!(e, AcpEvent::Detached { .. })).await;
    b.send_prompt("0.2", &[], ph_cb.clone()).await.unwrap();
    wait_for(&ph_events, "phone answer", |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0.2"))
        .await;
    let pc2 = connect().await;
    a.reattach(pc2.clone()).await.unwrap();
    wait_for(&pc_events, "catch-up", |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0.2")).await;
    assert_eq!(said(&pc_events, true, "0.2"), 1);

    // A joining device sees a turn still at work as such.
    b.send_prompt("1.5", &[], ph_cb.clone()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (tab_events, tab_cb) = recorder();
    let c = AcpHandle::join(&pc2, 9, a.keep(), 0, tab_cb.clone()).await.unwrap();
    wait_for(&tab_events, "ready", |e| matches!(e, AcpEvent::Ready { .. })).await;
    wait_count(&tab_events, "turn at work", 1, |e| matches!(e, AcpEvent::TurnStarted { .. })).await;
    let ends = count(&tab_events, &|e| matches!(e, AcpEvent::OtherTurnDone { .. }));
    wait_count(&tab_events, "its end", ends + 1, |e| matches!(e, AcpEvent::OtherTurnDone { .. })).await;
    assert_eq!(said(&tab_events, false, "done 1.5"), 1);
    c.leave(&pc2).await;
    c.close();

    // Long prompts of two devices at once reach the agent whole (it would fail to read a mix).
    // (The lock itself: acp::tests::two_relays_write_whole_lines.)
    let long = format!("0{}", "0".repeat(200_000));
    let before = count(&pc_events, &turn_ends);
    let (r1, r2) = tokio::join!(a.send_prompt(&long, &[], pc_cb.clone()), b.send_prompt(&long, &[], ph_cb.clone()));
    r1.unwrap();
    r2.unwrap();
    wait_count(&pc_events, "both long turns", before + 2, turn_ends).await;
    assert!(!pc_events.lock().unwrap().iter().any(|e| matches!(e, AcpEvent::Closed { .. })));

    // Closing the chat on the phone leaves the agent to the PC; closing it there too ends it.
    b.leave(&phone).await;
    b.close();
    assert_eq!(acp::list_running(&pc2).await.unwrap().len(), 1);
    a.send_prompt("0", &[], pc_cb.clone()).await.unwrap();
    wait_count(
        &pc_events,
        "the PC talks on",
        2,
        |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0"),
    )
    .await;
    let keep = a.keep().to_string();
    a.leave(&pc2).await;
    a.close();
    assert!(acp::list_running(&pc2).await.unwrap().is_empty());
    assert!(AcpHandle::join(&phone, 8, &keep, 0, ph_cb).await.is_err());
}

// --- A device joins again from its checkpoint; a wake-up and another agent's message reach the
// agent from the host, with no device in between (2026-12-17) ---

#[tokio::test(flavor = "multi_thread")]
async fn acp_checkpoint_wake_and_cli() {
    use sb_core::acp::{self, AcpEvent, AcpHandle, AcpOpen};
    use sb_core::tmux::AgentKind;
    use sb_core::wake::{self, WakeTarget};
    if Command::new("python3").arg("-V").output().is_err() {
        eprintln!("python3 not found: test skipped");
        return;
    }
    let (auth, public) = client_key();
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("acp-wake-home");
    let _ = fs::remove_dir_all(&home);
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("vibe-acp"), FAKE_AGENT).unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(bin.join("vibe-acp"), fs::Permissions::from_mode(0o755)).unwrap();
    let Some(server) = start_sshd_with("acp-wake", &public, &format!("SetEnv HOME={}\n", home.display())) else {
        return;
    };
    let connect = || async {
        Arc::new(
            ssh::connect(&[server.target(vec![auth.clone()])], &[server.known()], Policy::Strict)
                .await
                .unwrap()
                .session,
        )
    };
    let answers = |events: &Events, t: &str| {
        events.lock().unwrap().iter().filter(|e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == t)).count()
    };
    let checkpoint = |events: &Events| {
        events.lock().unwrap().iter().rev().find_map(|e| match e {
            AcpEvent::Checkpoint { offset, .. } => Some(*offset),
            _ => None,
        })
    };

    let pc = connect().await;
    let (pc_events, pc_cb) = recorder();
    let a = AcpHandle::start(&pc, 1, AgentKind::Vibe, "~", &AcpOpen::default(), pc_cb.clone()).await.unwrap();
    a.send_prompt("0", &[], pc_cb.clone()).await.unwrap();
    wait_for(&pc_events, "first answer", |e| matches!(e, AcpEvent::TurnDone { .. })).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let at = checkpoint(&pc_events).expect("a checkpoint once the turn is over");
    assert!(at > 0);
    a.send_prompt("0.1", &[], pc_cb.clone()).await.unwrap();
    wait_count(&pc_events, "second answer", 2, |e| matches!(e, AcpEvent::TurnDone { .. })).await;

    // Joined from the checkpoint: only what came after it, then Ready.
    let phone = connect().await;
    let (ph_events, ph_cb) = recorder();
    let b = AcpHandle::join(&phone, 7, a.keep(), at, ph_cb.clone()).await.unwrap();
    wait_for(&ph_events, "ready", |e| matches!(e, AcpEvent::Ready { .. })).await;
    assert_eq!(answers(&ph_events, "done 0"), 0, "before the checkpoint: not read again");
    assert_eq!(answers(&ph_events, "done 0.1"), 1, "after it: read");

    // A wake-up set on the host: the prompt goes in with no device sending it; both devices see it.
    let when = wake::set(&pc, &WakeTarget::Acp(a.keep()), &a.session_id, 1, "0.2").await.unwrap();
    assert!(when > 0);
    assert!(wake::left(&pc, &WakeTarget::Acp(a.keep())).await.unwrap().is_some());
    wait_for(&ph_events, "woken", |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0.2")).await;
    wait_for(&pc_events, "woken (pc)", |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0.2"))
        .await;
    wait_for(&pc_events, "its turn ends", |e| matches!(e, AcpEvent::OtherTurnDone { .. })).await;
    assert_eq!(wake::left(&pc, &WakeTarget::Acp(a.keep())).await.unwrap(), None);
    // A cancelled one does not come.
    wake::set(&pc, &WakeTarget::Acp(a.keep()), &a.session_id, 2, "0.3").await.unwrap();
    wake::cancel(&pc, &WakeTarget::Acp(a.keep())).await.unwrap();

    // Another agent on the host: lists the agent, sends it a message and reads the answer.
    let run = |cmd: String| {
        let pc = pc.clone();
        async move {
            let mut out = Vec::new();
            let status = pc.exec(&cmd, |_, d| out.extend_from_slice(d)).await.unwrap();
            (status, String::from_utf8_lossy(&out).to_string())
        }
    };
    let tool = "\"$HOME/.cache/omnimea/bin/omnimea-acp\"";
    let (st, list) = run(format!("{tool} list --json")).await;
    assert_eq!(st, Some(0), "{list}");
    assert!(list.contains(&a.keep()[..8]), "{list}");
    let id = &a.keep()[..8];
    let (st, said) = run(format!("{tool} send {id} 0.1 --wait --from tester --timeout 20")).await;
    assert_eq!(st, Some(0), "{said}");
    assert!(said.contains("done 0.1"), "{said}");
    wait_count(
        &ph_events,
        "the cli's prompt seen",
        2,
        |e| matches!(e, AcpEvent::MessageChunk { text, .. } if text == "done 0.1"),
    )
    .await;
    let (st, read) = run(format!("{tool} read {id} --last 3")).await;
    assert_eq!(st, Some(0), "{read}");
    assert!(read.contains("0.2") && read.contains("done 0.1"), "{read}");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(answers(&pc_events, "done 0.3"), 0, "the cancelled wake-up did not come");
    // Still one agent: nothing started a second one.
    assert_eq!(acp::list_running(&pc).await.unwrap().len(), 1);
    // An agent an older Omnimea ran straight on its connection is found by its conversation.
    assert!(acp::direct_agents(&pc, "sess-1").await.unwrap().is_empty());
    pc.exec("nohup python3 -c 'import time; time.sleep(30)' --resume=sess-1 </dev/null >/dev/null 2>&1 &", |_, _| {})
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let direct = acp::direct_agents(&pc, "sess-1").await.unwrap();
    assert_eq!(direct.len(), 1, "{direct:?}");
    assert!(acp::direct_agents(&pc, "sess-2").await.unwrap().is_empty());
    assert!(acp::direct_agents(&pc, "x;rm -rf ~").await.unwrap().is_empty(), "no shell in the id");
    pc.exec(&format!("kill {}", direct[0].0), |_, _| {}).await.unwrap();

    b.leave(&phone).await;
    b.close();
    a.stop(&pc).await;
    a.close();
}

/// A server that goes silent is noticed and the connection ended; one that answers stays.
#[tokio::test]
async fn a_silent_server_is_noticed() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let (auth, public) = client_key();
    let Some(sshd) = start_sshd("silent", &public) else { return };
    let mut target = sshd.target(vec![auth]);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (real, port) = (sshd.port, listener.local_addr().unwrap().port());
    let mute = std::sync::Arc::new(AtomicBool::new(false));
    let m = mute.clone();
    tokio::spawn(async move {
        let (a, _) = listener.accept().await.unwrap();
        let b = tokio::net::TcpStream::connect(("127.0.0.1", real)).await.unwrap();
        let ((mut ar, mut aw), (mut br, mut bw)) = (a.into_split(), b.into_split());
        tokio::spawn(async move { tokio::io::copy(&mut ar, &mut bw).await });
        let mut buf = vec![0; 4096];
        loop {
            let n = tokio::io::AsyncReadExt::read(&mut br, &mut buf).await.unwrap_or(0);
            if m.load(SeqCst) {
                std::future::pending::<()>().await;
            }
            if n == 0 || tokio::io::AsyncWriteExt::write_all(&mut aw, &buf[..n]).await.is_err() {
                return;
            }
        }
    });
    target.port = port;
    target.keepalive = Some(Duration::from_secs(1));
    let c = ssh::connect(&[target], &[], Policy::AcceptNew).await.unwrap();
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert!(!c.session.is_closed(), "answered pings keep it");
    mute.store(true, SeqCst);
    let (mut rd, _wr) = match tokio::time::timeout(Duration::from_millis(300), c.session.shell("xterm", 80, 24)).await {
        Ok(Ok(ch)) => ch.split(),
        _ => {
            for _ in 0..100 {
                if c.session.is_closed() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            panic!("a dead connection is ended");
        }
    };
    tokio::time::timeout(Duration::from_secs(10), async { while rd.wait().await.is_some() {} })
        .await
        .expect("its reader ends");
}
