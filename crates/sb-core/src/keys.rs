//! SSH keys for `key` records (docs/records.md): generate, read OpenSSH, PEM/PKCS#8 and PuTTY files.

use ssh_key::rand_core::UnwrapErr;
use ssh_key::{Algorithm, EcdsaCurve, HashAlg, LineEnding, PrivateKey};
use zeroize::Zeroizing;

/// What the UI and CLI show about a key; the key itself stays in the record.
#[derive(Debug, PartialEq)]
pub struct KeyInfo {
    /// `ssh-ed25519`, `ecdsa-sha2-nistp256`, `ssh-rsa`, ...
    pub algorithm: String,
    /// `SHA256:...`, as `ssh-keygen -l` prints it.
    pub fingerprint: String,
    /// One line for authorized_keys: `type base64 comment`.
    pub public: String,
    pub encrypted: bool,
}

fn info(key: &PrivateKey) -> Result<KeyInfo, String> {
    Ok(KeyInfo {
        algorithm: key.algorithm().as_str().to_string(),
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
        public: key.public_key().to_openssh().map_err(|e| e.to_string())?,
        encrypted: key.is_encrypted(),
    })
}

/// New key in OpenSSH format. `kind`: `ed25519`, `ecdsa` (bits 256/384/521) or `rsa` (bits ≥ 2048,
/// default 3072 like ssh-keygen). With a passphrase the file is encrypted as ssh-keygen does it.
pub fn generate(
    kind: &str,
    bits: Option<usize>,
    comment: &str,
    passphrase: Option<&str>,
) -> Result<(Zeroizing<String>, KeyInfo), String> {
    let mut rng = UnwrapErr(getrandom::SysRng);
    let mut key = match (kind, bits) {
        ("ed25519", None) => PrivateKey::random(&mut rng, Algorithm::Ed25519),
        ("ecdsa", None | Some(256)) => PrivateKey::random(&mut rng, Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 }),
        ("ecdsa", Some(384)) => PrivateKey::random(&mut rng, Algorithm::Ecdsa { curve: EcdsaCurve::NistP384 }),
        ("ecdsa", Some(521)) => PrivateKey::random(&mut rng, Algorithm::Ecdsa { curve: EcdsaCurve::NistP521 }),
        ("rsa", bits) if bits.is_none_or(|b| (2048..=16384).contains(&b)) => {
            ssh_key::private::RsaKeypair::random(&mut rng, bits.unwrap_or(3072)).map(PrivateKey::from)
        }
        _ => return Err(format!("unsupported key type {kind} {}", bits.map_or(String::new(), |b| b.to_string()))),
    }
    .map_err(|e| e.to_string())?;
    key.set_comment(comment);
    if let Some(p) = passphrase {
        key = key.encrypt(&mut rng, p).map_err(|e| e.to_string())?;
    }
    let text = key.to_openssh(LineEnding::LF).map_err(|e| e.to_string())?;
    Ok((text, info(&key)?))
}

/// Clean up common clipboard / mobile / Windows file artifacts (BOM, UTF-16 NUL bytes,
/// zero-width spaces, non-breaking spaces, CRLF) without corrupting valid keys.
fn normalize_input(raw: &str) -> Zeroizing<String> {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\u{FEFF}' | '\0' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}' => {}
            '\u{00A0}' => out.push(' '),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    Zeroizing::new(out.trim().to_string())
}

/// Detect when the user accidentally pasted a public key (`.pub`) instead of a private key.
pub fn looks_like_public_key(text: &str) -> bool {
    let trimmed = text.trim_start();
    const PUB_PREFIXES: &[&str] = &[
        "ssh-ed25519 ",
        "ssh-rsa ",
        "ssh-dss ",
        "ecdsa-sha2-nistp256 ",
        "ecdsa-sha2-nistp384 ",
        "ecdsa-sha2-nistp521 ",
        "sk-ssh-ed25519@openssh.com ",
        "sk-ecdsa-sha2-nistp256@openssh.com ",
        "-----BEGIN PUBLIC KEY-----",
        "-----BEGIN RSA PUBLIC KEY-----",
        "-----BEGIN EC PUBLIC KEY-----",
        "---- BEGIN SSH2 PUBLIC KEY ----",
    ];
    PUB_PREFIXES.iter().any(|p| trimmed.starts_with(p))
}

/// Re-wrap a PEM block whose newlines were collapsed into spaces (common on mobile clipboards) or
/// that had leading indentation / missing trailing newline.
fn repair_pem(text: &str) -> Option<Zeroizing<String>> {
    let begin_idx = text.find("-----BEGIN ")?;
    let rest = &text[begin_idx..];
    let begin_end = rest.find("-----").and_then(|_| {
        let after = &rest[11..];
        after.find("-----").map(|i| 11 + i + 5)
    })?;
    let header = &rest[..begin_end];
    let label = header.strip_prefix("-----BEGIN ")?.strip_suffix("-----")?;
    let footer = format!("-----END {label}-----");
    let end_idx = rest[begin_end..].find(&footer)?;
    let middle = rest[begin_end..begin_end + end_idx].trim();

    // Preserve legacy PEM header lines (e.g. `Proc-Type: 4,ENCRYPTED`, `DEK-Info: ...`).
    let mut meta_lines = Vec::new();
    let mut b64 = String::new();
    for line in middle.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if l.contains(':') {
            meta_lines.push(l.to_string());
        } else {
            for ch in l.chars() {
                if !ch.is_whitespace() {
                    b64.push(ch);
                }
            }
        }
    }
    if b64.is_empty() {
        return None;
    }

    let mut out = String::with_capacity(text.len() + 64);
    out.push_str(header);
    out.push('\n');
    if !meta_lines.is_empty() {
        for m in meta_lines {
            out.push_str(&m);
            out.push('\n');
        }
        out.push('\n');
    }
    for chunk in b64.as_bytes().chunks(70) {
        out.push_str(std::str::from_utf8(chunk).ok()?);
        out.push('\n');
    }
    out.push_str(&footer);
    out.push('\n');
    Some(Zeroizing::new(out))
}

