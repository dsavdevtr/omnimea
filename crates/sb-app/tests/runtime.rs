//! Terminals and tunnels through the app layer, against an OpenSSH server on localhost run as
//! the current user (skipped when /usr/sbin/sshd is missing).

use sb_app::{App, HostInput, Runtime, TermEvent, TunnelInput};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Sshd(Child);
impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sshd(dir: &Path, authorized: &str) -> Option<(Sshd, u16)> {
    if !Path::new("/usr/sbin/sshd").exists() {
        return None;
    }
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(dir.join("hk"))
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(dir.join("ak"), authorized).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let d = dir.display();
    std::fs::write(
        dir.join("cfg"),
        format!("Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/hk\nPidFile {d}/pid\nAuthorizedKeysFile {d}/ak\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nStrictModes no\nSubsystem sftp internal-sftp\n"),
    )
    .unwrap();
    let s = Sshd(Command::new("/usr/sbin/sshd").args(["-D", "-f"]).arg(dir.join("cfg")).spawn().unwrap());
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some((s, port));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("sshd did not start");
}

fn user() -> String {
    String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap().trim().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn terminal_host_keys_and_tunnel() {
    let dir = tmp("app-runtime");
    let mut app = App::new(&dir.join("device"), "laptop").unwrap();
    app.create(&dir.join("v.sbvault"), "long enough password", None).unwrap();
    let key = app.generate_key("k", "ed25519", None, true).unwrap();
    let Some((_sshd, port)) = sshd(&dir, &key.public) else { return };
    let host = app
        .save_host(HostInput {
            name: "local".into(),
            address: "127.0.0.1".into(),
            port: Some(port),
            user: Some(user()),
            key: Some(key.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let app = Mutex::new(app);
    let rt = Runtime::default();
    // The counts the phone's background service follows, after every change.
    let seen: Arc<Mutex<Vec<sb_app::Counts>>> = Arc::default();
    let sink = seen.clone();
    rt.on_change(move |c| sink.lock().unwrap().push(c));
    let last = || *seen.lock().unwrap().last().unwrap();
    let counts = |sessions, tunnels| sb_app::Counts { sessions, tunnels };

    // Unknown host: an error with the fingerprint, until the user accepts it.
    let events: Arc<Mutex<Vec<TermEvent>>> = Arc::default();
    let sink = events.clone();
    let first = rt.open_terminal(&app, &host, &[], (80, 24), move |e| sink.lock().unwrap().push(e)).await;
    let fp = match first {
        Err(e @ sb_app::Error::Ssh(sb_core::ssh::Error::HostKeyUnknown { .. })) => {
            // The interface asks the user with this fingerprint.
            let v = serde_json::to_value(&e).unwrap();
            assert_eq!(v["code"], "host_key_unknown");
            assert!(v["message"].is_string());
            (v["host"].as_str().unwrap().to_string(), v["fingerprint"].as_str().unwrap().to_string())
        }
        other => panic!("expected an unknown host, got {:?}", other.map(|_| ())),
    };
    assert!(fp.1.starts_with("SHA256:"));
    // Confirming some other fingerprint, or this one for another host, does not let this host in.
    for bad in [(fp.0.clone(), "SHA256:not-this-one".into()), ("other".into(), fp.1.clone())] {
        let wrong = rt.open_terminal(&app, &host, &[bad], (80, 24), |_| {}).await;
        assert!(matches!(wrong, Err(sb_app::Error::Ssh(sb_core::ssh::Error::HostKeyUnknown { .. }))));
    }
    let sink = events.clone();
    let term = rt.open_terminal(&app, &host, &[fp], (80, 24), move |e| sink.lock().unwrap().push(e)).await.unwrap();
    assert_eq!(last(), counts(1, 0));
    rt.resize(term, 100, 30).await.unwrap();
    rt.write(term, b"echo $((40+2)); exit\n").await.unwrap();
    for _ in 0..100 {
        if events.lock().unwrap().iter().any(|e| matches!(e, TermEvent::Closed { .. })) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let out: Vec<u8> = events
        .lock()
        .unwrap()
        .iter()
        .flat_map(|e| if let TermEvent::Data { bytes } = e { bytes.clone() } else { vec![] })
        .collect();
    assert!(String::from_utf8_lossy(&out).contains("42"));
    assert!(events.lock().unwrap().contains(&TermEvent::Closed { exit: Some(0) }));
    rt.close_terminal(term).await.unwrap();
    assert_eq!(last(), counts(0, 0));

    // The accepted key was saved: now the strict policy connects.
    let again = rt.open_terminal(&app, &host, &[], (80, 24), |_| {}).await.unwrap();
    rt.close_terminal(again).await.unwrap();
    // A new page of the window: what the old one had open is nobody's.
    let _ = rt.open_terminal(&app, &host, &[], (80, 24), |_| {}).await.unwrap();
    assert_eq!(last(), counts(1, 0));
    rt.drop_page().await;
    assert_eq!(last(), counts(0, 0));
    let known = app.lock().unwrap().known_hosts().unwrap();
    assert_eq!((known.len(), known[0].host.as_str()), (1, format!("[127.0.0.1]:{port}").as_str()));
    let fp = known[0].fingerprint.clone().expect("a readable key");
    // Deleting it (a reinstalled server) makes the next connection ask again.
    app.lock().unwrap().delete(&known[0].id).unwrap();
    let name = match rt.open_terminal(&app, &host, &[], (80, 24), |_| {}).await {
        Err(sb_app::Error::Ssh(sb_core::ssh::Error::HostKeyUnknown { host, .. })) => host,
        other => panic!("expected an unknown host, got {:?}", other.map(|_| ())),
    };
    let back = rt.open_terminal(&app, &host, &[(name, fp)], (80, 24), |_| {}).await.unwrap();
    rt.close_terminal(back).await.unwrap();

    // Send another vault key to the host (into a file of this test, never the real ~/.ssh), then
    // log in with it.
    let second = app.lock().unwrap().generate_key("second", "ed25519", None, false).unwrap();
    let ak2 = dir.join("ak2").display().to_string();
    assert!(rt.copy_id(&app, &host, &second.id, &[], &ak2, false).await.unwrap(), "added");
    assert!(!rt.copy_id(&app, &host, &second.id, &[], &ak2, true).await.unwrap(), "already there");
    let line = std::fs::read_to_string(&ak2).unwrap();
    assert_eq!(line.lines().count(), 1);
    assert!(second.public.starts_with(line.split_whitespace().take(2).collect::<Vec<_>>().join(" ").as_str()));
    assert_eq!(app.lock().unwrap().hosts().unwrap()[0].key.as_deref(), Some(second.id.as_str()));
    // This test's server only knows the first key (its own file): back to it for what follows.
    app.lock().unwrap().set_host_key(&host, &key.id).unwrap();

    // A tunnel record runs and reports its traffic.
    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_port = echo.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = echo.accept().await {
            tokio::spawn(async move {
                let mut b = [0u8; 64];
                while let Ok(n @ 1..) = s.read(&mut b).await {
                    let _ = s.write_all(&b[..n]).await;
                }
            });
        }
    });
    let tid = app
        .lock()
        .unwrap()
        .save_tunnel(TunnelInput {
            name: "echo".into(),
            host: host.clone(),
            kind: "local".into(),
            bind_port: 0,
            target_host: Some("127.0.0.1".into()),
            target_port: Some(echo_port),
            ..Default::default()
        })
        .unwrap();
    let st = rt.start_tunnel(&app, &tid, &[]).await.unwrap();
    assert_eq!(last(), counts(0, 1));
    assert!(rt.start_tunnel(&app, &tid, &[]).await.is_err(), "already running");
    let mut c = tokio::net::TcpStream::connect(("127.0.0.1", st.port)).await.unwrap();
    c.write_all(b"ping").await.unwrap();
    let mut back = [0u8; 4];
    c.read_exact(&mut back).await.unwrap();
    assert_eq!(&back, b"ping");
    let now = rt.tunnel_status().await;
    assert_eq!((now.len(), now[0].sent, now[0].received), (1, 4, 4));
    rt.stop_tunnel(&tid).await.unwrap();
    assert!(rt.tunnel_status().await.is_empty());
    assert_eq!(last(), counts(0, 0));

    // A server that stops reading input holds up only its own terminal: the others still take
    // input, and the stuck one can still be closed.
    let stuck = rt.open_terminal(&app, &host, &[], (80, 24), |_| {}).await.unwrap();
    let other = rt.open_terminal(&app, &host, &[], (80, 24), |_| {}).await.unwrap();
    rt.write(stuck, b"stty -icanon -echo; sleep 60\n").await.unwrap();
    let flood = vec![b'x'; 32 << 20];
    let blocked = rt.write(stuck, &flood);
    tokio::pin!(blocked);
    let waited = tokio::time::timeout(Duration::from_secs(2), &mut blocked).await;
    assert!(waited.is_err(), "the server stopped reading, so the write waits");
    tokio::time::timeout(Duration::from_secs(5), rt.write(other, b"exit\n")).await.expect("not held up").unwrap();
    tokio::time::timeout(Duration::from_secs(5), rt.close_terminal(stuck)).await.expect("close not held up").unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(5), blocked).await.expect("closing ends the waiting write");
    assert!(ended.is_err(), "the write did not go through");
    assert_eq!(last(), counts(1, 0), "the other terminal is still open");
    rt.close_all().await;
    assert_eq!(last(), counts(0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn files_list_transfer_and_edit() {
    let dir = tmp("app-files");
    let mut app = App::new(&dir.join("device"), "laptop").unwrap();
    app.create(&dir.join("v.sbvault"), "long enough password", None).unwrap();
    let key = app.generate_key("k", "ed25519", None, true).unwrap();
    let Some((_sshd, port)) = sshd(&dir, &key.public) else { return };
    let host = app
        .save_host(HostInput {
            name: "local".into(),
            address: "127.0.0.1".into(),
            port: Some(port),
            user: Some(user()),
            key: Some(key.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let app = Mutex::new(app);
    let rt = Runtime::default();
    let fp = match rt.open_files(&app, &host, &[]).await {
        Err(sb_app::Error::Ssh(sb_core::ssh::Error::HostKeyUnknown { host, fingerprint })) => (host, fingerprint),
        other => panic!("expected an unknown host, got {:?}", other.map(|_| ())),
    };
    let f = rt.open_files(&app, &host, &[fp]).await.unwrap();
    assert_eq!(rt.counts().await, sb_app::Counts { sessions: 1, tunnels: 0 }, "a file panel is a session");
    assert!(f.home.starts_with('/'));

    // Beside a terminal of the same host: over its connection, until it moves a file; the panel
    // outlives the terminal.
    rt.close_files(f.id).await;
    let term = rt.open_terminal(&app, &host, &[], (80, 24), |_| {}).await.unwrap();
    let f = rt.open_files(&app, &host, &[]).await.unwrap();
    let sessions = async || rt.counts().await.sessions;
    assert_eq!(sessions().await, 1, "one connection for both");
    let spare = dir.join("spare.txt");
    std::fs::write(&spare, "x").unwrap();
    let to = format!("{}/spare-up.txt", dir.display());
    rt.upload(&app, f.id, &spare, &to, 9, |_, _| ()).await.unwrap();
    assert_eq!(sessions().await, 2, "files move over their own");
    let g = rt.open_files(&app, &host, &[]).await.unwrap();
    rt.close_terminal(term).await.unwrap();
    assert!(!rt.list(&app, g.id, &dir.display().to_string()).await.unwrap().is_empty());
    rt.close_files(g.id).await;
    assert_eq!(sessions().await, 1);

    // The server runs here as this user, so remote paths are paths of this test directory.
    let remote = dir.join("remote");
    std::fs::create_dir_all(&remote).unwrap();
    let r = |n: &str| format!("{}/{n}", remote.display());
    rt.mkdir(&app, f.id, &r("sub")).await.unwrap();
    let local = dir.join("local.txt");
    std::fs::write(&local, "server_name example;\n").unwrap();
    let mut seen = 0;
    rt.upload(&app, f.id, &local, &r("site.conf"), 1, |done, _| seen = done).await.unwrap();
    assert_eq!(seen, 21, "the last progress report always comes");
    let names: Vec<_> = rt.list(&app, f.id, &r("")).await.unwrap().into_iter().map(|e| (e.name, e.kind)).collect();
    assert_eq!(names, [("sub".to_string(), "dir"), ("site.conf".to_string(), "file")]);

    // Editor: save over the content it opened; a stale hash writes nothing.
    let t = rt.read_text(&app, f.id, &r("site.conf"), None).await.unwrap();
    assert_eq!(t.content, "server_name example;\n");
    rt.save_text(&app, f.id, &r("site.conf"), "server_name new;\n", &t.hash, None, None).await.unwrap();
    let stale = rt.save_text(&app, f.id, &r("site.conf"), "lost\n", &t.hash, None, None).await.unwrap_err();
    assert_eq!(serde_json::to_value(&stale).unwrap()["code"], "changed");
    assert_eq!(std::fs::read_to_string(remote.join("site.conf")).unwrap(), "server_name new;\n");
    // What the save replaced is kept on this device, and only there.
    let versions = app.lock().unwrap().file_versions(&host, &r("site.conf")).unwrap();
    assert_eq!(versions.len(), 1, "the refused save kept nothing");
    assert_eq!(app.lock().unwrap().file_version(&versions[0].id).unwrap(), "server_name example;\n");
    std::fs::write(remote.join("bin"), [0xff, 0xfe, 0]).unwrap();
    let not_text = rt.read_text(&app, f.id, &r("bin"), None).await.unwrap_err();
    assert_eq!(serde_json::to_value(&not_text).unwrap()["code"], "not_text");
    // A CP1251 file: read and written back in its encoding; a character it has no byte for is refused.
    std::fs::write(remote.join("ru.txt"), b"\xcf\xf0\xe8\xe2\xe5\xf2\n").unwrap();
    assert!(rt.read_text(&app, f.id, &r("ru.txt"), None).await.is_err(), "not UTF-8");
    let ru = rt.read_text(&app, f.id, &r("ru.txt"), Some("cp1251")).await.unwrap();
    assert_eq!((ru.content.as_str(), ru.encoding.as_str()), ("Привет\n", "windows-1251"));
    let h = rt.save_text(&app, f.id, &r("ru.txt"), "Пока\n", &ru.hash, Some("windows-1251"), None).await.unwrap();
    assert_eq!(std::fs::read(remote.join("ru.txt")).unwrap(), b"\xcf\xee\xea\xe0\n");
    assert!(matches!(rt.read_text(&app, f.id, &r("ru.txt"), Some("utf-16le")).await, Err(sb_app::Error::Invalid(_))));
    let emoji = rt.save_text(&app, f.id, &r("ru.txt"), "🙂\n", &h, Some("windows-1251"), None).await;
    assert!(matches!(emoji, Err(sb_app::Error::Invalid(_))));
    assert_eq!(std::fs::read(remote.join("ru.txt")).unwrap(), b"\xcf\xee\xea\xe0\n", "nothing written");
    // Shift_JIS 0xED40 (an NEC-selected IBM kanji) would be saved as 0xFA5C: not opened.
    std::fs::write(remote.join("jp.txt"), b"\xed\x40\n").unwrap();
    let jp = rt.read_text(&app, f.id, &r("jp.txt"), Some("shift_jis")).await.unwrap_err();
    assert_eq!(serde_json::to_value(&jp).unwrap()["code"], "not_text");

    // Download; a cancelled one stops and says so.
    rt.download(&app, f.id, &r("site.conf"), &dir.join("back.txt"), 2, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("back.txt")).unwrap(), "server_name new;\n");
    std::fs::write(remote.join("big"), vec![1u8; 16 << 20]).unwrap();
    let cancelled =
        rt.download(&app, f.id, &r("big"), &dir.join("big"), 3, |_, _| rt.cancel_transfer(3)).await.unwrap_err();
    assert_eq!(serde_json::to_value(&cancelled).unwrap()["code"], "cancelled");
    assert!(!dir.join("big").exists(), "only a complete download appears");

    // Search a folder on the server; the pattern is text, never shell.
    std::fs::write(remote.join("sub").join("a:b.conf"), "x\nlisten 80;\nserver_name new;\n").unwrap();
    let found = rt.search(&app, f.id, &r(""), "server_name new", false).await.unwrap();
    let mut hits: Vec<_> =
        found.matches.iter().map(|m| (m.path.rsplit('/').next().unwrap().to_string(), m.line)).collect();
    hits.sort();
    assert_eq!(hits, [("a:b.conf".to_string(), 3), ("site.conf".to_string(), 1)]);
    assert!(!found.truncated);
    let evil = rt.search(&app, f.id, &r(""), "'; touch pwned; '", false).await.unwrap();
    assert!(evil.matches.is_empty() && !remote.join("pwned").exists() && !dir.join("pwned").exists());
    let re = rt.search(&app, f.id, &r(""), "^listen [0-9]+;$", true).await.unwrap();
    assert_eq!(re.matches.len(), 1);
    // A pattern ending in a backslash (fish would end the quoting there) is text too.
    let slash = rt.search(&app, f.id, &r(""), "x\\", false).await.unwrap();
    assert!(slash.matches.is_empty());
    // grep's errors are reported, not shown as "nothing found".
    assert!(rt.search(&app, f.id, &r("no-such-dir"), "x", false).await.is_err());
    assert!(rt.search(&app, f.id, &r(""), "(", true).await.is_err());

    // Server to server (here the same server through a second panel's connection).
    let g = rt.open_files(&app, &host, &[]).await.unwrap();
    rt.copy_between(&app, f.id, &r("site.conf"), g.id, &r("copy.conf"), 4, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read_to_string(remote.join("copy.conf")).unwrap(), "server_name new;\n");
    rt.close_files(g.id).await;

    // Rename does not replace an existing file unless asked to.
    assert!(matches!(rt.rename(&app, f.id, &r("site.conf"), &r("bin"), false).await, Err(sb_app::Error::Invalid(_))));
    assert_eq!(std::fs::read(remote.join("bin")).unwrap(), [0xff, 0xfe, 0]);
    rt.rename(&app, f.id, &r("site.conf"), &r("bin"), true).await.unwrap();
    rt.remove(&app, f.id, &r("bin")).await.unwrap();
    assert!(!remote.join("bin").exists());

    let here: Vec<_> = sb_app::list_local(&dir).unwrap().into_iter().map(|e| (e.name, e.kind)).collect();
    assert!(here.contains(&("remote".to_string(), "dir")) && here.contains(&("local.txt".to_string(), "file")));
    rt.close_files(f.id).await;
    assert!(rt.list(&app, f.id, "/").await.is_err());
}

// A symlink in the folder: made with the Unix call (the test needs sshd anyway).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn folders_copy_both_ways() {
    let dir = tmp("app-folders");
    let mut app = App::new(&dir.join("device"), "laptop").unwrap();
    app.create(&dir.join("v.sbvault"), "long enough password", None).unwrap();
    let key = app.generate_key("k", "ed25519", None, true).unwrap();
    let Some((_sshd, port)) = sshd(&dir, &key.public) else { return };
    let host = app
        .save_host(HostInput {
            name: "local".into(),
            address: "127.0.0.1".into(),
            port: Some(port),
            user: Some(user()),
            key: Some(key.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let app = Mutex::new(app);
    let rt = Runtime::default();
    let fp = match rt.open_files(&app, &host, &[]).await {
        Err(sb_app::Error::Ssh(sb_core::ssh::Error::HostKeyUnknown { host, fingerprint })) => (host, fingerprint),
        other => panic!("expected an unknown host, got {:?}", other.map(|_| ())),
    };
    let f = rt.open_files(&app, &host, &[fp]).await.unwrap();
    let g = rt.open_files(&app, &host, &[]).await.unwrap();

    // A folder here: files, an empty folder, a nested one, and a symlink out of it (left out).
    let src = dir.join("project");
    std::fs::create_dir_all(src.join("src/deep")).unwrap();
    std::fs::create_dir_all(src.join("empty")).unwrap();
    std::fs::write(src.join("README"), "hello\n").unwrap();
    std::fs::write(src.join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(src.join("src/deep/data.bin"), vec![7u8; 300_000]).unwrap();
    std::os::unix::fs::symlink("/etc", src.join("etc-link")).unwrap();
    let remote = dir.join("remote");
    std::fs::create_dir_all(&remote).unwrap();
    let r = |n: &str| format!("{}/{n}", remote.display());

    // Up: one transfer, progress to the sum of the files' sizes.
    let mut last = (0, 0);
    let up = rt
        .copy_tree(&app, None, src.to_str().unwrap(), Some(f.id), &r("project"), 1, |d, t| last = (d, t))
        .await
        .unwrap();
    assert_eq!((up.files, up.folders, up.skipped.as_slice()), (3, 4, ["etc-link".to_string()].as_slice()));
    assert_eq!(last, (300_019, 300_019));
    let there = remote.join("project");
    assert_eq!(std::fs::read_to_string(there.join("src/main.rs")).unwrap(), "fn main() {}\n");
    assert_eq!(std::fs::read(there.join("src/deep/data.bin")).unwrap().len(), 300_000);
    assert!(there.join("empty").is_dir() && !there.join("etc-link").exists());

    // Into a folder that is there already: merged, a file of the same name replaced, others kept.
    std::fs::write(there.join("README"), "old\n").unwrap();
    std::fs::write(there.join("mine.txt"), "kept\n").unwrap();
    rt.copy_tree(&app, None, src.to_str().unwrap(), Some(f.id), &r("project"), 2, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read_to_string(there.join("README")).unwrap(), "hello\n");
    assert_eq!(std::fs::read_to_string(there.join("mine.txt")).unwrap(), "kept\n");

    // Down, and server to server.
    let back = dir.join("back");
    let down = rt.copy_tree(&app, Some(f.id), &r("project"), None, back.to_str().unwrap(), 3, |_, _| {}).await.unwrap();
    assert_eq!((down.files, down.folders), (4, 4));
    assert_eq!(std::fs::read_to_string(back.join("src/main.rs")).unwrap(), "fn main() {}\n");
    rt.copy_tree(&app, Some(f.id), &r("project"), Some(g.id), &r("copy"), 4, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read(remote.join("copy/src/deep/data.bin")).unwrap().len(), 300_000);

    // Into itself: what was there when it started, once.
    rt.copy_tree(&app, Some(f.id), &r("copy"), Some(g.id), &r("copy/inner"), 5, |_, _| {}).await.unwrap();
    assert!(remote.join("copy/inner/src/main.rs").exists() && !remote.join("copy/inner/inner").exists());

    // Cancelled: stops and says so; this computer to itself is refused.
    let c = rt
        .copy_tree(&app, Some(f.id), &r("project"), None, dir.join("c").to_str().unwrap(), 6, |_, _| {
            rt.cancel_transfer(6)
        })
        .await
        .unwrap_err();
    assert_eq!(serde_json::to_value(c).unwrap()["code"], "cancelled");
    assert!(
        rt.copy_tree(&app, None, src.to_str().unwrap(), None, dir.join("e").to_str().unwrap(), 8, |_, _| {})
            .await
            .is_err()
    );
    // A file alone (dropped from the system's file manager) is copied as one.
    let readme = src.join("README");
    let one = rt.copy_tree(&app, None, readme.to_str().unwrap(), Some(f.id), &r("README"), 9, |_, _| {}).await.unwrap();
    assert_eq!((one.files, one.folders), (1, 0));
    assert_eq!(std::fs::read_to_string(remote.join("README")).unwrap(), "hello\n");
    rt.close_files(f.id).await;
    rt.close_files(g.id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_reconnect_and_lock_while_connecting() {
    let dir = tmp("app-reconnect");
    let mut app = App::new(&dir.join("device"), "laptop").unwrap();
    app.create(&dir.join("v.sbvault"), "long enough password", None).unwrap();
    let key = app.generate_key("k", "ed25519", None, true).unwrap();
    let Some((_sshd, port)) = sshd(&dir, &key.public) else { return };
    // The host is reached through a relay that is slow to connect and can cut every connection.
    let relay = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay_port = relay.local_addr().unwrap().port();
    let (cut, _) = tokio::sync::broadcast::channel::<()>(1);
    let cuts = cut.clone();
    tokio::spawn(async move {
        while let Ok((mut c, _)) = relay.accept().await {
            let mut stop = cuts.subscribe();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut c, &mut s) => {}
                    _ = stop.recv() => {}
                }
            });
        }
    });
    let host = app
        .save_host(HostInput {
            name: "relayed".into(),
            address: "127.0.0.1".into(),
            port: Some(relay_port),
            user: Some(user()),
            key: Some(key.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let app = Mutex::new(app);
    let rt = Runtime::default();
    let fp = match rt.open_files(&app, &host, &[]).await {
        Err(sb_app::Error::Ssh(sb_core::ssh::Error::HostKeyUnknown { host, fingerprint })) => (host, fingerprint),
        other => panic!("expected an unknown host, got {:?}", other.map(|_| ())),
    };
    let f = rt.open_files(&app, &host, &[fp]).await.unwrap();
    rt.list(&app, f.id, &f.home).await.unwrap();

    // The connection drops (sleep, a server restart): the next call makes it again, same id.
    cut.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    rt.list(&app, f.id, &f.home).await.unwrap();
    rt.list(&app, f.id, &f.home).await.unwrap();

    // Locking while a connection is being made: it is ended, not kept running.
    let (late, ()) = tokio::join!(rt.open_files(&app, &host, &[]), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        rt.close_all().await;
    });
    assert!(matches!(late, Err(sb_app::Error::Locked)), "{:?}", late.map(|_| ()));
    assert!(rt.list(&app, f.id, &f.home).await.is_err(), "closed by the lock");
}

/// The vault's copy on one of its own hosts over SFTP: created, merged with another device's
/// write, written back; a host whose key was never seen is refused, not trusted.
#[tokio::test(flavor = "multi_thread")]
async fn sftp_copy_merges_both_ways() {
    let dir = tmp("app-sftp-copy");
    let mut app = App::new(&dir.join("device"), "laptop").unwrap();
    app.create(&dir.join("v.sbvault"), "long enough password", None).unwrap();
    let key = app.generate_key("k", "ed25519", None, true).unwrap();
    let Some((_sshd, port)) = sshd(&dir, &key.public) else { return };
    let host = app
        .save_host(HostInput {
            name: "local".into(),
            address: "127.0.0.1".into(),
            port: Some(port),
            user: Some(user()),
            key: Some(key.id.clone()),
            ..Default::default()
        })
        .unwrap();
    let copy = dir.join("copy.sbvault");
    let input = sb_app::SftpCopyInput { host: host.clone(), path: copy.display().to_string() };
    app.set_sftp_copy(Some(input)).unwrap();
    let app = Mutex::new(app);
    let rt = Runtime::default();

    rt.sync_sftp(&app).await;
    let view = app.lock().unwrap().sync().unwrap().sftp.unwrap();
    assert!(view.error.as_deref().is_some_and(|e| e.contains("not a known host")), "{view:?}");
    assert!(!copy.exists());

    // Seen once (a file panel), the key is known: the copy is written.
    let fp = match rt.open_files(&app, &host, &[]).await {
        Err(sb_app::Error::Ssh(sb_core::ssh::Error::HostKeyUnknown { host, fingerprint })) => (host, fingerprint),
        other => panic!("expected an unknown host, got {:?}", other.map(|_| ())),
    };
    rt.open_files(&app, &host, &[fp]).await.unwrap();
    rt.sync_sftp(&app).await;
    let view = app.lock().unwrap().sync().unwrap().sftp.unwrap();
    assert_eq!((view.wrote, view.error, view.host_name.as_str()), (true, None, "local"));

    // Another device opens the copy and adds a snippet; this one merges it and adds its own.
    let mut other = App::new(&dir.join("other"), "phone").unwrap();
    other.unlock(&copy, "long enough password", None).unwrap();
    let snippet = |n: &str| sb_app::SnippetInput {
        id: None,
        name: n.into(),
        command: "uptime".into(),
        tags: vec![],
        dangerous: false,
    };
    other.save_snippet(snippet("from phone")).unwrap();
    other.lock();
    app.lock().unwrap().save_snippet(snippet("from laptop")).unwrap();
    rt.sync_sftp(&app).await;
    let names = |a: &App| {
        let mut n: Vec<_> = a.snippets().unwrap().into_iter().map(|s| s.name).collect();
        n.sort();
        n
    };
    assert_eq!(names(&app.lock().unwrap()), ["from laptop", "from phone"]);
    other.unlock(&copy, "long enough password", None).unwrap();
    assert_eq!(names(&other), ["from laptop", "from phone"], "written back");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn local_terminal_runs_a_shell() {
    let rt = Runtime::default();
    let events = Arc::new(Mutex::new(Vec::<TermEvent>::new()));
    let e = events.clone();
    let id = rt.open_local_terminal((80, 24), move |ev| e.lock().unwrap().push(ev)).unwrap();
    let output = || {
        let ev = events.lock().unwrap();
        let bytes: Vec<u8> =
            ev.iter().flat_map(|e| if let TermEvent::Data { bytes } = e { bytes.clone() } else { vec![] }).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    rt.resize(id, 100, 30).await.unwrap();
    rt.write(id, b"echo local-$((40+2)) $COLUMNS\r").await.unwrap();
    for _ in 0..100 {
        if output().contains("local-42 100") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(output().contains("local-42 100"), "{}", output());
    rt.write(id, b"exit 3\r").await.unwrap();
    for _ in 0..100 {
        if events.lock().unwrap().iter().any(|e| matches!(e, TermEvent::Closed { .. })) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(events.lock().unwrap().contains(&TermEvent::Closed { exit: Some(3) }), "{}", output());
    rt.close_terminal(id).await.unwrap();
    assert!(rt.write(id, b"x").await.is_err(), "closed: no longer there");
}
