//! Hosts saved in other SSH clients, read into the same shape as `~/.ssh/config` (and imported
//! the same way, `ssh_config::import_into`): PuTTY (its registry export on Windows, `~/.putty`
//! elsewhere), MobaXterm (`MobaXterm.ini`), SecureCRT (its session files). Only SSH sessions; what
//! cannot be carried over is said in the warnings. Passwords are never read.

use crate::ssh_config::{Forward, Parsed, SshHost, bind, host_port};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// `%41` -> `A` (PuTTY session names).
fn unpercent(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(c) => (out.push(c), i += 3),
            None => (out.push(b[i]), i += 1),
        };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Text that may be UTF-16 (what `reg export` writes) or UTF-8.
pub fn text(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => {
            let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
            String::from_utf16_lossy(&units)
        }
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// One PuTTY session from its settings (strings; numbers in decimal).
fn putty_session(name: &str, v: &BTreeMap<String, String>, out: &mut Parsed) {
    let get = |k: &str| v.get(k).map(String::as_str).filter(|s| !s.is_empty());
    let Some(host) = get("HostName") else { return }; // "Default Settings" and other empty ones
    if let Some(p) = get("Protocol").filter(|p| *p != "ssh") {
        return out.warnings.push(format!("{name}: {p}, not SSH: skipped"));
    }
    // "user@host" in the host field is how PuTTY users often save it.
    let (user, address) = match host.rsplit_once('@') {
        Some((u, h)) => (Some(u.to_string()), h.to_string()),
        None => (get("UserName").map(str::to_string), host.to_string()),
    };
    let mut h = SshHost {
        alias: name.to_string(),
        address: Some(address),
        port: get("PortNumber").and_then(|p| p.parse().ok()),
        user,
        keepalive: get("PingIntervalSecs").and_then(|p| p.parse().ok()).filter(|&s| s > 0),
        identity_files: get("PublicKeyFile").map(PathBuf::from).into_iter().collect(),
        ..SshHost::default()
    };
    // Proxy type 6 is "SSH to the proxy and use port forwarding": a jump host.
    match get("ProxyMethod") {
        Some("6") => {
            let proxy = get("ProxyHost").unwrap_or_default();
            let user = get("ProxyUsername").map(|u| format!("{u}@")).unwrap_or_default();
            let port = get("ProxyPort").filter(|p| *p != "22").map(|p| format!(":{p}")).unwrap_or_default();
            h.jump.push(format!("{user}{proxy}{port}"));
        }
        Some("0") | None => {}
        Some(_) => out.warnings.push(format!("{name}: its proxy (not an SSH jump host) is not imported")),
    }
    // "L8080=localhost:80,4R2222=localhost:22,D1080": the leading 4 or 6 is the IP version.
    for f in get("PortForwardings").unwrap_or_default().split(',').filter(|f| !f.is_empty()) {
        let f = f.trim_start_matches(['4', '6']);
        let kind = match f.chars().next() {
            Some('L') => "local",
            Some('R') => "remote",
            Some('D') => "dynamic",
            _ => continue,
        };
        let (from, to) = f[1..].split_once('=').map_or((&f[1..], None), |(a, b)| (a, Some(b)));
        let fwd = bind(from).and_then(|(bind_address, bind_port)| {
            let target = match to {
                Some(t) if kind != "dynamic" => Some(host_port(t)?),
                None if kind == "dynamic" => None,
                _ => return None,
            };
            Some(Forward { kind, bind_address, bind_port, target })
        });
        match fwd {
            Some(x) => h.forwards.push(x),
            None => out.warnings.push(format!("{name}: forwarding {f} not understood")),
        }
    }
    out.hosts.push(h);
}

/// PuTTY's sessions as `reg export HKCU\Software\SimonTatham\PuTTY\Sessions` writes them.
pub fn putty_reg(reg: &str) -> Parsed {
    let mut out = Parsed { hosts: Vec::new(), warnings: Vec::new() };
    let mut session: Option<(String, BTreeMap<String, String>)> = None;
    for line in reg.lines().map(str::trim) {
        if let Some(key) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            if let Some((name, v)) = session.take() {
                putty_session(&name, &v, &mut out);
            }
            let name = key.rsplit_once("\\Sessions\\").map(|(_, n)| n).filter(|n| !n.contains('\\'));
            session = name.map(|n| (unpercent(n), BTreeMap::new()));
        } else if let (Some((_, v)), Some((k, val))) = (session.as_mut(), line.split_once('=')) {
            let k = k.trim_matches('"').to_string();
            let val = if let Some(d) = val.strip_prefix("dword:") {
                u32::from_str_radix(d, 16).map(|n| n.to_string()).unwrap_or_default()
            } else if let Some(s) = val.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                s.replace("\\\\", "\u{0}").replace("\\\"", "\"").replace('\u{0}', "\\")
            } else {
                continue;
            };
            v.insert(k, val);
        }
    }
    if let Some((name, v)) = session {
        putty_session(&name, &v, &mut out);
    }
    out
}

