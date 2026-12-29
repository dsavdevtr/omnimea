//! `.sbvault`: one encrypted, mergeable file with all user data. Format: `docs/sbvault-format.md`.

mod crypto;
mod state;

pub use serde_json::Value;
pub use state::Hlc;

use crypto::{Key, hex, unhex};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use state::{Entry, State};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::{fmt, fs, io};
use zeroize::Zeroizing;

const VERSION: u32 = 1;
const MAX_FILE: usize = 256 << 20;
const MAX_ENTRIES: usize = 10_000;
const MAX_SLOTS: usize = 8;
/// Nesting depth of one field value (spec section 6).
const MAX_DEPTH: usize = 32;
/// Compact when there are more ops segments than this (an implementation choice, not format).
const COMPACT_AFTER: usize = 32;

/// Global allocator that wipes every block when it is freed, so what was decrypted (record values,
/// passwords, the JSON they came from, copies made by the app) does not stay readable in freed
/// memory after the vault is locked. A binary opts in:
/// `#[global_allocator] static WIPE: sbvault::WipeOnFree = sbvault::WipeOnFree;`
/// Not covered: memory still in use, memory of C libraries (the web view), swap.
pub struct WipeOnFree;

// SAFETY: every call goes to the system allocator with the same arguments; dealloc only writes
// zeros into the block it is about to free. realloc keeps the default (alloc, copy, dealloc), so
// a block that moves is wiped too.
unsafe impl std::alloc::GlobalAlloc for WipeOnFree {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        unsafe { std::alloc::System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        unsafe { std::alloc::System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        use zeroize::Zeroize;
        unsafe {
            std::slice::from_raw_parts_mut(ptr.cast::<std::mem::MaybeUninit<u8>>(), layout.size()).zeroize();
            std::alloc::System.dealloc(ptr, layout)
        }
    }
}

// The crate's own tests run under it, as a check that it allocates correctly.
#[cfg(test)]
#[global_allocator]
static WIPE: WipeOnFree = WipeOnFree;

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// Not a vault, damaged beyond reading, or a newer format version.
    Format(String),
    /// No slot opened with the given password / key file / recovery phrase.
    WrongSecret,
    KeyfileRequired,
    /// A copy of this vault that uses another data key (after a rekey).
    DifferentKey,
    /// A copy that got a new data key on another device (spec section 10): open it with the
    /// password (`Vault::rekeyed_copies`).
    Rekeyed,
    /// A copy sealed with a previous data key of this vault that has changes this vault lacks: not
    /// merged, since a revoked device may have written it (spec section 10).
    OldKey,
    /// The user said this very file is not theirs (`Vault::disown_rekeyed`, spec section 10).
    NotMine,
    /// Bad argument: unknown record, reserved field, weak parameters.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Format(m) => write!(f, "not a readable vault: {m}"),
            Error::WrongSecret => f.write_str("wrong password, key file or recovery phrase"),
            Error::KeyfileRequired => f.write_str("this vault needs its key file"),
            Error::DifferentKey => f.write_str(
                "the copy's manifest does not open with this vault's key (another data key or a damaged copy)",
            ),
            Error::Rekeyed => f.write_str(
                "the vault got a new data key on another device (or this copy was replaced): open it with the new password",
            ),
            Error::OldKey => f.write_str(
                "this copy was written with the vault's previous data key and has changes this vault lacks; it is \
                 not merged (a revoked device may have written it)",
            ),
            Error::NotMine => f.write_str("this file was marked as not yours, so it is not merged"),
            Error::Invalid(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn bad(m: impl Into<String>) -> Error {
    Error::Format(m.into())
}

/// Argon2id parameters of a key slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kdf {
    pub alg: String,
    pub v: u32,
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl Default for Kdf {
    /// Concept: 64 MiB and 3 passes, so a weak phone still opens the vault.
    fn default() -> Self {
        Kdf { alg: "argon2id".into(), v: 0x13, m_kib: 65536, t: 3, p: 1 }
    }
}

impl Kdf {
    /// For who wants guessing the password dearer still: 256 MiB (the most a reader accepts) and 4
    /// passes, over 5 times the default. Opening takes that much longer: seconds on a phone.
    pub fn strong() -> Self {
        Kdf { m_kib: 256 << 10, t: 4, ..Kdf::default() }
    }

    /// The work of one guess against the default's.
    pub fn relative_cost(&self) -> f64 {
        self.cost() as f64 / Kdf::default().cost() as f64
    }

    /// At least the work of `strong`.
    pub fn is_strong(&self) -> bool {
        self.cost() >= Kdf::strong().cost()
    }
}

/// Six random words of the BIP-39 list, 66 bits: a master password that can be remembered and is
/// out of reach of guessing.
pub fn passphrase() -> Zeroizing<String> {
    let entropy = Zeroizing::new(crypto::random::<16>());
    // 11 bits a word; the checksum is in the last of the 12, which is not used.
    let all = Zeroizing::new(bip39::Mnemonic::from_entropy(&entropy[..]).expect("16 bytes is valid").to_string());
    Zeroizing::new(all.split(' ').take(6).collect::<Vec<_>>().join("-"))
}

/// Key derivation work one open may spend, in KiB × passes (spec section 4): one slot at the
/// ceiling (256 MiB, 16 passes), or about 21 at the default. Slots past it are skipped.
const KDF_BUDGET: u64 = 1 << 22;

impl Kdf {
    /// Upper bounds stop a hostile header from exhausting memory (a phone dies at 2 GiB) or time.
    fn check_open(&self) -> Result<()> {
        let ok = self.alg == "argon2id" && self.v == 0x13 && self.m_kib <= 256 << 10 && self.t <= 16 && self.p <= 16;
        if ok { Ok(()) } else { Err(bad("unsupported or excessive key derivation parameters")) }
    }
    fn cost(&self) -> u64 {
        u64::from(self.m_kib) * u64::from(self.t)
    }
    fn check_create(&self) -> Result<()> {
        self.check_open()?;
        if cfg!(not(test)) && (self.m_kib < 19456 || self.t < 2) {
            return Err(Error::Invalid("key derivation parameters below m=19456 KiB, t=2".into()));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Slot {
    pub kind: String,
    #[serde(default)]
    pub keyfile: bool,
    /// Password and recovery slots only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<Kdf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<String>,
    /// Linked slots only: the vault whose data key opens this one (spec section 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub nonce: String,
    pub wrapped: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Header {
    pub format: String,
    pub version: u32,
    pub vault_id: String,
    pub rev: Hlc,
    pub slots: Vec<Slot>,
}

#[derive(Default, Serialize, Deserialize)]
struct Manifest {
    t: Hlc,
    writer: String,
    header: String,
    entries: BTreeMap<String, String>,
    counters: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceRecord {
    pub name: String,
    pub platform: String,
    pub t: Hlc,
    pub seen: BTreeMap<String, u64>,
}

/// The device that writes: its ID goes into HLC stamps and segment names.
#[derive(Clone, Debug)]
pub struct Device {
    id: u64,
    pub name: String,
    pub platform: String,
}

impl Device {
    pub fn new(name: &str) -> Device {
        Device { id: u64::from_be_bytes(crypto::random()), name: name.into(), platform: std::env::consts::OS.into() }
    }
    /// Restore a device from its saved 16-hex-digit ID.
    pub fn with_id(id: &str, name: &str) -> Result<Device> {
        let id = parse_device_id(id).ok_or_else(|| Error::Invalid(format!("bad device id {id:?}")))?;
        Ok(Device { id, ..Device::new(name) })
    }
    pub fn id(&self) -> String {
        format!("{:016x}", self.id)
    }
}

fn parse_device_id(s: &str) -> Option<u64> {
    (s.len() == 16 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| u64::from_str_radix(s, 16).ok())
        .flatten()
}

/// `ops/<device>-<seq>.bin` -> (device, seq).
fn parse_ops_name(name: &str) -> Option<(String, u64)> {
    let (dev, seq) = name.strip_prefix("ops/")?.strip_suffix(".bin")?.split_once('-')?;
    parse_device_id(dev)?;
    let canonical = seq.bytes().all(|c| c.is_ascii_digit()) && !seq.starts_with('0');
    let seq: u64 = seq.parse().ok().filter(|_| canonical)?;
    Some((dev.to_string(), seq))
}

fn known_name(name: &str) -> bool {
    matches!(name, "header.json" | "manifest.mac" | "snapshot.bin" | "devices.bin") || parse_ops_name(name).is_some()
}

fn aad(vault_id: &str, name: &str) -> Vec<u8> {
    format!("sbvault/1\n{vault_id}\n{name}").into_bytes()
}

pub enum Unlock<'a> {
    Password {
        password: &'a str,
        keyfile: Option<&'a [u8]>,
    },
    /// The 24 BIP-39 words.
    Recovery(&'a str),
    /// The data key itself, e.g. kept by the OS keyring for quick unlock (`Vault::data_key`).
    DataKey(&'a [u8; 32]),
    /// A vault linked to this one (`Vault::create_linked`), opened by its parent.
    Linked(&'a Vault),
}

pub struct Vault {
    header: Header,
    dek: Key,
    me: Device,
    state: State,
    /// Sealed snapshot.bin and ops/* exactly as they will be written back.
    sealed: BTreeMap<String, Vec<u8>>,
    /// Sealed entries we could not open: kept byte for byte, never compacted away.
    unreadable: BTreeSet<String>,
    /// Elements already stored in some entry of `sealed`.
    covered: HashSet<(String, String, Hlc, String)>,
    devices: BTreeMap<String, DeviceRecord>,
    counters: BTreeMap<String, u64>,
    /// Highest seq per device among segments merged into `state`.
    merged: BTreeMap<String, u64>,
    clock: Hlc,
    /// Hash of the file bytes last read or written, to notice outside changes on save.
    loaded: Option<[u8; 32]>,
    /// header.json is the one the manifest signed, or one this program wrote. A header changed
    /// outside the app (e.g. slots removed in transit) is never signed again by a save.
    header_verified: bool,
    warnings: Vec<String>,
    /// Copies seen that open with no key this vault knows: a new data key elsewhere (or a forgery),
    /// to try the password on.
    rekeyed: Vec<Vec<u8>>,
    /// Hashes of files the user disowned (`disown_rekeyed`).
    not_mine: Vec<[u8; 32]>,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn uuid_v4() -> String {
    let mut b: [u8; 16] = crypto::random();
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h = hex(&b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

fn recovery_entropy(phrase: &str) -> Result<Zeroizing<Vec<u8>>> {
    let m = bip39::Mnemonic::parse(phrase).map_err(|e| Error::Invalid(format!("recovery phrase: {e}")))?;
    let entropy = Zeroizing::new(m.to_entropy());
    if entropy.len() != 32 {
        return Err(Error::Invalid("recovery phrase must have 24 words".into()));
    }
    Ok(entropy)
}

/// Passwords enter the KDF in Unicode NFC, so "й" typed as one character or as "и" + breve (the
/// way some keyboards and macOS file dialogs send it) opens the same vault (spec section 4).
fn nfc(password: &str) -> Zeroizing<String> {
    use unicode_normalization::UnicodeNormalization;
    Zeroizing::new(password.nfc().collect())
}

fn nfd(password: &str) -> Zeroizing<String> {
    use unicode_normalization::UnicodeNormalization;
    Zeroizing::new(password.nfd().collect())
}

fn make_slot(kind: &str, input: &[u8], keyfile: Option<&[u8]>, kdf: &Kdf, vault_id: &str, dek: &Key) -> Result<Slot> {
    kdf.check_create()?;
    let salt: [u8; 16] = crypto::random();
    let secret = keyfile.map(|k| Zeroizing::new(crypto::hash(k)));
    let kek = crypto::kek(kdf.m_kib, kdf.t, kdf.p, &salt, input, secret.as_deref())
        .ok_or_else(|| Error::Invalid("invalid key derivation parameters".into()))?;
    let sealed = crypto::seal(&kek, &aad(vault_id, "slot"), &dek[..]);
    Ok(Slot {
        kind: kind.into(),
        keyfile: keyfile.is_some(),
        kdf: Some(kdf.clone()),
        salt: Some(hex(&salt)),
        parent: None,
        nonce: hex(&sealed[..24]),
        wrapped: hex(&sealed[24..]),
    })
}

fn linked_slot(parent: &Vault, vault_id: &str, dek: &Key) -> Slot {
    let sealed = crypto::seal(&link_key(&parent.dek, vault_id), &aad(vault_id, "slot"), &dek[..]);
    Slot {
        kind: "linked".into(),
        keyfile: false,
        kdf: None,
        salt: None,
        parent: Some(parent.header.vault_id.clone()),
        nonce: hex(&sealed[..24]),
        wrapped: hex(&sealed[24..]),
    }
}

/// KEK of a linked slot: BLAKE2b-256(parent data key || "sbvault/1 linked\n" || child vault_id).
fn link_key(parent_dek: &Key, child_id: &str) -> Key {
    let input = Zeroizing::new([&parent_dek[..], b"sbvault/1 linked\n", child_id.as_bytes()].concat());
    Zeroizing::new(crypto::hash(&input))
}

fn unwrap_slot(slot: &Slot, kek: &Key, vault_id: &str) -> Option<Key> {
    let (nonce, wrapped) = (unhex(&slot.nonce)?, unhex(&slot.wrapped)?);
    let dek = crypto::open(kek, &aad(vault_id, "slot"), &[nonce, wrapped].concat())?;
    <[u8; 32]>::try_from(&dek[..]).ok().map(Zeroizing::new)
}

/// Takes `cost` from what is left of the budget; false (nothing taken) if it does not fit.
fn spend(left: &mut u64, cost: u64) -> bool {
    let fits = cost <= *left;
    if fits {
        *left -= cost;
    }
    fits
}

/// None if the slot does not open, including malformed or excessive slots and slots past the
/// open's key derivation budget (skipped, spec section 4).
fn open_slot(slot: &Slot, input: &[u8], keyfile: Option<&[u8]>, vault_id: &str, left: &mut u64) -> Option<Key> {
    let kdf = slot.kdf.as_ref()?;
    kdf.check_open().ok()?;
    if !spend(left, kdf.cost()) {
        return None;
    }
    let salt = unhex(slot.salt.as_deref()?)?;
    let secret = keyfile.map(|k| Zeroizing::new(crypto::hash(k)));
    let kek = crypto::kek(kdf.m_kib, kdf.t, kdf.p, &salt, input, secret.as_deref())?;
    unwrap_slot(slot, &kek, vault_id)
}

fn unlock_dek(header: &Header, unlock: &Unlock) -> Result<Key> {
    if header.slots.len() > MAX_SLOTS {
        return Err(bad("too many key slots"));
    }
    if let Unlock::DataKey(key) = unlock {
        return Ok(Zeroizing::new(**key)); // checked against the manifest in `open`
    }
    let mut need_keyfile = false;
    let mut left = KDF_BUDGET;
    for slot in &header.slots {
        let dek = match (unlock, slot.kind.as_str()) {
            (Unlock::Password { password, keyfile }, "password") => {
                let keyfile = if slot.keyfile { *keyfile } else { None };
                if slot.keyfile && keyfile.is_none() {
                    need_keyfile = true;
                    continue;
                }
                // Then the bytes as typed and in NFD: slots made before passwords were normalized
                // (macOS sends NFD). Each other form costs one more KDF run, only for such letters.
                let normal = nfc(password);
                let decomposed = nfd(password);
                let mut tried: Vec<&str> = Vec::new();
                [normal.as_str(), password, decomposed.as_str()].into_iter().find_map(|p| {
                    if tried.contains(&p) {
                        return None;
                    }
                    tried.push(p);
                    open_slot(slot, p.as_bytes(), keyfile, &header.vault_id, &mut left)
                })
            }
            (Unlock::Recovery(phrase), "recovery") => {
                open_slot(slot, &recovery_entropy(phrase)?, None, &header.vault_id, &mut left)
            }
            // Then the parent's retired keys: a link made before its rekey (renewed in `open`).
            (Unlock::Linked(parent), "linked") if slot.parent.as_deref() == Some(parent.header.vault_id.as_str()) => {
                std::iter::once(parent.dek.clone())
                    .chain(parent.retired_keys())
                    .find_map(|k| unwrap_slot(slot, &link_key(&k, &header.vault_id), &header.vault_id))
            }
            _ => continue,
        };
        if let Some(dek) = dek {
            return Ok(dek);
        }
    }
    Err(if need_keyfile { Error::KeyfileRequired } else { Error::WrongSecret })
}

/// Read the ZIP container. Odd entries are skipped with a warning (spec section 2).
fn read_zip(bytes: &[u8], warnings: &mut Vec<String>) -> Result<BTreeMap<String, Vec<u8>>> {
    if bytes.len() > MAX_FILE {
        return Err(bad("file is larger than 256 MiB"));
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    if zip.len() > MAX_ENTRIES {
        return Err(bad("too many entries"));
    }
    let mut files = BTreeMap::new();
    // Entries may overlap in a crafted ZIP, so bound what we hold, not just the file size.
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut file = match zip.by_index(i) {
            Ok(f) => f,
            Err(e) => {
                warnings.push(format!("entry #{i} skipped: {e}"));
                continue;
            }
        };
        let name = file.name().map(|n| n.into_owned()).unwrap_or_default();
        if !known_name(&name) || file.compression() != zip::CompressionMethod::Stored || files.contains_key(&name) {
            warnings.push(format!("entry {name:?} skipped: unknown, compressed or repeated"));
            continue;
        }
        let mut data = Vec::new();
        if let Err(e) = (&mut file).take(MAX_FILE as u64 - total + 1).read_to_end(&mut data) {
            warnings.push(format!("entry {name:?} skipped: {e}"));
            continue;
        }
        total += data.len() as u64;
        if total > MAX_FILE as u64 {
            return Err(bad("entries add up to more than 256 MiB"));
        }
        files.insert(name, data);
    }
    Ok(files)
}

fn parse_header(files: &BTreeMap<String, Vec<u8>>) -> Result<Header> {
    let raw = files.get("header.json").ok_or_else(|| bad("no header.json"))?;
    let h: Header = serde_json::from_slice(raw).map_err(|e| bad(format!("header.json: {e}")))?;
    if h.format != "sbvault" {
        return Err(bad("not an sbvault file"));
    }
    // Lowercase UUID: it also names files and keyring entries, so nothing else may pass.
    let id = h.vault_id.as_bytes();
    let uuid_like = id.len() == 36
        && id.iter().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { matches!(c, b'0'..=b'9' | b'a'..=b'f') }
        });
    if !uuid_like {
        return Err(bad("vault_id is not a lowercase UUID"));
    }
    if h.version != VERSION {
        return Err(bad(format!("format version {} is not supported by this program (it reads {VERSION})", h.version)));
    }
    Ok(h)
}

/// Header and entry names, without a password (for `sbvault info`).
pub fn inspect(bytes: &[u8]) -> Result<(Header, Vec<String>)> {
    let files = read_zip(bytes, &mut Vec::new())?;
    Ok((parse_header(&files)?, files.into_keys().collect()))
}

/// Read a vault file, refusing oversized files before loading them.
fn read_file(path: &Path) -> Result<Vec<u8>> {
    if fs::metadata(path)?.len() > MAX_FILE as u64 {
        return Err(bad("file is larger than 256 MiB"));
    }
    Ok(fs::read(path)?)
}

fn write_zip(files: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .last_modified_time(zip::DateTime::default());
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        w.start_file(*name, opts).map_err(io::Error::other)?;
        w.write_all(data)?;
    }
    Ok(w.finish().map_err(io::Error::other)?.into_inner())
}

/// Temp file (random name, mode 0600) in the same folder, fsync, rename over the target, fsync
/// the folder. Used for vault files and other small state files.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // Keep a symlinked vault (e.g. into a sync folder) a symlink.
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp-{}", hex(&crypto::random::<6>())));
    let result = (|| {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, &path)?;
        #[cfg(unix)]
        fs::File::open(dir)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

impl Vault {
    fn new(header: Header, dek: Key, me: Device) -> Vault {
        Vault {
            header,
            dek,
            me,
            state: State::default(),
            sealed: BTreeMap::new(),
            unreadable: BTreeSet::new(),
            covered: HashSet::new(),
            devices: BTreeMap::new(),
            counters: BTreeMap::new(),
            merged: BTreeMap::new(),
            clock: Hlc::default(),
            loaded: None,
            header_verified: true,
            warnings: Vec::new(),
            rekeyed: Vec::new(),
            not_mine: Vec::new(),
        }
    }

    /// New vault with a password slot and a recovery slot. Returns the 24-word recovery phrase.
    pub fn create(password: &str, keyfile: Option<&[u8]>, kdf: &Kdf, me: Device) -> Result<(Vault, Zeroizing<String>)> {
        let dek = Zeroizing::new(crypto::random::<32>());
        let entropy = Zeroizing::new(crypto::random::<32>());
        let phrase =
            Zeroizing::new(bip39::Mnemonic::from_entropy(&entropy[..]).expect("32 bytes is valid").to_string());
        let vault_id = uuid_v4();
        let slots = vec![
            make_slot("password", nfc(password).as_bytes(), keyfile, kdf, &vault_id, &dek)?,
            make_slot("recovery", &entropy[..], None, kdf, &vault_id, &dek)?,
        ];
        let header = Header { format: "sbvault".into(), version: VERSION, vault_id, rev: Hlc::default(), slots };
        let mut v = Vault::new(header, dek, me);
        v.header.rev = v.tick();
        Ok((v, phrase))
    }

    pub fn open(bytes: &[u8], unlock: Unlock, me: Device) -> Result<Vault> {
        let mut warnings = Vec::new();
        let files = read_zip(bytes, &mut warnings)?;
        let header = parse_header(&files)?;
        let dek = unlock_dek(&header, &unlock)?;
        if matches!(unlock, Unlock::DataKey(_)) {
            // No slot vouched for this key: the manifest must open with it and sign this very
            // header, or a header stripped of its slots could be opened and then signed by a save.
            let aad = aad(&header.vault_id, "manifest.mac");
            let manifest = files.get("manifest.mac").and_then(|m| crypto::open(&dek, &aad, m));
            let manifest: Option<Manifest> = manifest.and_then(|p| serde_json::from_slice(&crypto::inflate(&p)?).ok());
            let header_hash = files.get("header.json").map(|h| hex(&crypto::hash(h)));
            if manifest.is_none_or(|m| Some(m.header) != header_hash) {
                return Err(Error::WrongSecret);
            }
        }
        let mut v = Vault::new(header, dek, me);
        v.warnings = warnings;
        v.absorb(files, None)?;
        v.loaded = Some(crypto::hash(bytes));
        if let Unlock::Linked(parent) = unlock {
            let id = v.header.vault_id.clone();
            let current = v.header.slots.iter().any(|s| unwrap_slot(s, &link_key(&parent.dek, &id), &id).is_some());
            if !current {
                v.relink(parent);
            }
        }
        Ok(v)
    }

    /// Point this linked vault at `parent`'s current data key (after the parent's rekey). Save afterwards.
    pub fn relink(&mut self, parent: &Vault) {
        self.header.slots = vec![linked_slot(parent, &self.header.vault_id, &self.dek)];
        self.header.rev = self.tick();
        self.header_verified = true;
    }

    /// New vault for this device's own records, opened by `parent` (`Unlock::Linked`), with no
    /// password of its own. It is never synced; if `parent` ever gets a new data key, the link
    /// must be renewed with the old one (spec section 4).
    pub fn create_linked(parent: &Vault, me: Device) -> Vault {
        let dek = Zeroizing::new(crypto::random::<32>());
        let vault_id = uuid_v4();
        let slot = linked_slot(parent, &vault_id, &dek);
        let header =
            Header { format: "sbvault".into(), version: VERSION, vault_id, rev: Hlc::default(), slots: vec![slot] };
        let mut v = Vault::new(header, dek, me);
        v.header.rev = v.tick();
        v
    }

    /// The data key, for quick unlock (`Unlock::DataKey`). Whoever holds it can read the vault
    /// on any device: keep it only in the OS keyring.
    pub fn data_key(&self) -> Zeroizing<[u8; 32]> {
        self.dek.clone()
    }

    pub fn open_file(path: &Path, unlock: Unlock, me: Device) -> Result<Vault> {
        Vault::open(&read_file(path)?, unlock, me)
    }

    /// Merge another copy of this vault, e.g. a "conflicted copy" from a cloud client.
    pub fn merge_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.merge(bytes, false)
    }

    /// Merge a file only this device wrote and never shared (its own replica): sealed with a
    /// retired data key, it still merges whole (spec section 10).
    pub fn merge_own(&mut self, bytes: &[u8]) -> Result<()> {
        self.merge(bytes, true)
    }

    fn merge(&mut self, bytes: &[u8], own: bool) -> Result<()> {
        let mut warnings = Vec::new();
        let files = read_zip(bytes, &mut warnings)?;
        let header = parse_header(&files)?;
        if header.vault_id != self.header.vault_id {
            return Err(Error::Invalid("that file is a different vault".into()));
        }
        if !own && self.not_mine.contains(&crypto::hash(bytes)) {
            return Err(Error::NotMine);
        }
        // Once a copy with a new key was seen, other copies under this one are not taken any more:
        // a revoked device may have written them. This device's own files still merge; further
        // copies with unknown keys are kept too (the first one may be forged). A copy a known key
        // opens that adds nothing counts as merged, the main file too, which is written on
        // (spec section 10): a new key on one copy must not stop the main file being written.
        if !self.rekeyed.is_empty() && !own {
            let mut keys = std::iter::once(self.dek.clone()).chain(self.retired_keys());
            let Some(copy) = keys.find_map(|k| Vault::open(bytes, Unlock::DataKey(&k), self.me.clone()).ok()) else {
                self.keep_rekeyed(bytes);
                return Err(Error::Rekeyed);
            };
            let mut with = self.state.clone();
            copy.state.entries().for_each(|e| with.insert(e));
            return if with == self.state { Ok(()) } else { Err(Error::Rekeyed) };
        }
        match self.absorb(files, Some(header)) {
            Err(Error::DifferentKey) => return self.merge_retired(bytes, own),
            r => r?,
        }
        self.warnings.extend(warnings.into_iter().map(|w| format!("copy: {w}")));
        Ok(())
    }

    /// A copy sealed with an older data key of this vault (spec section 10). Merged whole only
    /// when it is this device's own; otherwise only if it adds nothing, since a revoked device may
    /// have written it. A copy no known key opens is kept to try the password on.
    fn merge_retired(&mut self, bytes: &[u8], own: bool) -> Result<()> {
        for key in self.retired_keys() {
            let Ok(old) = Vault::open(bytes, Unlock::DataKey(&key), self.me.clone()) else { continue };
            if !own {
                let mut with = self.state.clone();
                old.state.entries().for_each(|e| with.insert(e));
                return if with == self.state { Ok(()) } else { Err(Error::OldKey) };
            }
            for e in old.state.entries() {
                self.clock = self.clock.max(e.t);
                self.state.insert(e);
            }
            for (d, s) in &old.counters {
                max_into(&mut self.counters, d, *s);
            }
            return Ok(());
        }
        self.keep_rekeyed(bytes);
        Err(Error::Rekeyed)
    }

    /// Not trusted (the header is not authenticated without the key): only kept, a few at most.
    fn keep_rekeyed(&mut self, bytes: &[u8]) {
        if !self.rekeyed.iter().any(|b| b == bytes) {
            if self.rekeyed.len() == MAX_REKEYED {
                self.rekeyed.remove(0);
            }
            self.rekeyed.push(bytes.to_vec());
        }
    }

    /// Copies seen that got a new data key on another device (or forged ones): open the one the
    /// password opens, `keep_key_of` this vault, then merge this vault's own files into it (`merge_own`).
    pub fn rekeyed_copies(&self) -> &[Vec<u8>] {
        &self.rekeyed
    }

    /// "Not mine": the user changed the key nowhere, so the copies kept in `rekeyed_copies` are
    /// forged. They are forgotten and these very bytes are never taken again; merging and `rekey`
    /// go on as before. Returns the hashes to keep on this device (`set_not_mine` at the next open).
    pub fn disown_rekeyed(&mut self) -> &[[u8; 32]] {
        for bytes in std::mem::take(&mut self.rekeyed) {
            self.not_mine.push(crypto::hash(&bytes));
        }
        let extra = self.not_mine.len().saturating_sub(MAX_REKEYED);
        self.not_mine.drain(..extra);
        &self.not_mine
    }

    /// Files the user disowned earlier on this device, by hash (`disown_rekeyed`).
    pub fn set_not_mine(&mut self, hashes: Vec<[u8; 32]>) {
        self.not_mine = hashes;
    }

    /// Keep `other`'s data key as a retired key of this vault: after opening a copy rekeyed
    /// elsewhere, this device's own files sealed with its key (local vault, replica) still open,
    /// even if both devices changed the key at once.
    pub fn keep_key_of(&mut self, other: &Vault) -> Result<()> {
        if other.header.vault_id != self.header.vault_id
            || other.dek[..] == self.dek[..]
            || self.retired_keys().iter().any(|k| k[..] == other.dek[..])
        {
            return Ok(());
        }
        self.add("retired_key", vec![("key".into(), Value::String(hex(&other.dek[..])))])?;
        Ok(())
    }

    /// Data keys this vault had before (records `retired_key`, spec section 10).
    fn retired_keys(&self) -> Vec<Key> {
        let records = self.state.records();
        records
            .values()
            .filter(|r| r.get("kind").and_then(Value::as_str) == Some("retired_key"))
            .filter_map(|r| <[u8; 32]>::try_from(unhex(r.get("key")?.as_str()?)?).ok().map(Zeroizing::new))
            .collect()
    }

    /// A new data key, to revoke the devices that had the old one (a lost phone): new password and
    /// recovery slots, everything sealed again under the new key, the old key kept in the state
    /// for the user's other devices, the `revoke`d devices dropped from the registry. Returns
    /// the new recovery phrase. Save afterwards (spec section 10).
    pub fn rekey(
        &mut self,
        password: &str,
        keyfile: Option<&[u8]>,
        kdf: &Kdf,
        revoke: &[String],
    ) -> Result<Zeroizing<String>> {
        if !self.unreadable.is_empty() {
            return Err(Error::Invalid(
                "some parts of the vault cannot be read by this version (newer or damaged) and could not be sealed \
                 again; update the app or restore them first"
                    .into(),
            ));
        }
        if revoke.contains(&self.me.id()) {
            return Err(Error::Invalid("this device cannot revoke itself".into()));
        }
        let dek = Zeroizing::new(crypto::random::<32>());
        let entropy = Zeroizing::new(crypto::random::<32>());
        let phrase =
            Zeroizing::new(bip39::Mnemonic::from_entropy(&entropy[..]).expect("32 bytes is valid").to_string());
        let slots = vec![
            make_slot("password", nfc(password).as_bytes(), keyfile, kdf, &self.header.vault_id, &dek)?,
            make_slot("recovery", &entropy[..], None, kdf, &self.header.vault_id, &dek)?,
        ];
        let old = std::mem::replace(&mut self.dek, dek);
        self.add("retired_key", vec![("key".into(), Value::String(hex(&old[..])))])?;
        self.header.slots = slots;
        self.header.rev = self.tick();
        self.header_verified = true;
        let all: Vec<Entry> = self.state.entries().collect();
        let snapshot = self.seal_entry("snapshot.bin", &all)?;
        self.sealed = BTreeMap::from([("snapshot.bin".to_string(), snapshot)]);
        self.covered = all.iter().map(cover_key).collect();
        for d in revoke {
            self.devices.remove(d);
        }
        self.rekeyed.clear();
        Ok(phrase)
    }

    pub fn merge_file(&mut self, path: &Path) -> Result<()> {
        self.merge_bytes(&read_file(path)?)
    }

    fn open_entry<T: DeserializeOwned>(&self, name: &str, data: &[u8]) -> Option<T> {
        let plain = crypto::open(&self.dek, &aad(&self.header.vault_id, name), data)?;
        serde_json::from_slice(&crypto::inflate(&plain)?).ok()
    }

    /// Refuses data a reader would reject (spec section 2), instead of writing an unreadable file.
    fn seal_entry<T: Serialize>(&self, name: &str, value: &T) -> Result<Vec<u8>> {
        let json = Zeroizing::new(serde_json::to_vec(value).expect("plain data serializes"));
        if json.len() > crypto::MAX_PLAIN {
            return Err(Error::Invalid(format!("{name} would exceed 64 MiB; the vault is too large")));
        }
        Ok(crypto::seal(&self.dek, &aad(&self.header.vault_id, name), &crypto::deflate(&json)))
    }

    /// Fold a file's entries into this vault. `copy` is the header of a merged copy, None on open.
    fn absorb(&mut self, files: BTreeMap<String, Vec<u8>>, copy: Option<Header>) -> Result<()> {
        let manifest: Option<Manifest> = files.get("manifest.mac").and_then(|d| self.open_entry("manifest.mac", d));
        // A copy is merged only if its manifest proves it was written with our data key; checked
        // before anything changes, so a failed merge leaves the vault as it was.
        if copy.is_some() && manifest.is_none() {
            return Err(Error::DifferentKey);
        }
        let tag = if copy.is_some() { "copy: " } else { "" };
        let mut warn = Vec::new();
        let listed = |name: &str| manifest.as_ref().is_some_and(|m| m.entries.contains_key(name));
        let header_ok = match &manifest {
            None if copy.is_none() => {
                self.header_verified = false;
                warn.push("manifest missing or unreadable: archive contents not verified".to_string());
                false
            }
            None => {
                warn.push("manifest missing or unreadable: archive contents not verified".to_string());
                false
            }
            Some(m) => {
                let header_ok = files.get("header.json").is_some_and(|h| hex(&crypto::hash(h)) == m.header);
                if copy.is_none() {
                    self.header_verified = header_ok;
                }
                if !header_ok {
                    warn.push("header.json was changed outside the app".into());
                }
                for (name, h) in &m.entries {
                    match files.get(name) {
                        None => warn.push(format!("{name} is missing (file truncated or not fully synced)")),
                        Some(d) if hex(&crypto::hash(d)) != *h => {
                            warn.push(format!("{name} does not match the manifest"))
                        }
                        _ => {}
                    }
                }
                // An old manifest put next to newer entries would otherwise hide dropped segments.
                for name in files.keys().filter(|n| !matches!(n.as_str(), "header.json" | "manifest.mac")) {
                    if !m.entries.contains_key(name) {
                        warn.push(format!("{name} is not in the manifest (file put together from different versions)"));
                    }
                }
                for (d, s) in &m.counters {
                    max_into(&mut self.counters, d, *s);
                }
                self.clock = self.clock.max(m.t);
                header_ok
            }
        };
        for (name, data) in &files {
            match name.as_str() {
                "header.json" | "manifest.mac" => {}
                "devices.bin" => match self.open_entry::<BTreeMap<String, DeviceRecord>>(name, data) {
                    Some(devices) => {
                        for (id, rec) in devices {
                            self.clock = self.clock.max(rec.t);
                            if self.devices.get(&id).is_none_or(|old| old.t < rec.t) {
                                self.devices.insert(id, rec);
                            }
                        }
                    }
                    None => warn.push("devices.bin is damaged; the device list will be rebuilt".into()),
                },
                _ if self.sealed.get(name) == Some(data) => {}
                _ => match self.open_entry::<Vec<Entry>>(name, data) {
                    Some(entries) => {
                        // A different entry under a name we already hold: merge it, re-store its elements in our segment.
                        let keep = !self.sealed.contains_key(name);
                        for e in entries.into_iter().filter(Entry::is_valid) {
                            self.clock = self.clock.max(e.t);
                            if keep {
                                self.covered.insert(cover_key(&e));
                            }
                            self.state.insert(e);
                        }
                        if let Some((d, s)) = parse_ops_name(name) {
                            max_into(&mut self.merged, &d, s);
                            max_into(&mut self.counters, &d, s);
                        }
                        if keep {
                            self.sealed.insert(name.clone(), data.clone());
                        }
                    }
                    // Keep bytes we cannot read only if a verified manifest vouches for the name;
                    // otherwise anyone could pad the file with junk that is never cleaned up.
                    None if listed(name) => {
                        warn.push(format!("{name} is damaged or unreadable by this version; kept as is"));
                        if !self.sealed.contains_key(name) {
                            self.unreadable.insert(name.clone());
                            self.sealed.insert(name.clone(), data.clone());
                        }
                    }
                    None => warn.push(format!("{name} is damaged or sealed with another key; dropped")),
                },
            }
        }
        if let Some(h) = copy.filter(|h| header_ok && h.rev > self.header.rev) {
            self.header = h; // e.g. the password was changed on another device
        }
        self.warnings.extend(warn.into_iter().map(|w| format!("{tag}{w}")));
        Ok(())
    }

    fn tick(&mut self) -> Hlc {
        self.clock = Hlc::next(self.clock, self.me.id, now_ms());
        self.clock
    }

    fn put(&mut self, id: &str, field: &str, value: Value) {
        let t = self.tick();
        self.state.insert(Entry { r: id.into(), f: field.into(), t, v: value });
    }

    fn check_field(field: &str, value: &Value) -> Result<()> {
        if field.is_empty() || field.len() > 128 || field == "deleted" {
            return Err(Error::Invalid(format!("bad field name {field:?} (use delete to remove a record)")));
        }
        if depth(value) > MAX_DEPTH {
            return Err(Error::Invalid(format!("{field}: value nested deeper than {MAX_DEPTH} levels")));
        }
        Ok(())
    }

    /// New record of `kind` (host, group, key, ...). Returns its id.
    pub fn add(&mut self, kind: &str, fields: Vec<(String, Value)>) -> Result<String> {
        for (f, v) in &fields {
            Self::check_field(f, v)?;
        }
        let id = uuid_v4();
        self.put(&id, "kind", Value::String(kind.into()));
        for (f, v) in fields {
            self.put(&id, &f, v);
        }
        Ok(id)
    }

    pub fn set(&mut self, id: &str, field: &str, value: Value) -> Result<()> {
        Self::check_field(field, &value)?;
        self.check_changeable(id)?;
        self.put(id, field, value);
        Ok(())
    }

    /// Final: the record and its field history are dropped everywhere after merge.
    pub fn delete(&mut self, id: &str) -> Result<()> {
        self.check_changeable(id)?;
        self.put(id, "deleted", Value::Bool(true));
        Ok(())
    }

    /// A live record that is not a `retired_key`: other devices need those to follow a rekey.
    fn check_changeable(&self, id: &str) -> Result<()> {
        if !self.state.is_live(id) {
            return Err(Error::Invalid(format!("no record {id}")));
        }
        if self.state.current(id, "kind").and_then(Value::as_str) == Some("retired_key") {
            return Err(Error::Invalid("a retired data key is kept for the vault's other devices".into()));
        }
        Ok(())
    }

    pub fn records(&self) -> BTreeMap<String, BTreeMap<String, Value>> {
        self.state.records()
    }

    /// Current and previous values of a field, newest first.
    pub fn history(&self, id: &str, field: &str) -> &[(Hlc, Value)] {
        self.state.history(id, field)
    }

    /// Replace the password slot(s). Data is not re-encrypted.
    pub fn set_password(&mut self, password: &str, keyfile: Option<&[u8]>, kdf: &Kdf) -> Result<()> {
        // A header edited outside the app is signed again here with its other slots: one without
        // the recovery slot would silently leave the vault with no recovery phrase.
        if !self.header_verified && !self.header.slots.iter().any(|s| s.kind == "recovery") {
            return Err(Error::Invalid(
                "the file's header was changed outside Omnimea and lost its recovery phrase: \
                 give the vault a new key and phrase instead (rekey)"
                    .into(),
            ));
        }
        let slot = make_slot("password", nfc(password).as_bytes(), keyfile, kdf, &self.header.vault_id, &self.dek)?;
        self.header.slots.retain(|s| s.kind != "password");
        self.header.slots.insert(0, slot);
        self.header.rev = self.tick();
        self.header_verified = true;
        Ok(())
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn devices(&self) -> &BTreeMap<String, DeviceRecord> {
        &self.devices
    }

    /// Problems found while reading: damaged or missing entries, edited header, etc.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Highest segment number per device in this file's history (spec section 7).
    pub fn counters(&self) -> &BTreeMap<String, u64> {
        &self.counters
    }

    /// Compare with counters this device remembers. Returns devices whose history is missing
    /// here, i.e. the file is an older copy (rollback). Adopts only this device's own counter, so
    /// it never reuses a segment number and the file never claims history it does not hold.
    pub fn check_rollback(&mut self, known: &BTreeMap<String, u64>) -> Vec<String> {
        let behind =
            known.iter().filter(|(d, s)| self.counters.get(*d).is_none_or(|c| c < s)).map(|(d, _)| d.clone()).collect();
        let me = self.me.id();
        if let Some(s) = known.get(&me) {
            max_into(&mut self.counters, &me, *s);
        }
        behind
    }

    /// Serialize: new segment with unsaved changes, compaction, device record, manifest.
    pub fn to_bytes(&mut self) -> Result<Vec<u8>> {
        if !self.header_verified {
            return Err(Error::Invalid(
                "header.json was changed outside the app; not saving over it. Restore the file from another \
                 copy, or set a new password (passwd) to write a fresh header"
                    .into(),
            ));
        }
        let me = self.me.id();
        let pending: Vec<Entry> = self.state.entries().filter(|e| !self.covered.contains(&cover_key(e))).collect();
        if !pending.is_empty() {
            let seq = self.counters.get(&me).copied().unwrap_or(0) + 1;
            let name = format!("ops/{me}-{seq}.bin");
            let sealed = self.seal_entry(&name, &pending)?;
            self.covered.extend(pending.iter().map(cover_key));
            self.sealed.insert(name, sealed);
            self.counters.insert(me.clone(), seq);
            self.merged.insert(me.clone(), seq);
        }
        if !self.sealed.contains_key("snapshot.bin") {
            let empty = self.seal_entry("snapshot.bin", &Vec::<Entry>::new())?;
            self.sealed.insert("snapshot.bin".into(), empty);
        }

        let mut seen = self.devices.get(&me).map(|d| d.seen.clone()).unwrap_or_default();
        for (d, s) in &self.merged {
            max_into(&mut seen, d, *s);
        }
        let t = self.tick();
        self.devices.insert(
            me.clone(),
            DeviceRecord { name: self.me.name.clone(), platform: self.me.platform.clone(), t, seen },
        );
        self.compact()?;

        let header = serde_json::to_vec_pretty(&self.header).expect("header serializes");
        let devices = self.seal_entry("devices.bin", &self.devices)?;
        let mut entries: BTreeMap<String, String> =
            self.sealed.iter().map(|(n, d)| (n.clone(), hex(&crypto::hash(d)))).collect();
        entries.insert("devices.bin".into(), hex(&crypto::hash(&devices)));
        let manifest =
            Manifest { t, writer: me, header: hex(&crypto::hash(&header)), entries, counters: self.counters.clone() };
        let manifest = self.seal_entry("manifest.mac", &manifest)?;

        let mut files: Vec<(&str, &[u8])> = vec![("header.json", &header)];
        let mut rest: Vec<(&str, &[u8])> = vec![("devices.bin", &devices), ("manifest.mac", &manifest)];
        rest.extend(self.sealed.iter().map(|(n, d)| (n.as_str(), d.as_slice())));
        rest.sort_by_key(|(n, _)| *n);
        files.extend(rest);
        let size: usize = files.iter().map(|(_, d)| d.len()).sum();
        if files.len() > MAX_ENTRIES || size > MAX_FILE {
            return Err(Error::Invalid("the vault would exceed the format's size limits".into()));
        }
        write_zip(&files)
    }

    /// Fold segments every known device has merged into a new snapshot (spec section 9).
    fn compact(&mut self) -> Result<()> {
        let segments: Vec<(String, String, u64)> =
            self.sealed.keys().filter_map(|n| parse_ops_name(n).map(|(d, s)| (n.clone(), d, s))).collect();
        // A damaged snapshot is kept as is rather than overwritten.
        if segments.len() <= COMPACT_AFTER || self.unreadable.contains("snapshot.bin") {
            return Ok(());
        }
        let drop: Vec<String> = segments
            .into_iter()
            .filter(|(n, d, s)| {
                !self.unreadable.contains(n) && self.devices.values().all(|dev| dev.seen.get(d).is_some_and(|x| x >= s))
            })
            .map(|(n, _, _)| n)
            .collect();
        if drop.is_empty() {
            return Ok(());
        }
        let all: Vec<Entry> = self.state.entries().collect();
        let snapshot = self.seal_entry("snapshot.bin", &all)?;
        self.sealed.insert("snapshot.bin".into(), snapshot);
        for n in drop {
            self.sealed.remove(&n);
        }
        self.covered = all.iter().map(cover_key).collect();
        Ok(())
    }

    /// Whether `file` (the bytes of a copy of this vault, None if there is none) lacks anything
    /// this vault holds: an element of the state, or the current header. Device bookkeeping
    /// (devices.bin, the manifest) does not count, so devices that only read never rewrite the
    /// file and do not start each other's cloud clients in a loop.
    pub fn needs_write(&self, file: Option<&[u8]>) -> bool {
        let Some(files) = file.and_then(|b| read_zip(b, &mut Vec::new()).ok()) else { return true };
        // By revision, not bytes: versions that serialize the header differently must not keep
        // rewriting each other's files.
        let header: Option<Header> = files.get("header.json").and_then(|h| serde_json::from_slice(h).ok());
        if header.is_none_or(|h| h.rev != self.header.rev) {
            return true;
        }
        // Entries this version cannot read (e.g. from a newer one) must stay in the file too.
        if self.unreadable.iter().any(|n| files.get(n) != self.sealed.get(n)) {
            return true;
        }
        let mut have = HashSet::new();
        for (name, data) in &files {
            if name == "snapshot.bin" || parse_ops_name(name).is_some() {
                for e in self.open_entry::<Vec<Entry>>(name, data).into_iter().flatten() {
                    have.insert(cover_key(&e));
                }
            }
        }
        self.state.entries().any(|e| !have.contains(&cover_key(&e)))
    }

    /// Write atomically. If the file changed on disk since it was read, merge it first;
    /// if it cannot be merged with this key, nothing is written. Programs on this computer save
    /// one at a time (`lock_file`); other computers' writes come back as copies and merge.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        let _lock = lock_file(path)?;
        match read_file(path) {
            Ok(disk) if Some(crypto::hash(&disk)) != self.loaded => self.merge_bytes(&disk)?,
            Ok(_) => {}
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let bytes = self.to_bytes()?;
        write_atomic(path, &bytes)?;
        self.loaded = Some(crypto::hash(&bytes));
        Ok(())
    }
}

/// Copies with an unknown data key kept to try the password on (`Vault::rekeyed_copies`).
const MAX_REKEYED: usize = 8;

/// How long a save waits for another program saving the same file.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Held while a vault file is read, merged and written, so two programs (the app and the CLI)
/// cannot both read the old file and the later rename drop the other's new segment. The lock file
/// is in a folder of this user only (another user could hold a lock in a shared /tmp), named by
/// the vault's path, so nothing extra appears in a synced folder. Where no lock file can be made
/// (a phone's app sandbox has one writer anyway), the save goes ahead unlocked.
fn lock_file(path: &Path) -> Result<Option<fs::File>> {
    let full = fs::canonicalize(path).or_else(|_| {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        Ok::<_, io::Error>(fs::canonicalize(dir)?.join(path.file_name().unwrap_or_default()))
    })?;
    let Some(base) = lock_dir() else { return Ok(None) };
    let name = format!("sbvault-{}.lock", &hex(&crypto::hash(full.as_os_str().as_encoded_bytes()))[..32]);
    let mut opts = fs::OpenOptions::new();
    opts.create(true).truncate(false).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let Ok(file) = opts.open(base.join(name)) else { return Ok(None) };
    let start = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < LOCK_WAIT => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(Error::Invalid("another program is saving this vault; try again".into()));
            }
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

/// This user's own folder for lock files: Windows and macOS give each user their own temp folder;
/// on Linux and other Unix it is the runtime folder, else ~/.cache (/tmp is shared).
fn lock_dir() -> Option<std::path::PathBuf> {
    if cfg!(any(windows, target_os = "macos")) {
        return Some(std::env::temp_dir());
    }
    let var = |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let dir = var("XDG_RUNTIME_DIR").or_else(|| var("XDG_CACHE_HOME")).or_else(|| Some(var("HOME")?.join(".cache")))?;
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn cover_key(e: &Entry) -> (String, String, Hlc, String) {
    (e.r.clone(), e.f.clone(), e.t, e.v.to_string())
}

fn depth(v: &Value) -> usize {
    match v {
        Value::Array(a) => 1 + a.iter().map(depth).max().unwrap_or(0),
        Value::Object(o) => 1 + o.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// An app's PIN lock, not part of the file format: while the app is locked it keeps the data key
/// sealed under a key from a short PIN, in memory only. Argon2id at the vault's default cost; a
/// PIN is still guessable offline by whoever reads the process memory, so it is a screen lock: the
/// app must limit the tries and never write the sealed key to disk.
pub mod pin {
    use super::crypto;
    use zeroize::Zeroizing;

    const AAD: &[u8] = b"sbvault pin lock\0";

    pub fn salt() -> [u8; 16] {
        crypto::random()
    }

    pub fn key(pin: &str, salt: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
        let k = super::Kdf::default();
        crypto::kek(k.m_kib, k.t, k.p, salt, pin.as_bytes(), None)
    }

    /// The data key of vault `vault_id`, sealed under the PIN's key.
    pub fn seal(key: &[u8; 32], vault_id: &str, data_key: &[u8; 32]) -> Vec<u8> {
        crypto::seal(key, &[AAD, vault_id.as_bytes()].concat(), data_key)
    }

    /// None: another PIN, another vault, or modified.
    pub fn open(key: &[u8; 32], vault_id: &str, sealed: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
        let plain = crypto::open(key, &[AAD, vault_id.as_bytes()].concat(), sealed)?;
        Some(Zeroizing::new(plain.as_slice().try_into().ok()?))
    }
}

fn max_into(map: &mut BTreeMap<String, u64>, key: &str, value: u64) {
    let slot = map.entry(key.to_string()).or_insert(0);
    *slot = (*slot).max(value);
}

#[cfg(test)]
mod tests;
