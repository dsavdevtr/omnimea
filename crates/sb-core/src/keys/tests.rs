use super::*;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// PuTTY fixture from the ssh-key crate's tests (passphrase "123").
const PPK: &str = include_str!("putty_ed25519_enc.ppk");

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("sb-keys-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn have_ssh_keygen() -> bool {
    let ok = Command::new("ssh-keygen").arg("-?").output().is_ok();
    if !ok {
        eprintln!("ssh-keygen not found: interop test skipped");
    }
    ok
}

fn keygen(args: &[&str]) -> String {
    let o = Command::new("ssh-keygen").args(args).output().unwrap();
    assert!(o.status.success(), "ssh-keygen {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

fn first_two(line: &str) -> String {
    line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

#[test]
fn generate_every_type_and_read_back() {
    for (kind, bits, alg) in [
        ("ed25519", None, "ssh-ed25519"),
        ("ecdsa", None, "ecdsa-sha2-nistp256"),
        ("ecdsa", Some(384), "ecdsa-sha2-nistp384"),
        ("ecdsa", Some(521), "ecdsa-sha2-nistp521"),
        ("rsa", Some(2048), "ssh-rsa"),
    ] {
        let (text, info) = generate(kind, bits, "me@laptop", None).unwrap();
        assert_eq!(info.algorithm, alg);
        assert!(info.fingerprint.starts_with("SHA256:") && info.public.ends_with(" me@laptop"));
        assert_eq!(import(&text, None).unwrap().1, info);
    }
    let (text, info) = generate("ed25519", None, "c", Some("secret")).unwrap();
    assert!(info.encrypted && import(&text, None).unwrap().1.encrypted);
    assert!(generate("rsa", Some(1024), "c", None).is_err());
    assert!(generate("dsa", None, "c", None).is_err());
}

#[test]
fn keys_from_ssh_keygen_are_read() {
    if !have_ssh_keygen() {
        return;
    }
    let dir = tmp("from-keygen");
    for (t, bits, pass) in [("ed25519", "256", ""), ("ecdsa", "384", "pass phrase"), ("rsa", "2048", "")] {
        let f = dir.join(format!("{t}-{bits}"));
        let f = f.to_str().unwrap();
        keygen(&["-q", "-t", t, "-b", bits, "-N", pass, "-C", "made-by-ssh-keygen", "-f", f]);
        let (text, info) = import(&fs::read_to_string(f).unwrap(), None).unwrap();
        assert_eq!(text.as_str(), fs::read_to_string(f).unwrap()); // kept byte for byte
        // The comment of an encrypted key sits in the encrypted part, so compare type and key only.
        assert_eq!(first_two(&info.public), first_two(&fs::read_to_string(format!("{f}.pub")).unwrap()));
        let listed = keygen(&["-l", "-f", &format!("{f}.pub")]);
        assert_eq!(listed.split_whitespace().nth(1), Some(info.fingerprint.as_str()));
        assert_eq!(info.encrypted, !pass.is_empty());
    }
    let pem = dir.join("pem");
    keygen(&["-q", "-m", "PEM", "-t", "rsa", "-b", "2048", "-N", "", "-f", pem.to_str().unwrap()]);
    let (converted, pem_info) = import(&fs::read_to_string(&pem).unwrap(), None).unwrap();
    assert!(converted.contains("BEGIN OPENSSH PRIVATE KEY"));
    assert_eq!(first_two(&pem_info.public), first_two(&fs::read_to_string(format!("{}.pub", pem.display())).unwrap()));

    let pkcs8 = dir.join("pkcs8");
    keygen(&["-q", "-m", "PKCS8", "-t", "rsa", "-b", "2048", "-N", "", "-f", pkcs8.to_str().unwrap()]);
    let (p8_text, p8_info) = import(&fs::read_to_string(&pkcs8).unwrap(), None).unwrap();
    assert!(p8_text.contains("BEGIN OPENSSH PRIVATE KEY"));
    assert_eq!(first_two(&p8_info.public), first_two(&fs::read_to_string(format!("{}.pub", pkcs8.display())).unwrap()));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn openssh_reads_our_keys() {
    if !have_ssh_keygen() {
        return;
    }
    let dir = tmp("to-openssh");
    let write = |name: &str, text: &str| -> String {
        let p: &Path = &dir.join(name);
        fs::write(p, text).unwrap();
        // OpenSSH refuses a private key others can read (Unix permissions).
        #[cfg(unix)]
        fs::set_permissions(p, fs::Permissions::from_mode(0o600)).unwrap();
        p.to_str().unwrap().to_string()
    };
    for (kind, bits, pass) in [("ed25519", None, "pw 1"), ("ecdsa", Some(521), ""), ("rsa", Some(2048), "pw 2")] {
        let (text, info) = generate(kind, bits, "ours", (!pass.is_empty()).then_some(pass)).unwrap();
        let f = write(kind, &text);
        // ssh-keygen -y must parse (and decrypt) the private key to print its public half.
        let public = keygen(&["-y", "-P", pass, "-f", &f]);
        assert_eq!(first_two(&public), first_two(&info.public), "{kind}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn putty_keys_are_converted() {
    assert!(needs_passphrase(PPK));
    assert!(import(PPK, None).is_err());
    assert!(import(PPK, Some("wrong")).is_err());
    let (text, info) = import(PPK, Some("123")).unwrap();
    assert_eq!(info.algorithm, "ssh-ed25519");
    assert!(info.encrypted && text.contains("BEGIN OPENSSH PRIVATE KEY"));
    // Re-encrypted with the same passphrase.
    let key = PrivateKey::from_openssh(text.as_str()).unwrap();
    assert!(key.decrypt("123").is_ok() && key.decrypt("nope").is_err());
}

#[test]
fn handles_public_keys_nul_bytes_and_collapsed_newlines() {
    let (raw, expected) = generate("ed25519", None, "phone", None).unwrap();

    // Public key pasted by mistake: clear error message, never cryptic NUL-byte PEM error.
    let err = import(&expected.public, None).unwrap_err();
    assert!(err.contains("public key"), "got: {err}");
    assert!(!err.contains("NUL byte"), "got: {err}");

    // UTF-16LE-like NUL bytes + BOM + CRLF in imported key still succeed.
    let mut with_nuls = String::from("\u{FEFF}");
    for ch in raw.chars() {
        with_nuls.push(ch);
        with_nuls.push('\0');
    }
    let (_, info_nuls) = import(&with_nuls, None).unwrap();
    assert_eq!(info_nuls.fingerprint, expected.fingerprint);

    // Mobile clipboard collapsing newlines into spaces is automatically repaired.
    let collapsed = raw.replace('\n', " ");
    let (repaired, info_col) = import(&collapsed, None).unwrap();
    assert!(repaired.contains("-----BEGIN OPENSSH PRIVATE KEY-----\n"));
    assert_eq!(info_col.fingerprint, expected.fingerprint);
}