/// PuTTY on Linux and macOS: one file per session in `~/.putty/sessions`, `Key=value` lines.
pub fn putty_dir(dir: &Path) -> Parsed {
    let mut out = Parsed { hosts: Vec::new(), warnings: Vec::new() };
    let mut files: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    for path in files.iter().filter(|p| p.is_file()) {
        let Ok(body) = fs::read(path) else { continue };
        let v = text(&body)
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let name = unpercent(&path.file_name().unwrap_or_default().to_string_lossy());
        putty_session(&name, &v, &mut out);
    }
    out
}

/// MobaXterm's bookmarks (`MobaXterm.ini`): `name=#109#0%host%port%user%...` is an SSH session,
/// its folder in the section's `SubRep`. `home` stands for `_ProfileDir_` in key paths.
pub fn mobaxterm(ini: &str, home: &Path) -> Parsed {
    let mut out = Parsed { hosts: Vec::new(), warnings: Vec::new() };
    let mut in_bookmarks = false;
    let mut folder = String::new();
    for line in ini.lines().map(str::trim) {
        if line.starts_with('[') {
            in_bookmarks = line.starts_with("[Bookmarks");
            folder.clear();
            continue;
        }
        let Some((name, value)) = line.split_once('=').filter(|_| in_bookmarks) else { continue };
        match name {
            "SubRep" => folder = value.replace('\\', "/"),
            "ImgNum" => {}
            _ => {
                let Some(ssh) = value.strip_prefix("#109#") else {
                    if value.starts_with('#') {
                        out.warnings.push(format!("{name}: not an SSH session: skipped"));
                    }
                    continue;
                };
                let f: Vec<&str> = ssh.split('#').next().unwrap_or_default().split('%').collect();
                let field = |i: usize| f.get(i).copied().filter(|s| !s.is_empty() && *s != "-1");
                let Some(address) = field(1) else { continue };
                let key = field(14).filter(|k| k.contains(['\\', '/'])).map(|k| {
                    let p = k.replace("_ProfileDir_", &home.display().to_string()).replace("_CurrentDrive_", "C");
                    PathBuf::from(p)
                });
                if field(7).is_some() {
                    out.warnings.push(format!("{name}: its SSH gateway is not imported: set a jump host"));
                }
                out.hosts.push(SshHost {
                    alias: if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") },
                    address: Some(address.to_string()),
                    port: field(2).and_then(|p| p.parse().ok()),
                    user: field(3).map(str::to_string),
                    identity_files: key.into_iter().collect(),
                    ..SshHost::default()
                });
            }
        }
    }
    out
}

