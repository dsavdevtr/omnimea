//! End-to-end run of the `sbvault` binary with real (default) Argon2id parameters.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    ok: bool,
    code: Option<i32>,
    out: String,
    err: String,
}

/// Run sbvault as a device whose state lives in `home`.
fn sb(home: &Path, env: &[(&str, &str)], args: &[&str]) -> Run {
    let o = Command::new(env!("CARGO_BIN_EXE_sbvault"))
        .args(args)
        .env("XDG_CONFIG_HOME", home)
        .env_remove("SBVAULT_PASSWORD")
        .env_remove("SBVAULT_NEW_PASSWORD")
        .env_remove("SBVAULT_RECOVERY")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    Run {
        ok: o.status.success(),
        code: o.status.code(),
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
    }
}

fn tmp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const PW: &[(&str, &str)] = &[("SBVAULT_PASSWORD", "first password")];

#[test]
fn full_cycle() {
    let dir = tmp("cli-full-cycle");
    let (home_a, home_b) = (dir.join("a"), dir.join("b"));
    let file = dir.join("v.sbvault");
    let f = file.to_str().unwrap();

    let init = sb(&home_a, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]);
    assert!(init.ok, "{}", init.err);
    let phrase = init.out.lines().find(|l| l.split_whitespace().count() == 24).unwrap().trim().to_string();
    assert!(!sb(&home_a, &[("SBVAULT_NEW_PASSWORD", "short")], &["init", dir.join("w.sbvault").to_str().unwrap()]).ok);

    let info = sb(&home_a, &[], &["info", f]);
    assert!(info.out.contains("slot      password (argon2id m=65536 KiB t=3 p=1)"), "{}", info.out);
    assert!(info.out.contains("slot      recovery"));

    let add = sb(&home_a, PW, &["add", f, "host", "name=web", "address=192.0.2.5", "port:=2222"]);
    assert!(add.ok, "{}", add.err);
    let id = add.out.trim().to_string();
    assert!(sb(&home_a, PW, &["set", f, &id, "name=web-1"]).ok);
    let export = sb(&home_a, PW, &["export", f]);
    let records: serde_json::Value = serde_json::from_str(&export.out).unwrap();
    assert_eq!(records[&id]["name"], "web-1");
    assert_eq!(records[&id]["port"], 2222);
    assert_eq!(records[&id]["kind"], "host");
    let history = sb(&home_a, PW, &["history", f, &id, "name"]);
    assert_eq!(history.out.lines().count(), 2);
    assert!(history.out.lines().last().unwrap().ends_with("\"web\""));

    let wrong = sb(&home_a, &[("SBVAULT_PASSWORD", "nope nope")], &["export", f]);
    assert!(!wrong.ok && wrong.err.contains("wrong password"));

    // Device B works on a conflicted copy; A keeps editing the original; then merge.
    let copy = dir.join("v (conflicted copy).sbvault");
    std::fs::copy(&file, &copy).unwrap();
    let c = copy.to_str().unwrap();
    let id_b = sb(&home_b, PW, &["add", c, "host", "name=from-b"]).out.trim().to_string();
    assert!(sb(&home_a, PW, &["set", f, &id, "port:=22"]).ok);
    let merge = sb(&home_a, PW, &["merge", f, c]);
    assert!(merge.ok, "{}", merge.err);
    let records: serde_json::Value = serde_json::from_str(&sb(&home_a, PW, &["export", f]).out).unwrap();
    assert_eq!(records[&id_b]["name"], "from-b");
    assert_eq!(records[&id]["port"], 22);

    // An old copy is noticed and not written to without --force.
    let old = dir.join("old.sbvault");
    std::fs::copy(&copy, &old).unwrap();
    let o = old.to_str().unwrap();
    let r = sb(&home_a, PW, &["set", o, &id_b, "note=written to the old copy"]);
    assert!(!r.ok && r.err.contains("older"), "{}", r.err);
    assert!(sb(&home_a, PW, &["set", o, &id_b, "note=written to the old copy", "--force"]).ok);
    // Now the main file lacks that change, which is reported until the copies are merged.
    assert!(sb(&home_a, PW, &["export", f]).err.contains("older"));
    assert!(sb(&home_a, PW, &["merge", f, o]).ok);
    let after = sb(&home_a, PW, &["export", f]);
    assert!(!after.err.contains("older") && after.out.contains("written to the old copy"), "{}", after.err);

    // Password change, then recovery with the phrase.
    let p = sb(
        &home_a,
        &[("SBVAULT_PASSWORD", "first password"), ("SBVAULT_NEW_PASSWORD", "second password")],
        &["passwd", f],
    );
    assert!(p.ok, "{}", p.err);
    assert!(!sb(&home_a, PW, &["export", f]).ok);
    let rec =
        sb(&home_a, &[("SBVAULT_RECOVERY", &phrase), ("SBVAULT_NEW_PASSWORD", "third password")], &["recover", f]);
    assert!(rec.ok, "{}", rec.err);
    let third = sb(&home_a, &[("SBVAULT_PASSWORD", "third password")], &["export", f]);
    assert!(third.ok && third.out.contains("from-b"));
    assert!(sb(&home_a, &[("SBVAULT_PASSWORD", "third password")], &["rm", f, &id]).ok);
    assert!(!sb(&home_a, &[("SBVAULT_PASSWORD", "third password")], &["export", f]).out.contains("web-1"));
}