/// PuTTY files say `Encryption: none` when they need no passphrase to read.
pub fn needs_passphrase(text: &str) -> bool {
    let t = text.trim_start_matches(['\u{FEFF}', '\0', ' ', '\t', '\r', '\n']);
    t.starts_with("PuTTY-User-Key-File-") && !t.lines().any(|l| l.trim() == "Encryption: none")
}

/// Read a private key file. OpenSSH keys are kept byte for byte when valid (an encrypted one stays
/// encrypted; its public part is readable without the passphrase). PuTTY `.ppk`, traditional PEM
/// (`RSA PRIVATE KEY`, `EC PRIVATE KEY`) and PKCS#8 (`PRIVATE KEY`, `ENCRYPTED PRIVATE KEY`) keys
/// are decoded and converted to OpenSSH format (re-encrypted if a passphrase was supplied).
pub fn import(text: &str, passphrase: Option<&str>) -> Result<(Zeroizing<String>, KeyInfo), String> {
    let cleaned = normalize_input(text);
    if cleaned.is_empty() {
        return Err("private key is empty".into());
    }
    if looks_like_public_key(&cleaned) {
        return Err("this is a public key (.pub), not a private key; paste or pick the private key file \
             (starts with -----BEGIN OPENSSH PRIVATE KEY-----, -----BEGIN RSA PRIVATE KEY-----, \
             -----BEGIN PRIVATE KEY-----, or PuTTY-User-Key-File-)"
            .into());
    }

    // 1. PuTTY .ppk
    if cleaned.starts_with("PuTTY-User-Key-File-") {
        let key =
            PrivateKey::from_ppk(&cleaned, passphrase.map(str::to_string)).map_err(|e| format!("PuTTY key: {e}"))?;
        let key = match passphrase.filter(|p| !p.is_empty() && needs_passphrase(&cleaned)) {
            Some(p) => key.encrypt(&mut UnwrapErr(getrandom::SysRng), p).map_err(|e| e.to_string())?,
            None => key,
        };
        return Ok((key.to_openssh(LineEnding::LF).map_err(|e| e.to_string())?, info(&key)?));
    }

    // 2. OpenSSH private key (keep original bytes when valid, or repair whitespace/wrapping).
    if cleaned.contains("-----BEGIN OPENSSH PRIVATE KEY-----") {
        if let Ok(key) = PrivateKey::from_openssh(text) {
            return Ok((Zeroizing::new(text.to_string()), info(&key)?));
        }
        if let Ok(key) = PrivateKey::from_openssh(cleaned.as_str()) {
            return Ok((cleaned, info(&key)?));
        }
        if let Some(repaired) = repair_pem(&cleaned)
            && let Ok(key) = PrivateKey::from_openssh(repaired.as_str())
        {
            return Ok((repaired, info(&key)?));
        }
        let err = PrivateKey::from_openssh(cleaned.as_str()).unwrap_err();
        return Err(format!("invalid OpenSSH private key: {err}"));
    }

    // 3. Traditional PEM / PKCS#1 / SEC1 / PKCS#8 (`BEGIN RSA PRIVATE KEY`, `BEGIN EC PRIVATE KEY`,
    //    `BEGIN PRIVATE KEY`, `BEGIN ENCRYPTED PRIVATE KEY`): convert via russh into OpenSSH format.
    if cleaned.contains("-----BEGIN ") {
        let pem = repair_pem(&cleaned).unwrap_or_else(|| cleaned.clone());
        let pass = passphrase.filter(|p| !p.is_empty());
        let key = russh::keys::decode_secret_key(&pem, pass).map_err(|e| {
            let msg = e.to_string();
            if msg.to_ascii_lowercase().contains("password") || pem.contains("ENCRYPTED") {
                "encrypted PEM/PKCS#8 key: enter the correct passphrase".to_string()
            } else {
                format!("could not read PEM/PKCS#8 private key: {msg}")
            }
        })?;
        let was_encrypted = pem.contains("ENCRYPTED");
        let key = match pass.filter(|_| was_encrypted) {
            Some(p) => key.encrypt(&mut UnwrapErr(getrandom::SysRng), p).map_err(|e| e.to_string())?,
            None => key,
        };
        return Ok((key.to_openssh(LineEnding::LF).map_err(|e| e.to_string())?, info(&key)?));
    }

    Err("not a recognized private key; expected OpenSSH (-----BEGIN OPENSSH PRIVATE KEY-----), \
         PEM/PKCS#8 (-----BEGIN RSA/EC/PRIVATE KEY-----), or PuTTY (.ppk)"
        .into())
}

/// The `.pub` file's first line if it belongs to this key (it keeps the comment), else the derived line.
pub fn public_line(pub_file: Option<&str>, info: &KeyInfo) -> String {
    let blob = |l: &str| l.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
    pub_file
        .and_then(|t| t.lines().next())
        .map(str::trim)
        .filter(|l| blob(l) == blob(&info.public) && !l.chars().any(char::is_control))
        .map_or_else(|| info.public.clone(), str::to_string)
}

#[cfg(test)]
mod tests;