/// SecureCRT's session files under `Config/Sessions` (folders kept in the names):
/// `S:"Hostname"=...`, `D:"[SSH2] Port"=00000016` (hex), a jump through another session.
pub fn securecrt(sessions: &Path) -> Parsed {
    let mut out = Parsed { hosts: Vec::new(), warnings: Vec::new() };
    let mut stack = vec![sessions.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = stack.pop() {
        for p in fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini")) {
                files.push(p);
            }
        }
    }
    files.sort();
    for path in files {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        if file == "__FolderData__.ini" || file.eq_ignore_ascii_case("Default.ini") {
            continue;
        }
        let Ok(body) = fs::read(&path) else { continue };
        let v: BTreeMap<String, String> = text(&body)
            .lines()
            .filter_map(|l| {
                let (k, val) = l.split_once('=')?;
                let (ty, k) = k.split_once(':')?;
                let k = k.trim_matches('"').to_string();
                match ty {
                    "S" => Some((k, val.to_string())),
                    "D" => Some((k, u32::from_str_radix(val, 16).ok()?.to_string())),
                    _ => None,
                }
            })
            .collect();
        let rel = path.strip_prefix(sessions).unwrap_or(&path).with_extension("");
        let name = rel.to_string_lossy().replace('\\', "/");
        let get = |k: &str| v.get(k).map(String::as_str).filter(|s| !s.is_empty());
        let Some(address) = get("Hostname") else { continue };
        if let Some(p) = get("Protocol Name").filter(|p| !p.starts_with("SSH")) {
            out.warnings.push(format!("{name}: {p}, not SSH: skipped"));
            continue;
        }
        // "C:\keys\id_ed25519::rawkey"; paths with SecureCRT's own ${variables} are left out.
        let key = get("Identity Filename V2")
            .map(|k| k.split("::").next().unwrap_or(k))
            .filter(|k| !k.is_empty() && !k.contains("${"))
            .map(PathBuf::from);
        let jump = get("Firewall Name").and_then(|f| f.strip_prefix("Session:")).map(str::to_string);
        if get("Firewall Name").is_some_and(|f| f != "None" && !f.starts_with("Session:")) {
            out.warnings.push(format!("{name}: its firewall (not a session as a jump host) is not imported"));
        }
        out.hosts.push(SshHost {
            alias: name,
            address: Some(address.to_string()),
            port: get("[SSH2] Port").and_then(|p| p.parse().ok()),
            user: get("Username").map(str::to_string),
            identity_files: key.into_iter().collect(),
            jump: jump.into_iter().collect(),
            ..SshHost::default()
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn putty_registry_export() {
        let reg = r#"Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions]

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Default%20Settings]
"HostName"=""

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\web%20prod]
"HostName"="deploy@web.example"
"PortNumber"=dword:00000837
"PublicKeyFile"="C:\\Users\\me\\keys\\web.ppk"
"PingIntervalSecs"=dword:0000001e
"PortForwardings"="L8080=localhost:80,4D1080,R127.0.0.1:2222=db:22"
"ProxyMethod"=dword:00000006
"ProxyHost"="bastion.example"
"ProxyPort"=dword:00000016
"ProxyUsername"="ops"

[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\router]
"HostName"="192.0.2.1"
"Protocol"="telnet"
"#;
        let p = putty_reg(reg);
        assert_eq!(p.hosts.len(), 1);
        let h = &p.hosts[0];
        assert_eq!(h.alias, "web prod");
        assert_eq!(
            (h.address.as_deref(), h.port, h.user.as_deref(), h.keepalive),
            (Some("web.example"), Some(2103), Some("deploy"), Some(30))
        );
        assert_eq!(h.identity_files, [PathBuf::from(r"C:\Users\me\keys\web.ppk")]);
        assert_eq!(h.jump, ["ops@bastion.example"]);
        let kinds: Vec<_> =
            h.forwards.iter().map(|f| (f.kind, f.bind_address.as_deref(), f.bind_port, f.target.clone())).collect();
        assert_eq!(
            kinds,
            [
                ("local", None, 8080, Some(("localhost".to_string(), 80))),
                ("dynamic", None, 1080, None),
                ("remote", Some("127.0.0.1"), 2222, Some(("db".to_string(), 22))),
            ]
        );
        assert_eq!(p.warnings, ["router: telnet, not SSH: skipped"]);
    }

    #[test]
    fn registry_export_is_utf16() {
        let s = "\u{feff}[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\a]\r\n\"HostName\"=\"h\"\r\n";
        let bytes: Vec<u8> = s.encode_utf16().skip(1).flat_map(u16::to_le_bytes).collect();
        let p = putty_reg(&text(&[[0xFF, 0xFE].as_slice(), &bytes].concat()));
        assert_eq!(p.hosts[0].address.as_deref(), Some("h"));
    }

    #[test]
    fn mobaxterm_bookmarks() {
        let ini = "[Misc]\nx=1\n[Bookmarks]\nSubRep=\nImgNum=42\nnas=#109#0%192.0.2.5%22%admin%%-1%-1%%%%%0%0%0%_ProfileDir_\\.ssh\\id_ed25519%%-1%0%0%0%%1080%%0%0%1#MobaFont%10#0# #-1\nrdp=#91#4%192.0.2.9%3389#MobaFont#0# #-1\n[Bookmarks_1]\nSubRep=Prod\\EU\nImgNum=41\nweb=#109#0%web.example%2222%%%-1%-1%gw.example%22%ops%%0%0%0%%%-1%0%0%0%%1080%%0%0%1#MobaFont#0# #-1\n";
        let p = mobaxterm(ini, Path::new("/home/me"));
        assert_eq!(p.hosts.len(), 2);
        assert_eq!(
            (p.hosts[0].alias.as_str(), p.hosts[0].user.as_deref(), p.hosts[0].port),
            ("nas", Some("admin"), Some(22))
        );
        assert_eq!(p.hosts[0].identity_files, [PathBuf::from("/home/me\\.ssh\\id_ed25519")]);
        assert_eq!(
            (p.hosts[1].alias.as_str(), p.hosts[1].address.as_deref(), p.hosts[1].port, p.hosts[1].user.as_deref()),
            ("Prod/EU/web", Some("web.example"), Some(2222), None)
        );
        assert_eq!(
            p.warnings,
            ["rdp: not an SSH session: skipped", "web: its SSH gateway is not imported: set a jump host"]
        );
    }

    #[test]
    fn securecrt_sessions() {
        let dir = std::env::temp_dir().join(format!("sb-securecrt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Prod")).unwrap();
        fs::write(dir.join("__FolderData__.ini"), "S:\"Folder List\"=Prod\n").unwrap();
        fs::write(dir.join("Default.ini"), "S:\"Hostname\"=\n").unwrap();
        fs::write(dir.join("jump.ini"), "S:\"Protocol Name\"=SSH2\nS:\"Hostname\"=bastion\nS:\"Username\"=ops\n")
            .unwrap();
        fs::write(
            dir.join("Prod").join("db.ini"),
            "S:\"Protocol Name\"=SSH2\r\nS:\"Hostname\"=198.51.100.4\r\nD:\"[SSH2] Port\"=00000016\r\nS:\"Username\"=postgres\r\nS:\"Identity Filename V2\"=/keys/db::rawkey\r\nS:\"Firewall Name\"=Session:jump\r\n",
        )
        .unwrap();
        fs::write(dir.join("switch.ini"), "S:\"Protocol Name\"=Telnet\nS:\"Hostname\"=192.0.2.2\n").unwrap();
        let p = securecrt(&dir);
        fs::remove_dir_all(&dir).unwrap();
        let names: Vec<_> = p.hosts.iter().map(|h| h.alias.as_str()).collect();
        assert_eq!(names, ["Prod/db", "jump"]);
        let db = &p.hosts[0];
        assert_eq!(
            (db.address.as_deref(), db.port, db.user.as_deref()),
            (Some("198.51.100.4"), Some(22), Some("postgres"))
        );
        assert_eq!(db.identity_files, [PathBuf::from("/keys/db")]);
        assert_eq!(db.jump, ["jump"]);
        assert_eq!(p.warnings, ["switch: Telnet, not SSH: skipped"]);
    }
}