#[test]
fn keyfile_is_a_second_factor() {
    let dir = tmp("cli-keyfile");
    let home = dir.join("h");
    let key = dir.join("key.bin");
    std::fs::write(&key, b"random bytes on a usb stick").unwrap();
    let (f, k) = (dir.join("v.sbvault"), key.to_str().unwrap().to_string());
    let f = f.to_str().unwrap();
    assert!(sb(&home, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f, "--keyfile", &k]).ok);
    let no_key = sb(&home, PW, &["export", f]);
    assert!(!no_key.ok && no_key.err.contains("key file"), "{}", no_key.err);
    assert!(sb(&home, PW, &["export", f, "--keyfile", &k]).ok);
    assert!(sb(&home, &[], &["info", f]).out.contains("key file"));
}

#[test]
fn import_ssh_config() {
    let dir = tmp("cli-import-ssh");
    let home = dir.join("home");
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(
        home.join(".ssh/config"),
        "Host nas\n  HostName 192.0.2.10\n  User admin\n  IdentityFile ~/.ssh/id_nas\n",
    )
    .unwrap();
    let key = home.join(".ssh/id_nas");
    assert!(
        Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "nas-key", "-f"])
            .arg(&key)
            .status()
            .unwrap()
            .success()
    );
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    let h = home.to_str().unwrap();
    assert!(sb(&home, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    let env = [("SBVAULT_PASSWORD", "first password"), ("HOME", h)];
    let imp = sb(&home, &env, &["import-ssh", f]);
    assert!(imp.ok && imp.out.contains("Imported 1 host(s), 1 key(s)"), "{} {}", imp.out, imp.err);
    let export = sb(&home, &env, &["export", f]).out;
    assert!(
        export.contains("192.0.2.10") && export.contains("BEGIN OPENSSH PRIVATE KEY") && export.contains("nas-key")
    );
    assert!(sb(&home, &env, &["import-ssh", f]).out.contains("1 host(s) were already there"));
}

#[test]
fn keygen_and_key_import() {
    let dir = tmp("cli-keys");
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&dir, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    let made = sb(&dir, PW, &["keygen", f, "laptop", "--type", "ecdsa", "--bits", "384"]);
    assert!(made.ok, "{}", made.err);
    let lines: Vec<&str> = made.out.lines().collect();
    assert!(
        lines[1].starts_with("SHA256:")
            && lines[2].starts_with("ecdsa-sha2-nistp384 ")
            && lines[2].ends_with(" laptop")
    );
    assert!(!sb(&dir, PW, &["keygen", f, "x", "--type", "rsa", "--bits", "512"]).ok);

    let ppk = concat!(env!("CARGO_MANIFEST_DIR"), "/../sb-core/src/keys/putty_ed25519_enc.ppk");
    let env = [("SBVAULT_PASSWORD", "first password"), ("SBVAULT_KEY_PASSPHRASE", "123")];
    let imp = sb(&dir, &env, &["key-import", f, ppk, "from putty"]);
    assert!(imp.ok, "{}", imp.err);
    let records: serde_json::Value = serde_json::from_str(&sb(&dir, PW, &["export", f]).out).unwrap();
    let key = &records[imp.out.lines().next().unwrap()];
    assert_eq!(key["name"], "from putty");
    assert!(key["private"].as_str().unwrap().contains("BEGIN OPENSSH PRIVATE KEY"));
    assert!(key["public"].as_str().unwrap().starts_with("ssh-ed25519 "));
}

/// An OpenSSH server on localhost running as the current user; killed on drop.
struct Sshd(std::process::Child);

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_sshd(dir: &Path, authorized: &str) -> Option<(Sshd, u16)> {
    if !Path::new("/usr/sbin/sshd").exists() {
        eprintln!("sshd not found: test skipped");
        return None;
    }
    let key = dir.join("host_key");
    assert!(
        Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key).status().unwrap().success()
    );
    std::fs::write(dir.join("authorized_keys"), authorized).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let d = dir.display();
    let config = format!(
        "Port {port}\nListenAddress 127.0.0.1\nHostKey {d}/host_key\nPidFile {d}/pid\nAuthorizedKeysFile {d}/authorized_keys\n\
         UsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\nStrictModes no\n\
         Subsystem sftp internal-sftp\n"
    );
    std::fs::write(dir.join("sshd_config"), config).unwrap();
    let sshd = Sshd(Command::new("/usr/sbin/sshd").args(["-D", "-f"]).arg(dir.join("sshd_config")).spawn().unwrap());
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Some((sshd, port));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("sshd did not start");
}

