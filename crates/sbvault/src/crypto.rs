//! Thin wrappers over ready-made primitives (spec sections 3–4). No crypto of our own here.

use argon2::{Algorithm, Argon2, Params, Version};
use blake2::{Blake2b256, Digest};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

pub type Key = Zeroizing<[u8; 32]>;

const NONCE: usize = 24;
const TAG: usize = 16;
/// Decompressed JSON of one entry, spec section 2.
pub const MAX_PLAIN: usize = 64 << 20;

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    // Without OS randomness there is no safe way to continue.
    getrandom::fill(&mut b).expect("OS random generator unavailable");
    b
}

pub fn hash(data: &[u8]) -> [u8; 32] {
    Blake2b256::digest(data).into()
}

/// `nonce || ciphertext || tag`, XChaCha20-Poly1305 with a fresh random nonce.
pub fn seal(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; NONCE] = random();
    let ct = XChaCha20Poly1305::new(key.into())
        .encrypt(&XNonce::from(nonce), Payload { msg: plain, aad })
        .expect("encryption of in-memory data cannot fail");
    [&nonce[..], &ct].concat()
}

/// None if the data is too short, was sealed with another key/AAD, or was modified.
pub fn open(key: &[u8; 32], aad: &[u8], data: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if data.len() < NONCE + TAG {
        return None;
    }
    let (nonce, ct) = data.split_at(NONCE);
    let nonce = XNonce::try_from(nonce).ok()?;
    XChaCha20Poly1305::new(key.into()).decrypt(&nonce, Payload { msg: ct, aad }).ok().map(Zeroizing::new)
}

/// Argon2id KEK; the key file hash goes in as Argon2's secret K (spec section 4).
pub fn kek(m_kib: u32, t: u32, p: u32, salt: &[u8], input: &[u8], secret: Option<&[u8; 32]>) -> Option<Key> {
    let params = Params::new(m_kib, t, p, Some(32)).ok()?;
    let argon = match secret {
        Some(s) => Argon2::new_with_secret(s, Algorithm::Argon2id, Version::V0x13, params).ok()?,
        None => Argon2::new(Algorithm::Argon2id, Version::V0x13, params),
    };
    let mut out = Zeroizing::new([0u8; 32]);
    argon.hash_password_into(input, salt, &mut out[..]).ok()?;
    Some(out)
}

pub fn deflate(data: &[u8]) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(miniz_oxide::deflate::compress_to_vec(data, 6))
}

pub fn inflate(data: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_PLAIN).ok().map(Zeroizing::new)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    // from_str_radix alone would accept a leading '+'.
    if !s.len().is_multiple_of(2) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_roundtrip_and_tamper() {
        let key = random::<32>();
        let sealed = seal(&key, b"aad", b"hello");
        assert_eq!(&open(&key, b"aad", &sealed).unwrap()[..], b"hello");
        assert!(open(&key, b"other aad", &sealed).is_none());
        assert!(open(&random::<32>(), b"aad", &sealed).is_none());
        let mut bad = sealed.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(open(&key, b"aad", &bad).is_none());
        assert!(open(&key, b"aad", &sealed[..10]).is_none());
    }

    #[test]
    fn kek_depends_on_secret() {
        let a = kek(8, 1, 1, b"saltsalt", b"pw", None).unwrap();
        let b = kek(8, 1, 1, b"saltsalt", b"pw", Some(&[1; 32])).unwrap();
        assert_ne!(a[..], b[..]);
        assert_eq!(a[..], kek(8, 1, 1, b"saltsalt", b"pw", None).unwrap()[..]);
    }

    #[test]
    fn hex_roundtrip_and_strict() {
        assert_eq!(unhex(&hex(&[0, 1, 0xab, 0xff])).unwrap(), vec![0, 1, 0xab, 0xff]);
        assert!(unhex("+f").is_none());
        assert!(unhex("abc").is_none());
    }

    #[test]
    fn inflate_rejects_garbage() {
        assert_eq!(&inflate(&deflate(b"data")).unwrap()[..], b"data");
        assert!(inflate(&[0xff; 16]).is_none());
    }
}