#[test]
fn exec_on_a_host_from_the_vault() {
    let dir = tmp("cli-exec");
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&dir, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    let made = sb(&dir, PW, &["keygen", f, "mykey"]);
    let (key_id, public) = (made.out.lines().next().unwrap().to_string(), made.out.lines().nth(2).unwrap().to_string());
    let Some((_sshd, port)) = start_sshd(&dir, &public) else { return };
    let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
    let port = format!("port:={port}");
    let user = format!("user={}", user.trim());
    let key = format!("key={key_id}");
    assert!(sb(&dir, PW, &["add", f, "host", "name=local", "address=127.0.0.1", &port, &user, &key]).ok);

    let unknown = sb(&dir, PW, &["exec", f, "local", "echo", "hi"]);
    assert!(!unknown.ok && unknown.err.contains("--accept-new"), "{}", unknown.err);
    let first = sb(&dir, PW, &["exec", "--accept-new", f, "local", "echo", "hi"]);
    assert_eq!((first.code, first.out.as_str()), (Some(0), "hi\n"), "{}", first.err);
    assert!(first.err.contains("host key saved"));
    let again = sb(&dir, PW, &["exec", f, "local", "echo out; exit 7"]);
    assert_eq!((again.code, again.out.as_str()), (Some(7), "out\n"), "{}", again.err);
    let records: serde_json::Value = serde_json::from_str(&sb(&dir, PW, &["export", f]).out).unwrap();
    let known = records.as_object().unwrap().values().filter(|r| r["kind"] == "known_host").count();
    assert_eq!(known, 1);

    // Options inside the remote command are the command's, not sbvault's.
    let flags = sb(&dir, PW, &["exec", f, "local", "echo", "A", "--type", "json", "--force", "B"]);
    assert_eq!(flags.out, "A --type json --force B\n", "{}", flags.err);
    assert!(!sb(&dir, PW, &["export", f, "--bogus"]).ok);
    // Two hosts with one name: refuse to guess.
    assert!(sb(&dir, PW, &["add", f, "host", "name=local", "address=127.0.0.1", "port:=1"]).ok);
    let twice = sb(&dir, PW, &["exec", f, "local", "true"]);
    assert!(!twice.ok && twice.err.contains("several hosts"), "{}", twice.err);
}

/// Answers every HTTP request with `body` (std thread, for the CLI tests).
fn http_server(body: &'static str) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let (mut buf, mut got) = ([0u8; 1024], Vec::new());
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => got.extend_from_slice(&buf[..n]),
                }
            }
            let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        }
    });
    port
}

#[test]
fn tunnel_command_until_ctrl_c() {
    let dir = tmp("cli-tunnel");
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&dir, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    let made = sb(&dir, PW, &["keygen", f, "k"]);
    let (key_id, public) = (made.out.lines().next().unwrap().to_string(), made.out.lines().nth(2).unwrap().to_string());
    let Some((_sshd, port)) = start_sshd(&dir, &public) else { return };
    let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
    let (port, user, key) = (format!("port:={port}"), format!("user={}", user.trim()), format!("key={key_id}"));
    let host =
        sb(&dir, PW, &["add", f, "host", "name=srv", "address=127.0.0.1", &port, &user, &key]).out.trim().to_string();
    let web = http_server("through the tunnel");
    let local_port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let fields = [
        "name=web".to_string(),
        format!("host={host}"),
        "type=local".into(),
        format!("bind_port:={local_port}"),
        "target_host=127.0.0.1".into(),
        format!("target_port:={web}"),
    ];
    let mut add = vec!["add", f, "tunnel"];
    add.extend(fields.iter().map(String::as_str));
    assert!(sb(&dir, PW, &add).ok);

    let mut child = Command::new(env!("CARGO_BIN_EXE_sbvault"))
        .args(["tunnel", "--accept-new", f, "web"])
        .env("XDG_CONFIG_HOME", &dir)
        .env("SBVAULT_PASSWORD", "first password")
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut err = std::io::BufReader::new(child.stderr.take().unwrap());
    let mut seen = String::new();
    while !seen.contains("Tunnels are running") {
        let mut line = String::new();
        assert!(std::io::BufRead::read_line(&mut err, &mut line).unwrap() > 0, "sbvault tunnel exited: {seen}");
        seen += &line;
    }
    assert!(seen.contains(&format!("listening on 127.0.0.1:{local_port}")), "{seen}");
    let body = Command::new("curl")
        .args(["-s", "--max-time", "10", &format!("http://127.0.0.1:{local_port}/")])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&body.stdout), "through the tunnel");
    assert!(Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap().success());
    assert!(child.wait().unwrap().success());
}

#[test]
fn sftp_put_ls_get() {
    let dir = tmp("cli-sftp");
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&dir, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    let made = sb(&dir, PW, &["keygen", f, "k"]);
    let (key_id, public) = (made.out.lines().next().unwrap().to_string(), made.out.lines().nth(2).unwrap().to_string());
    let Some((_sshd, port)) = start_sshd(&dir, &public) else { return };
    let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
    let (port, user, key) = (format!("port:={port}"), format!("user={}", user.trim()), format!("key={key_id}"));
    assert!(sb(&dir, PW, &["add", f, "host", "name=srv", "address=127.0.0.1", &port, &user, &key]).ok);
    let remote_dir = dir.join("remote");
    std::fs::create_dir_all(&remote_dir).unwrap();
    let local = dir.join("notes.txt");
    std::fs::write(&local, "some notes\n").unwrap();
    let remote = format!("{}/notes.txt", remote_dir.display());

    let put = sb(&dir, PW, &["put", "--accept-new", f, "srv", local.to_str().unwrap(), &remote]);
    assert!(put.ok, "{}", put.err);
    let ls = sb(&dir, PW, &["ls", f, "srv", remote_dir.to_str().unwrap()]);
    assert!(ls.ok && ls.out.contains("notes.txt") && ls.out.contains(" 11 "), "{} {}", ls.out, ls.err);
    let back = dir.join("back.txt");
    assert!(sb(&dir, PW, &["get", f, "srv", &remote, back.to_str().unwrap()]).ok);
    assert_eq!(std::fs::read_to_string(back).unwrap(), "some notes\n");
    // A directory as the destination keeps the file name, on both sides.
    let into = dir.join("into");
    std::fs::create_dir_all(&into).unwrap();
    assert!(sb(&dir, PW, &["get", f, "srv", &remote, into.to_str().unwrap()]).ok);
    assert_eq!(std::fs::read_to_string(into.join("notes.txt")).unwrap(), "some notes\n");
    let sub = remote_dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    assert!(sb(&dir, PW, &["put", f, "srv", local.to_str().unwrap(), &format!("{}/", sub.display())]).ok);
    assert_eq!(std::fs::read_to_string(sub.join("notes.txt")).unwrap(), "some notes\n");
}

/// Run sbvault without a controlling terminal, so a password prompt fails instead of waiting.
#[cfg(target_os = "linux")] // setsid(1): no terminal to ask a password on; macOS has no such command
fn sb_detached(home: &Path, args: &[&str]) -> Run {
    let o = Command::new("setsid")
        .arg("-w")
        .arg(env!("CARGO_BIN_EXE_sbvault"))
        .args(args)
        .env("XDG_CONFIG_HOME", home)
        .env_remove("SBVAULT_PASSWORD")
        .env_remove("SBVAULT_NEW_PASSWORD")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    Run {
        ok: o.status.success(),
        code: o.status.code(),
        out: String::from_utf8(o.stdout).unwrap(),
        err: String::from_utf8(o.stderr).unwrap(),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn local_keys_and_quick_unlock() {
    let dir = tmp("cli-device");
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&dir, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);

    // A key kept only on this device: not in the synced vault, yet usable for hosts.
    let made = sb(&dir, PW, &["keygen", "--local", f, "laptop-only"]);
    assert!(made.ok && made.err.contains("only on this device"), "{}", made.err);
    let (key_id, public) = (made.out.lines().next().unwrap().to_string(), made.out.lines().nth(2).unwrap().to_string());
    let synced = sb(&dir, PW, &["export", f]).out;
    assert!(!synced.contains(&key_id) && !synced.contains("PRIVATE KEY"));
    assert!(sb(&dir, PW, &["export", "--local", f]).out.contains(&key_id));
    assert!(!sb(&dir, PW, &["add", "--local", f, "key", "private=oops"]).ok); // --local is not for add
    if let Some((_sshd, port)) = start_sshd(&dir, &public) {
        let user = String::from_utf8(Command::new("id").arg("-un").output().unwrap().stdout).unwrap();
        let (port, user, key) = (format!("port:={port}"), format!("user={}", user.trim()), format!("key={key_id}"));
        assert!(sb(&dir, PW, &["add", f, "host", "name=srv", "address=127.0.0.1", &port, &user, &key]).ok);
        let run = sb(&dir, PW, &["exec", "--accept-new", f, "srv", "echo", "with the local key"]);
        assert_eq!(run.out, "with the local key\n", "{}", run.err);
    }

    // Quick unlock through the OS keyring (the kernel keyring on Linux).
    let on = sb(&dir, PW, &["remember", f]);
    if !on.ok && on.err.contains("keyring") {
        eprintln!("no OS keyring here: quick unlock not tested ({})", on.err);
        return;
    }
    assert!(on.ok, "{}", on.err);
    let quick = sb_detached(&dir, &["export", f]);
    assert!(quick.ok && quick.out.contains("srv"), "{}", quick.err);
    // Changing the password still needs the password itself.
    assert!(!sb_detached(&dir, &["passwd", f]).ok);
    assert!(sb(&dir, &[], &["forget", f]).ok);
    let off = sb_detached(&dir, &["export", f]);
    assert!(!off.ok, "{}", off.out);
}

#[test]
fn local_key_removal() {
    let dir = tmp("cli-local-rm");
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&dir, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    let id = sb(&dir, PW, &["keygen", "--local", f, "k"]).out.lines().next().unwrap().to_string();
    assert!(!sb(&dir, PW, &["rm", f, &id]).ok); // not in the synced vault
    assert!(sb(&dir, PW, &["rm", "--local", f, &id]).ok);
    assert!(!sb(&dir, PW, &["export", "--local", f]).out.contains(&id));
}

#[test]
fn sync_merges_conflicted_copies() {
    let dir = tmp("cli-sync");
    let (home_a, home_b) = (dir.join("a"), dir.join("b"));
    let folder = dir.join("Dropbox");
    std::fs::create_dir_all(&folder).unwrap();
    let f = folder.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&home_a, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    // Device b edits a copy that the sync program saved as a conflicted copy; a edits the main file.
    let copy = folder.join("v (conflicted copy from b).sbvault");
    std::fs::copy(f, &copy).unwrap();
    let from_b = sb(&home_b, PW, &["add", copy.to_str().unwrap(), "host", "name=from-b"]).out.trim().to_string();
    let from_a = sb(&home_a, PW, &["add", f, "host", "name=from-a"]).out.trim().to_string();

    let run = sb(&home_a, PW, &["sync", f]);
    assert!(run.ok && run.err.contains("removed") && run.err.contains("wrote"), "{}", run.err);
    assert!(!copy.exists());
    let records: serde_json::Value = serde_json::from_str(&sb(&home_a, PW, &["export", f]).out).unwrap();
    assert!(records.get(&from_a).is_some() && records.get(&from_b).is_some());
    // Nothing left to do: no write.
    assert!(!sb(&home_a, PW, &["sync", f]).err.contains("wrote"));
    // Run from inside the folder with a relative path: the vault must not take itself for a copy.
    let rel = Command::new(env!("CARGO_BIN_EXE_sbvault"))
        .args(["sync", "v.sbvault"])
        .current_dir(&folder)
        .env("XDG_CONFIG_HOME", &home_a)
        .env("SBVAULT_PASSWORD", "first password")
        .output()
        .unwrap();
    assert!(rel.status.success() && !String::from_utf8_lossy(&rel.stderr).contains("removed"));
    assert!(folder.join("v.sbvault").exists());
    assert!(!sb(&home_a, PW, &["export", "--watch", f]).ok);
}

/// With no password in the environment and no terminal (a script), it says so instead of waiting.
#[test]
fn no_terminal_no_wait() {
    let dir = tmp("no-terminal");
    let f = dir.join("v.sbvault");
    let f = f.to_str().unwrap();
    assert!(sb(&dir, &[("SBVAULT_NEW_PASSWORD", "first password")], &["init", f]).ok);
    let r = sb(&dir, &[], &["export", f]);
    assert!(!r.ok && r.err.contains("SBVAULT_PASSWORD"), "{}", r.err);
}

#[test]
fn omnimea_notify_emits_osc7501() {
    let bin = env!("CARGO_BIN_EXE_omnimea");
    let out = std::process::Command::new(bin)
        .args(["notify", "--level", "blocked", "--msg", "Approve deploy"])
        .env_remove("TMUX_PANE")
        .output()
        .expect("run omnimea notify");
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    // `msg` is base64 ("Approve deploy"), as herdr-core expects.
    assert!(stdout.contains("\x1b]7501;state=blocked:app=omnimea:msg=QXBwcm92ZSBkZXBsb3k=\x07"), "stdout: {stdout:?}");
}
