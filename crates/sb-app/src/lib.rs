//! The application layer between the interface and the core: one open vault, views of its
//! records for the screens, and what the screens send back. Every Tauri command is one call here,
//! so all of it is tested without a window.
//!
//! Secrets go in, never out: views say whether a password or key is set, but never carry it
//! (the interface keeps secrets no longer than input needs).

pub mod connlog;
pub mod runtime;
pub use runtime::{
    AgentKind, Counts, EntryView, FilesOpened, PaneCapture, Runtime, SearchView, TermEvent, TextFile, TmuxPane,
    TreeCopied, TunnelStatus, list_local, local_mkdir, local_remove, local_rename,
};
pub use sb_core::acp::{AcpAgentInfo, AcpEvent, AcpPermissionOption, AcpSavedSession};
pub use sb_core::detect::{AgentState, ExplainReport, StateSource};
pub use sb_core::git::{
    DiffFile, GitCheckpoint, GitDiffResult, GitRepoInfo, HandoffReq, SpawnSessionReq, WorktreeInfo,
};
pub use sb_core::quick::{QuickRun, QuickRunReq};
pub use sb_core::tmux::{AgentProbe, ModelOption, UsageMetrics};

use sb_core::device::{self, DeviceState};
use sb_core::remote::{self, Remote};
use sb_core::webdav::WebDav;
use sb_core::{clients, keys, model, password, ssh_config, sync};
use sbvault::{Device, Kdf, Unlock, Value, Vault};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use zeroize::Zeroizing;

#[derive(Debug)]
pub enum Error {
    Vault(sbvault::Error),
    /// No vault is open.
    Locked,
    /// Bad input from the interface.
    Invalid(String),
    /// Connecting, host keys, SFTP, tunnels.
    Ssh(sb_core::ssh::Error),
    /// Not text in the encoding asked for (the editor then offers another).
    NotText(String),
    /// A WebDAV server's certificate that nothing vouches for; the user may trust it. `changed`:
    /// another certificate was trusted for it (a replaced certificate, or someone in between).
    CertUnknown {
        host: String,
        fingerprint: String,
        changed: bool,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Vault(e) => write!(f, "{e}"),
            Error::Locked => f.write_str("the vault is locked"),
            Error::Invalid(m) => f.write_str(m),
            Error::Ssh(e) => write!(f, "{e}"),
            Error::NotText(m) => f.write_str(m),
            Error::CertUnknown { host, changed: false, .. } => {
                write!(f, "WebDAV: the certificate of {host} is not trusted")
            }
            Error::CertUnknown { host, changed: true, .. } => {
                write!(f, "WebDAV: {host} shows another certificate than the one trusted")
            }
        }
    }
}

/// One pass with this device's WebDAV copy, if it has one; its result goes to the sync view.
/// The app's lock is taken only to merge, never across the network: a slow or hanging server
/// does not hold up the window, the terminals or locking.
pub fn sync_webdav(app: &Mutex<App>) {
    let Ok(Some(d)) = runtime::lock(app).webdav_settings() else { return };
    let r = match dav(&d.url, &d.user, &d.password, d.cert.as_deref(), d.region.as_deref()) {
        Err(e) => Err((e.to_string(), None)),
        Ok(dav) => sync_remote(app, &dav).map_err(|e| (e.to_string(), dav.refused_cert())),
    };
    // A pass that began before a certificate was trusted does not bring its refusal back.
    let mut a = runtime::lock(app);
    if a.webdav_settings().ok().flatten().is_some_and(|now| now.cert == d.cert) {
        a.last_remote = Some(r);
    }
}

/// One pass with a remote copy: written or not.
fn sync_remote(app: &Mutex<App>, remote: &dyn Remote) -> std::result::Result<bool, sbvault::Error> {
    let r = remote::sync_with(remote, |got| match runtime::lock(app).open.as_mut() {
        Some(o) => remote::step(&mut o.vault, got),
        None => Err(sbvault::Error::Invalid("the vault was locked during sync".into())),
    });
    r.map(|r| r.wrote)
}

/// One pass with this device's file of another app (a phone: the window reaches it, `remote`).
pub fn sync_document(app: &Mutex<App>, remote: &dyn Remote) {
    let r = sync_remote(app, remote).map_err(|e| e.to_string());
    runtime::lock(app).last_document = Some(r);
}

/// The folder's copies, the WebDAV one, then what that brought goes to the folder.
pub fn sync_all(app: &Mutex<App>) -> Result<SyncView> {
    runtime::lock(app).persist()?;
    sync_webdav(app);
    let mut view = runtime::lock(app).sync_without_keyring()?;
    let vault_id = runtime::lock(app).open_vault_id();
    view.quick_unlock = vault_id.and_then(|id| device::quick_unlock::is_on(&id).ok());
    Ok(view)
}

/// Fast local sync/security view: never waits on network WebDAV/SFTP and never holds `Mutex<App>`
/// across the OS keyring / Android BiometricManager call.
pub fn sync_status(app: &Mutex<App>) -> Result<SyncView> {
    let (mut view, vault_id) = {
        let a = runtime::lock(app);
        (a.sync_view_without_keyring()?, a.open_vault_id())
    };
    view.quick_unlock = vault_id.and_then(|id| device::quick_unlock::is_on(&id).ok());
    Ok(view)
}

/// Toggle quick unlock (fingerprint / OS keyring) WITHOUT holding `Mutex<App>` across the prompt!
pub fn set_quick_unlock_unlocked(app: &Mutex<App>, on: bool) -> Result<()> {
    let (vault_id, data_key) = {
        let a = runtime::lock(app);
        let o = a.open.as_ref().ok_or(Error::Locked)?;
        (o.vault.header().vault_id.clone(), o.vault.data_key())
    };
    if on {
        device::quick_unlock::enable_key(&vault_id, &data_key)?;
    } else {
        device::quick_unlock::disable(&vault_id)?;
    }
    Ok(())
}

/// Open a vault via OS keyring / Android fingerprint WITHOUT holding `Mutex<App>` across the prompt!
pub fn unlock_quick_unlocked(app: &Mutex<App>, path: &Path) -> Result<Option<Opened>> {
    let bytes = std::fs::read(path)?;
    let (header, _) = sbvault::inspect(&bytes)?;
    let dev = runtime::lock(app).device.clone();
    match device::quick_unlock::open(&bytes, &header.vault_id, dev)? {
        Some(vault) => runtime::lock(app).opened(path, vault).map(Some),
        None => {
            let stale = device::quick_unlock::is_on(&header.vault_id).unwrap_or(false);
            runtime::lock(app).quick_stale = stale;
            Ok(None)
        }
    }
}

/// Check if quick unlock is enabled for `path` without holding `Mutex<App>`.
pub fn quick_unlock_on_unlocked(path: &Path) -> bool {
    let read = std::fs::read(path).ok();
    let header = read.as_deref().and_then(|b| sbvault::inspect(b).ok());
    header.is_some_and(|(h, _)| device::quick_unlock::is_on(&h.vault_id).unwrap_or(false))
}

/// Move the app's data folder (device identity, this device's records, replicas) from `old` to
/// `new` after a rename of the app, and repoint the recent files inside it. Only when `old` holds a
/// device and `new` does not; true if it moved.
pub fn move_data_dir(old: &Path, new: &Path) -> bool {
    if !old.join("device.json").is_file() || new.join("device.json").exists() {
        return false;
    }
    // While `old` could not be moved (busy) the app ran from it, but Tauri still wrote its own files
    // (window state) into `new`: fold them back first, so the rename can go.
    if new.exists() && !fold_into(new, old) {
        return false;
    }
    if std::fs::rename(old, new).is_err() {
        return false;
    }
    let file = new.join("device.json");
    if let Ok(mut state) = DeviceState::load(&file) {
        let (from, to) = (old.display().to_string(), new.display().to_string());
        for p in &mut state.recent {
            if let Some(rest) = p.strip_prefix(&from) {
                *p = format!("{to}{rest}");
            }
        }
        let _ = state.save(&file);
    }
    true
}

/// Move everything in `from` into `to`, a file over an older one of the same name, and remove the
/// emptied `from`. False, with nothing lost, if anything stays behind.
fn fold_into(from: &Path, to: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(from) else { return false };
    for e in entries.flatten() {
        let dest = to.join(e.file_name());
        if dest.is_dir() || std::fs::rename(e.path(), &dest).is_err() {
            return false;
        }
    }
    std::fs::remove_dir(from).is_ok()
}

/// A new device opens its vault from WebDAV: downloaded without holding the app's lock, kept in
/// this app's folder (`vaults/`), the WebDAV settings in the local vault; `sync_all` follows.
pub fn open_webdav(app: &Mutex<App>, input: WebDavInput, password: &str, keyfile: Option<&[u8]>) -> Result<Opened> {
    let dav = dav(&input.url, &input.user, &input.password, input.cert.as_deref(), input.region.as_deref())?;
    let changed = input.cert.is_some();
    open_copy(app, &dav, password, keyfile, |a| a.set_webdav(Some(input))).map_err(|e| match dav.refused_cert() {
        Some(fingerprint) => Error::CertUnknown { host: dav.host().to_string(), fingerprint, changed },
        None => e,
    })
}

/// A new device opens its vault from a file another app keeps (a phone: Nextcloud, Syncthing).
pub fn open_document(
    app: &Mutex<App>,
    remote: &dyn Remote,
    input: DocumentInput,
    password: &str,
    keyfile: Option<&[u8]>,
) -> Result<Opened> {
    open_copy(app, remote, password, keyfile, |a| a.set_document(Some(input)))
}

/// Opening from a remote copy: downloaded without holding the app's lock, kept in this app's
/// folder (`vaults/`); `remember` saves where it came from (failing, the vault is locked again).
fn open_copy(
    app: &Mutex<App>,
    remote: &dyn Remote,
    password: &str,
    keyfile: Option<&[u8]>,
    remember: impl FnOnce(&mut App) -> Result<()>,
) -> Result<Opened> {
    let (bytes, _) = remote.get()?.ok_or_else(|| invalid("there is no vault file at that address"))?;
    let mut a = runtime::lock(app);
    let vault = Vault::open(&bytes, Unlock::Password { password, keyfile }, a.device.clone())?;
    let id: String = vault.header().vault_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let path = a.dir.join("vaults").join(format!("{id}.omnimea"));
    if !path.exists() {
        std::fs::create_dir_all(path.parent().expect("has a parent"))?;
        sbvault::write_atomic(&path, &bytes)?;
    }
    let opened = a.opened(&path, vault)?;
    // Not left open half set up: the user is still on the open screen.
    if let Err(e) = remember(&mut a) {
        a.close();
        return Err(e);
    }
    a.password_entered();
    Ok(opened)
}

impl std::error::Error for Error {}

/// What the interface gets (Tauri commands return this error as is):
/// `{code, message, host?, fingerprint?}`; the code picks the reaction, the message is shown.
impl Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use sb_core::ssh::Error as E;
        use serde::ser::SerializeMap;
        let (code, key) = match self {
            Error::Locked => ("locked", None),
            Error::Invalid(_) => ("invalid", None),
            Error::NotText(_) => ("not_text", None),
            Error::CertUnknown { host, fingerprint, changed: false } => ("cert_unknown", Some((host, fingerprint))),
            Error::CertUnknown { host, fingerprint, changed: true } => ("cert_changed", Some((host, fingerprint))),
            Error::Vault(sbvault::Error::WrongSecret) => ("wrong_secret", None),
            Error::Vault(sbvault::Error::KeyfileRequired) => ("keyfile_required", None),
            Error::Vault(sbvault::Error::Rekeyed) => ("rekeyed", None),
            Error::Vault(_) => ("vault", None),
            Error::Ssh(E::HostKeyUnknown { host, fingerprint }) => ("host_key_unknown", Some((host, fingerprint))),
            Error::Ssh(E::HostKeyChanged { host, fingerprint }) => ("host_key_changed", Some((host, fingerprint))),
            Error::Ssh(E::Auth { .. }) => ("auth", None),
            Error::Ssh(E::Timeout { .. }) => ("timeout", None),
            Error::Ssh(E::Resolve { .. }) => ("resolve", None),
            Error::Ssh(E::PermissionDenied(_)) => ("permission_denied", None),
            Error::Ssh(E::Changed(_)) => ("changed", None),
            Error::Ssh(E::Cancelled) => ("cancelled", None),
            Error::Ssh(_) => ("ssh", None),
        };
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("code", code)?;
        m.serialize_entry("message", &self.to_string())?;
        if let Some((host, fingerprint)) = key {
            m.serialize_entry("host", host)?;
            m.serialize_entry("fingerprint", fingerprint)?;
        }
        m.end()
    }
}

impl From<sbvault::Error> for Error {
    fn from(e: sbvault::Error) -> Self {
        Error::Vault(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Vault(e.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn invalid(m: impl Into<String>) -> Error {
    Error::Invalid(m.into())
}

// ---- views (core -> interface) ----

#[derive(Debug, Serialize, PartialEq)]
pub struct HostView {
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: u16,
    /// Effective user (own, identity or inherited), if any.
    pub user: Option<String>,
    pub group: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    pub color: u8,
    pub os: Option<String>,
    pub prod: bool,
    /// ProxyJump hops, host ids in order.
    pub jump: Vec<String>,
    pub key: Option<String>,
    pub has_password: bool,
    /// The host's own values, for editing: `user` and `key` above may come from its identity or
    /// groups, and saving those back would pin them to the host.
    pub own_user: Option<String>,
    pub own_key: Option<String>,
    pub identity: Option<String>,
    /// Terminal colour scheme, own or from its groups (None: the device's default).
    pub theme: Option<String>,
    pub own_theme: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct IdentityView {
    pub id: String,
    pub name: String,
    pub user: Option<String>,
    pub key: Option<String>,
    pub has_password: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct GroupView {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub user: Option<String>,
    pub key: Option<String>,
    pub identity: Option<String>,
    pub theme: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct KeyView {
    pub id: String,
    pub name: String,
    /// `ssh-ed25519`, ... (empty if the stored key cannot be read).
    pub algorithm: String,
    pub fingerprint: String,
    pub public: String,
    pub has_passphrase: bool,
    /// Kept only on this device, never synced.
    pub local: bool,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct TunnelView {
    pub id: String,
    pub name: String,
    pub host: String,
    pub kind: String,
    pub bind_address: String,
    pub bind_port: u16,
    pub target_host: Option<String>,
    pub target_port: Option<u16>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SnippetView {
    pub id: String,
    pub name: String,
    /// Text with `{{variable}}` placeholders the interface asks for.
    pub command: String,
    pub tags: Vec<String>,
    /// Marked by the user (rm -rf, reboot...): the interface asks before running it.
    pub dangerous: bool,
}

/// An earlier content of a remote file, kept on this device when a save replaced it.
#[derive(Debug, Serialize, PartialEq)]
pub struct FileVersionView {
    pub id: String,
    /// Unix milliseconds of the save that replaced it.
    pub saved_at: u64,
    pub size: usize,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct KnownHostView {
    pub id: String,
    /// As connections look it up: `address` or `[address]:port`.
    pub host: String,
    pub key_type: String,
    /// None if the stored key cannot be read: such a record blocks connecting (fails closed).
    pub fingerprint: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Opened {
    pub vault_id: String,
    /// Problems found in the file (damaged entries, edited header...).
    pub warnings: Vec<String>,
    /// Devices (names, or ids if unknown to this copy) whose changes are missing: an older copy.
    pub behind: Vec<String>,
}

/// What the open screen needs before any vault is open.
#[derive(Debug, Serialize)]
pub struct StatusView {
    /// The open vault's file; None while locked.
    pub open: Option<String>,
    /// Vault files opened on this device, newest first.
    pub recent: Vec<String>,
    /// Locked with a PIN that can open it again (`unlock_pin`); None: the password is needed.
    pub pin: Option<PinStatus>,
    /// True when the local vault was started in Quick Start mode (no master password chosen yet).
    pub quick_start: bool,
}

#[derive(Debug, Serialize)]
pub struct PinStatus {
    pub path: String,
    pub tries_left: u8,
}

#[derive(Debug, Serialize)]
pub struct Imported {
    #[serde(flatten)]
    pub summary: ssh_config::Summary,
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub this_device: bool,
    /// Unix milliseconds of its last write.
    pub last_write: u64,
}

#[derive(Debug, Serialize)]
pub struct SyncView {
    pub path: String,
    pub wrote: bool,
    pub merged: usize,
    pub removed: usize,
    pub kept: Vec<String>,
    pub main_error: Option<String>,
    pub devices: Vec<DeviceView>,
    /// Quick unlock on this device; None if the OS keyring cannot be reached.
    pub quick_unlock: Option<bool>,
    /// A PIN is set on this device (`set_pin`).
    pub pin: bool,
    /// This device's WebDAV copy of the vault, and how its last pass went.
    pub webdav: Option<WebDavView>,
    /// This device's file of another app (phones), and how its last pass went.
    pub document: Option<DocumentView>,
    /// This device's copy on a vault host over SFTP, and how its last pass went.
    pub sftp: Option<SftpCopyView>,
    /// The vault got a new data key on another device: open it with the new password (`reopen`),
    /// or say the files are not yours (`not_mine`).
    pub rekeyed: bool,
    /// The files that say so: a path, or where the remote copy is.
    pub rekeyed_files: Vec<String>,
    /// How hard the master password is to guess; None when it was not typed in this run.
    pub password_level: Option<password::Level>,
    /// The key is derived with more work than the default (`Kdf::strong`).
    pub strong_kdf: bool,
}

/// A copy of the vault on a server of the vault itself, over SFTP (record `sftp_copy`).
#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct SftpCopyView {
    pub host: String,
    pub host_name: String,
    pub path: String,
    pub wrote: bool,
    pub error: Option<String>,
}

/// Where the SFTP copy goes: a host of the vault (its id) and the file's path there.
#[derive(Debug, Deserialize, Clone)]
pub struct SftpCopyInput {
    pub host: String,
    pub path: String,
}

/// A vault file another app keeps and syncs (a phone: the Nextcloud app, a Syncthing folder).
#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct DocumentView {
    pub name: String,
    pub wrote: bool,
    pub error: Option<String>,
}

/// The file as the phone's file picker gave it: an address only that app understands, and a name.
#[derive(Debug, Default, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct DocumentInput {
    pub uri: String,
    pub name: String,
}

/// A WebDAV copy of the vault, set on this device only (the password is never sent back).
#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct WebDavView {
    pub url: String,
    pub user: String,
    /// The certificate trusted by its fingerprint, if the server needs one.
    pub cert: Option<String>,
    /// The refused certificate replaces a trusted one (warn as for a changed host key).
    pub cert_changed: bool,
    /// The last pass: written to the server, or the error (and the certificate it refused).
    pub wrote: bool,
    pub error: Option<String>,
    pub refused_cert: Option<String>,
    /// An S3-compatible bucket in this region (`user` is then the access key).
    pub region: Option<String>,
}

// ---- inputs (interface -> core) ----

/// The address of the vault file on a WebDAV server and its login.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct WebDavInput {
    pub url: String,
    pub user: String,
    pub password: String,
    /// A certificate the user trusted by its fingerprint (`sb_core::webdav::fingerprint`).
    pub cert: Option<String>,
    /// Set: an S3-compatible bucket in this region; `user` and `password` are then the access key
    /// and its secret, `url` the object.
    #[serde(default)]
    pub region: Option<String>,
}

/// The copy's client: WebDAV, or S3 when a region is given.
fn dav(
    url: &str,
    user: &str,
    password: &str,
    cert: Option<&str>,
    region: Option<&str>,
) -> std::result::Result<WebDav, sbvault::Error> {
    match region.filter(|r| !r.trim().is_empty()) {
        Some(r) => WebDav::s3(url, user, password, r, cert),
        None => WebDav::new(url, user, password, cert),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct HostInput {
    /// None creates a host.
    pub id: Option<String>,
    pub name: String,
    pub address: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    pub group: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    pub color: u8,
    pub os: Option<String>,
    pub prod: bool,
    pub jump: Vec<String>,
    pub key: Option<String>,
    pub identity: Option<String>,
    pub theme: Option<String>,
    /// Write-only: a new password; None keeps the current one.
    pub password: Option<String>,
    pub clear_password: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct GroupInput {
    pub id: Option<String>,
    pub name: String,
    pub parent: Option<String>,
    pub user: Option<String>,
    pub key: Option<String>,
    pub identity: Option<String>,
    pub theme: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct IdentityInput {
    pub id: Option<String>,
    pub name: String,
    pub user: Option<String>,
    pub key: Option<String>,
    /// Write-only, as for hosts.
    pub password: Option<String>,
    pub clear_password: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SnippetInput {
    pub id: Option<String>,
    pub name: String,
    pub command: String,
    pub tags: Vec<String>,
    pub dangerous: bool,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct TunnelInput {
    pub id: Option<String>,
    pub name: String,
    pub host: String,
    pub kind: String,
    pub bind_address: Option<String>,
    pub bind_port: u16,
    pub target_host: Option<String>,
    pub target_port: Option<u16>,
}

/// The `webdav` record of the local vault.
struct DavSettings {
    id: String,
    url: String,
    user: String,
    password: Zeroizing<String>,
    cert: Option<String>,
    region: Option<String>,
}

struct Open {
    path: PathBuf,
    vault: Vault,
    local: Vault,
    /// When the local vault was last written (the command history waits `LOCAL_EVERY`).
    local_written: Option<std::time::Instant>,
}

pub struct App {
    dir: PathBuf,
    state: DeviceState,
    device: Device,
    open: Option<Open>,
    last_sync: Option<sync::Report>,
    /// The last WebDAV pass: written, or the error and the certificate refused.
    last_remote: Option<std::result::Result<bool, (String, Option<String>)>>,
    /// The last pass with the file of another app.
    last_document: Option<std::result::Result<bool, String>>,
    last_sftp: Option<std::result::Result<bool, String>>,
    /// Quick unlock is on but its key no longer opens the vault (a new data key elsewhere): the
    /// next password unlock stores the new key.
    quick_stale: bool,
    /// Locked with a PIN set: what `unlock_pin` opens.
    held: Option<Held>,
    /// When the master password opened the vault in this run (unix seconds).
    password_at: Option<u64>,
    /// How hard the master password that opened it is to guess; None when it was not typed in this
    /// run (a fingerprint, a PIN).
    password_level: Option<password::Level>,
}

/// PIN lock: the data key sealed under the PIN (`sbvault::pin`), in memory only, so it ends with
/// the app, after `PIN_TRIES` wrong PINs, or 24 hours after the master password was last entered.
struct Held {
    path: PathBuf,
    vault_id: String,
    salt: Vec<u8>,
    sealed: Vec<u8>,
    until: u64,
    /// The same deadline on the monotonic clock, so setting the wall clock back does not stretch it.
    left: std::time::Duration,
    locked_at: std::time::Instant,
    tries: u8,
}

impl Held {
    fn valid(&self) -> bool {
        now() < self.until && self.locked_at.elapsed() < self.left
    }
}

const PIN_TRIES: u8 = 5;
/// With a PIN, the master password is still asked at least once a day.
const PASSWORD_EVERY: u64 = 24 * 3600;

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Bytes kept in a record as a JSON array of numbers.
fn bytes(r: &BTreeMap<String, Value>, f: &str) -> Option<Vec<u8>> {
    r.get(f)?.as_array()?.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect()
}

fn text(r: &BTreeMap<String, Value>, f: &str) -> Option<String> {
    r.get(f).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

fn strings(r: &BTreeMap<String, Value>, f: &str) -> Vec<String> {
    r.get(f)
        .and_then(Value::as_array)
        .map_or(Vec::new(), |a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
}

fn tags_ok(tags: &[String]) -> Result<()> {
    if tags.iter().any(|t| t.trim().is_empty() || t.len() > 64) {
        return Err(invalid("tags must be 1 to 64 characters"));
    }
    Ok(())
}

const VERSIONS_KEPT: usize = 20;
/// File versions of all files together; the oldest go first. The local vault is written whole
/// on every change, so its size is what each typed command costs.
const VERSIONS_BYTES: usize = 32 << 20;
/// A burst of typed commands writes the local vault at most this often (the rest on `lock`).
const LOCAL_EVERY: std::time::Duration = std::time::Duration::from_secs(10);
/// Record kind of agent chat data (`App::agent_data`) and the most kept (a "keep everything" history).
const AGENT_DATA: &str = "agent_data";
const AGENT_DATA_MAX: usize = 48 << 20;
const HISTORY_KEPT: usize = 500;

/// The history record of `host` and its commands.
fn history_of(records: &model::Records, host: &str) -> Option<(String, Vec<String>)> {
    records
        .iter()
        .find(|(_, r)| text(r, "kind").as_deref() == Some("history") && text(r, "host").as_deref() == Some(host))
        .map(|(id, r)| (id.clone(), strings(r, "commands")))
}

/// File versions (id, saved_at, size) of one file (host, path), or of all.
fn versions_of(records: &model::Records, file: Option<(&str, &str)>) -> Vec<(String, u64, usize)> {
    records
        .iter()
        .filter(|(_, r)| {
            text(r, "kind").as_deref() == Some("file_version")
                && file.is_none_or(|(host, path)| {
                    text(r, "host").as_deref() == Some(host) && text(r, "path").as_deref() == Some(path)
                })
        })
        .map(|(id, r)| {
            let size = r.get("content").and_then(Value::as_str).map_or(0, str::len);
            (id.clone(), r.get("saved_at").and_then(Value::as_u64).unwrap_or(0), size)
        })
        .collect()
}

fn kind_of<'a>(records: &'a model::Records, id: &str) -> Option<&'a str> {
    records.get(id).and_then(|r| r.get("kind")).and_then(Value::as_str)
}

fn name_ok(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 128 {
        return Err(invalid("a name of 1 to 128 characters is needed"));
    }
    Ok(name.to_string())
}

fn password_ok(password: &str, keyfile: Option<&[u8]>) -> Result<()> {
    password::check(password, keyfile.is_some()).map_err(invalid)
}

fn kdf(strong: bool) -> Kdf {
    if strong { Kdf::strong() } else { Kdf::default() }
}

/// The vault's password slot is derived with `Kdf::strong` (or dearer).
fn strong_kdf(vault: &Vault) -> bool {
    vault.header().slots.iter().any(|s| s.kind == "password" && s.kdf.as_ref().is_some_and(Kdf::is_strong))
}

/// A write-only password: a new one, cleared, or (None) left as it is.
fn password_field(password: Option<String>, clear: bool) -> Option<(&'static str, Value)> {
    match (password, clear) {
        (_, true) => Some(("password", Value::Null)),
        (Some(p), false) if !p.is_empty() => Some(("password", Value::String(p))),
        _ => None,
    }
}

fn opt(v: Option<String>) -> Value {
    v.filter(|s| !s.trim().is_empty()).map_or(Value::Null, |s| Value::String(s.trim().to_string()))
}

impl App {
    /// `dir` holds the device file, this device's local vaults and replicas.
    pub fn new(dir: &Path, device_name: &str) -> Result<App> {
        let state = DeviceState::load(&dir.join("device.json"))?;
        let device = state.device(device_name)?;
        Ok(App {
            dir: dir.to_path_buf(),
            state,
            device,
            open: None,
            last_sync: None,
            last_remote: None,
            last_document: None,
            last_sftp: None,
            quick_stale: false,
            held: None,
            password_at: None,
            password_level: None,
        })
    }

    fn replica(&self, vault: &Vault) -> PathBuf {
        self.dir.join(format!("{}.replica.sbvault", vault.header().vault_id))
    }

    /// New vault at `path`. Returns the 24-word recovery phrase, shown once.
    pub fn create(&mut self, path: &Path, password: &str, keyfile: Option<&[u8]>) -> Result<Zeroizing<String>> {
        self.create_with(path, password, keyfile, false)
    }

    /// `strong`: the key derived with `Kdf::strong`.
    pub fn create_with(
        &mut self,
        path: &Path,
        password: &str,
        keyfile: Option<&[u8]>,
        strong: bool,
    ) -> Result<Zeroizing<String>> {
        if path.exists() {
            return Err(invalid(format!("{} already exists", path.display())));
        }
        password_ok(password, keyfile)?;
        let (vault, phrase) = Vault::create(password, keyfile, &kdf(strong), self.device.clone())?;
        let local = device::open_local(&self.dir, &vault, self.device.clone())?;
        self.open = Some(Open { path: path.to_path_buf(), vault, local, local_written: None });
        self.state.add_recent(path);
        // Not written (a folder that cannot be written to): nothing stays open whose recovery
        // phrase was never shown.
        if let Err(e) = self.persist() {
            self.open = None;
            return Err(e);
        }
        self.password_entered();
        self.rate(password, keyfile);
        Ok(phrase)
    }

    /// Remember how hard the password just used is to guess (not the password).
    fn rate(&mut self, password: &str, keyfile: Option<&[u8]>) {
        self.password_level =
            Some(if keyfile.is_some() { password::Level::Strong } else { password::strength(password, false).level });
    }

    /// Forgotten password: open with the recovery phrase and set a new password (and key file).
    pub fn recover(&mut self, path: &Path, phrase: &str, password: &str, keyfile: Option<&[u8]>) -> Result<Opened> {
        password_ok(password, keyfile)?;
        let vault = Vault::open_file(path, Unlock::Recovery(phrase), self.device.clone())?;
        let opened = self.opened(path, vault)?;
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let strong = strong_kdf(&o.vault);
        // Not left open under a password the user does not know if setting the new one fails.
        if let Err(e) =
            o.vault.set_password(password, keyfile, &kdf(strong)).map_err(Error::from).and_then(|_| self.persist())
        {
            self.close();
            return Err(e);
        }
        self.password_entered();
        self.rate(password, keyfile);
        Ok(opened)
    }

    /// Recent vaults that are still there: a deleted file is not offered to open first.
    pub fn status(&self) -> StatusView {
        let recent = self.state.recent.iter().filter(|p| Path::new(p).exists()).cloned().collect();
        let pin = self
            .held
            .as_ref()
            .filter(|h| h.valid())
            .map(|h| PinStatus { path: h.path.display().to_string(), tries_left: PIN_TRIES - h.tries });
        StatusView {
            open: self.open.as_ref().map(|o| o.path.display().to_string()),
            recent,
            pin,
            quick_start: match self.open {
                Some(_) => self.is_quick_start(),
                None => self
                    .held
                    .as_ref()
                    .map(|h| h.path.clone())
                    .or_else(|| self.state.recent.first().map(PathBuf::from))
                    .is_some_and(|p| self.quick_start_for(&p)),
            },
        }
    }

    pub fn vault_path(&self) -> Result<PathBuf> {
        Ok(self.open.as_ref().ok_or(Error::Locked)?.path.clone())
    }

    pub(crate) fn open_vault_id(&self) -> Option<String> {
        self.open.as_ref().map(|o| o.vault.header().vault_id.clone())
    }

    /// Instant first-launch setup: creates a standard `.omnimea` vault with a device-generated
    /// secret kept in `device.json` (by vault ID) so the user can connect to hosts immediately and
    /// set a master password + cloud sync later via `promote_quick_start`.
    pub fn quick_start(&mut self, path: &Path) -> Result<Opened> {
        if path.exists() {
            return Err(invalid(format!("{} already exists", path.display())));
        }
        let a = sbvault::pin::salt();
        let b = sbvault::pin::salt();
        let secret = Zeroizing::new(a.iter().chain(b.iter()).map(|x| format!("{x:02x}")).collect::<String>());
        let (vault, _phrase) = Vault::create(&secret, None, &Kdf::default(), self.device.clone())?;
        let id = vault.header().vault_id.clone();
        let local = device::open_local(&self.dir, &vault, self.device.clone())?;
        self.open = Some(Open { path: path.to_path_buf(), vault, local, local_written: None });
        self.state.add_recent(path);
        self.state.quick_starts.insert(id.clone(), secret.to_string());
        if let Err(e) = self.persist() {
            self.open = None;
            self.state.quick_starts.remove(&id);
            return Err(e);
        }
        Ok(Opened { vault_id: id, warnings: Vec::new(), behind: Vec::new() })
    }

    /// The open vault runs on a Quick Start secret of this device: it has no master password or
    /// recovery phrase yet, so no copy of it may leave this device (`no_copies_yet`).
    pub fn is_quick_start(&self) -> bool {
        self.open_vault_id().is_some_and(|id| self.state.quick_starts.contains_key(&id))
    }

    /// Refuse to export the vault or attach a copy while it is a Quick Start vault: such a copy
    /// opens only with this device's secret, so it is not a backup.
    pub fn no_copies_yet(&self) -> Result<()> {
        if self.is_quick_start() {
            return Err(invalid(
                "set a master password and save the 24 recovery words first: until then a copy opens only on this device",
            ));
        }
        Ok(())
    }

    /// The vault file to export (share or save elsewhere); refused for a Quick Start vault.
    pub fn export_path(&self) -> Result<PathBuf> {
        self.no_copies_yet()?;
        self.vault_path()
    }

    /// Whether `path` is a Quick Start vault this device can auto-open (reads only its header).
    fn quick_start_for(&self, path: &Path) -> bool {
        if self.state.quick_starts.is_empty() && self.state.quick_start.is_none() {
            return false;
        }
        let Ok(bytes) = std::fs::read(path) else { return false };
        match sbvault::inspect(&bytes) {
            Ok((h, _)) => self.state.quick_starts.contains_key(&h.vault_id) || self.state.quick_start.is_some(),
            Err(_) => false,
        }
    }

    /// Auto-open a Quick Start vault on subsequent app launches without asking for a password.
    /// A secret that does not open the file is kept: it belongs to another vault, or the file is
    /// a copy that already has a master password (the secret still opens this device's copies).
    pub fn unlock_quick_start(&mut self, path: &Path) -> Result<Option<Opened>> {
        if self.state.quick_starts.is_empty() && self.state.quick_start.is_none() {
            return Ok(None);
        }
        let bytes = std::fs::read(path)?;
        let id = sbvault::inspect(&bytes)?.0.vault_id;
        let (secret, legacy) = match (self.state.quick_starts.get(&id), &self.state.quick_start) {
            (Some(s), _) => (Zeroizing::new(s.clone()), false),
            (None, Some(s)) => (Zeroizing::new(s.clone()), true),
            (None, None) => return Ok(None),
        };
        let vault =
            match Vault::open(&bytes, Unlock::Password { password: &secret, keyfile: None }, self.device.clone()) {
                Ok(v) => v,
                Err(sbvault::Error::WrongSecret) => return Ok(None),
                Err(e) => return Err(e.into()),
            };
        if legacy {
            // Bound to the vault it opens; saved by `opened` below.
            self.state.quick_starts.insert(id, secret.to_string());
            self.state.quick_start = None;
        }
        self.opened(path, vault).map(Some)
    }

    /// Upgrade a Quick Start vault into a password-protected vault (returns the 24 recovery words).
    /// The device secret is dropped only after the written file opens with the new password.
    pub fn promote_quick_start(&mut self, password: &str, keyfile: Option<&[u8]>) -> Result<Zeroizing<String>> {
        let id = self.open_vault_id().ok_or(Error::Locked)?;
        if !self.state.quick_starts.contains_key(&id) {
            return Err(invalid("this vault already has a master password"));
        }
        let phrase = self.rekey_unchecked(&[], password, keyfile, None)?;
        let path = self.vault_path()?;
        if let Err(e) = Vault::open_file(&path, Unlock::Password { password, keyfile }, self.device.clone()) {
            return Err(invalid(format!(
                "the vault file does not open with the new password, so this device keeps its Quick Start secret: {e}"
            )));
        }
        self.state.quick_starts.remove(&id);
        self.state.save(&self.dir.join("device.json"))?;
        Ok(phrase)
    }

    pub fn unlock(&mut self, path: &Path, password: &str, keyfile: Option<&[u8]>) -> Result<Opened> {
        let vault = Vault::open_file(path, Unlock::Password { password, keyfile }, self.device.clone())?;
        let opened = self.opened(path, vault)?;
        if std::mem::take(&mut self.quick_stale) {
            self.renew_quick_unlock();
        }
        self.password_entered();
        self.rate(password, keyfile);
        Ok(opened)
    }

    /// Store the current data key for quick unlock if it is on (a phone asks for the fingerprint);
    /// if that fails, quick unlock is turned off rather than left with a key that opens nothing.
    fn renew_quick_unlock(&self) {
        let Some(o) = self.open.as_ref() else { return };
        let id = &o.vault.header().vault_id;
        if device::quick_unlock::is_on(id).unwrap_or(false) && device::quick_unlock::enable(&o.vault).is_err() {
            let _ = device::quick_unlock::disable(id);
        }
    }

    /// Revoke devices (a lost phone): the vault gets a new data key, master password and recovery
    /// phrase (returned, to show once). The vault file is written first: if that fails, the vault
    /// is locked and nothing changed (it opens with the old password). This device's files follow,
    /// remote copies on their next pass; other devices ask once for the new password
    /// (docs/sbvault-format.md, section 10).
    ///
    /// With nobody to revoke it is how the master password is changed: a new data key too, so an old
    /// copy of the file with the old password does not open what is written from now on.
    pub fn rekey(&mut self, revoke: &[String], password: &str, keyfile: Option<&[u8]>) -> Result<Zeroizing<String>> {
        self.rekey_with(revoke, password, keyfile, None)
    }

    /// `strong`: derive the key with `Kdf::strong` or the default; None keeps what the vault has.
    pub fn rekey_with(
        &mut self,
        revoke: &[String],
        password: &str,
        keyfile: Option<&[u8]>,
        strong: Option<bool>,
    ) -> Result<Zeroizing<String>> {
        if self.is_quick_start() {
            // Its device secret would stay behind, opening nothing: `promote_quick_start` it is.
            return Err(invalid("set the vault's master password first"));
        }
        self.rekey_unchecked(revoke, password, keyfile, strong)
    }

    fn rekey_unchecked(
        &mut self,
        revoke: &[String],
        password: &str,
        keyfile: Option<&[u8]>,
        strong: Option<bool>,
    ) -> Result<Zeroizing<String>> {
        password_ok(password, keyfile)?;
        self.persist()?;
        if let Some(e) = self.last_sync.as_ref().and_then(|r| r.main_error.clone()) {
            return Err(invalid(format!("the vault file cannot be merged or written, so the key stays: {e}")));
        }
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let strong = strong.unwrap_or_else(|| strong_kdf(&o.vault));
        let phrase = o.vault.rekey(password, keyfile, &kdf(strong), revoke)?;
        if let Err(e) = o.vault.save(&o.path) {
            // Everything was written above under the old key; only the new key is dropped here.
            self.open = None;
            return Err(invalid(format!("the vault file could not be written, so the key stays: {e}")));
        }
        o.local.relink(&o.vault);
        // The file has the new key, so the phrase is the one to keep whatever happens here: a local
        // file not written yet still opens through the old key (a retired key of the vault).
        let _ = self.persist();
        self.renew_quick_unlock();
        self.password_entered();
        self.rate(password, keyfile);
        Ok(phrase)
    }

    /// The vault got a new data key on another device (`SyncView::rekeyed`): open the copy the new
    /// password opens; this device's key becomes one of its retired keys, so this device's own
    /// replica and local vault merge into it.
    pub fn reopen(&mut self, password: &str, keyfile: Option<&[u8]>) -> Result<Opened> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        if o.vault.rekeyed_copies().is_empty() {
            return Err(invalid("the vault has no new key elsewhere"));
        }
        // Several candidates (a copy may be forged): the newest one that opens.
        let mut found: Option<Vault> = None;
        let mut error = Error::Vault(sbvault::Error::WrongSecret);
        for bytes in o.vault.rekeyed_copies() {
            match Vault::open(bytes, Unlock::Password { password, keyfile }, self.device.clone()) {
                Ok(v) if found.as_ref().is_none_or(|f| v.header().rev > f.header().rev) => found = Some(v),
                Ok(_) => {}
                Err(e @ sbvault::Error::KeyfileRequired) => error = e.into(),
                Err(_) => {}
            }
        }
        let Some(mut vault) = found else { return Err(error) };
        vault.keep_key_of(&o.vault)?;
        let path = o.path.clone();
        let _ = self.persist(); // the latest changes go to the replica, merged next
        // Before the rollback check: this device's own counters are in its replica.
        if let Ok(b) = std::fs::read(self.replica(&vault)) {
            vault.merge_own(&b)?;
        }
        self.close();
        let opened = self.opened(&path, vault)?;
        self.persist()?;
        self.renew_quick_unlock();
        self.password_entered();
        self.rate(password, keyfile);
        Ok(opened)
    }

    /// The user changed the key nowhere: the copies that claim a new one are forged (anybody who can
    /// write to the sync folder can put one there). They are not taken again on this device, and
    /// the vault goes on as before (spec section 10). Sync afterwards.
    pub fn not_mine(&mut self) -> Result<()> {
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let hashes = o.vault.disown_rekeyed().to_vec();
        self.state.not_mine.insert(o.vault.header().vault_id.clone(), hashes);
        Ok(self.state.save(&self.dir.join("device.json"))?)
    }

    /// Opens with the key kept in the OS keyring; None if quick unlock is off or stale.
    pub fn unlock_quick(&mut self, path: &Path) -> Result<Option<Opened>> {
        let bytes = std::fs::read(path)?;
        let (header, _) = sbvault::inspect(&bytes)?;
        match device::quick_unlock::open(&bytes, &header.vault_id, self.device.clone())? {
            Some(vault) => self.opened(path, vault).map(Some),
            None => {
                self.quick_stale = device::quick_unlock::is_on(&header.vault_id).unwrap_or(false);
                Ok(None)
            }
        }
    }

    /// Whether quick unlock is on for this vault file here (the key is not read).
    pub fn quick_unlock_on(&self, path: &Path) -> bool {
        let read = std::fs::read(path).ok();
        let header = read.as_deref().and_then(|b| sbvault::inspect(b).ok());
        header.is_some_and(|(h, _)| device::quick_unlock::is_on(&h.vault_id).unwrap_or(false))
    }

    fn opened(&mut self, path: &Path, mut vault: Vault) -> Result<Opened> {
        let not_mine = self.state.not_mine.get(&vault.header().vault_id);
        vault.set_not_mine(not_mine.cloned().unwrap_or_default());
        let behind = self.state.check_rollback(&mut vault);
        let behind =
            behind.into_iter().map(|id| vault.devices().get(&id).map(|d| d.name.clone()).unwrap_or(id)).collect();
        self.state.add_recent(path);
        self.state.save(&self.dir.join("device.json"))?;
        let local = device::open_local(&self.dir, &vault, self.device.clone())?;
        let opened = Opened { vault_id: vault.header().vault_id.clone(), warnings: vault.warnings().to_vec(), behind };
        self.open = Some(Open { path: path.to_path_buf(), vault, local, local_written: None });
        self.held = None;
        self.password_at = None;
        self.password_level = None;
        self.last_remote = None;
        self.last_document = None;
        self.last_sftp = None;
        Ok(opened)
    }

    /// This device's SFTP copy: its record id, the host's id and the path.
    pub(crate) fn sftp_copy_settings(&self) -> Result<Option<(String, String, String)>> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let found = o.local.records().into_iter().find(|(_, r)| text(r, "kind").as_deref() == Some("sftp_copy"));
        Ok(found.map(|(id, r)| (id, text(&r, "host").unwrap_or_default(), text(&r, "path").unwrap_or_default())))
    }

    /// Set this device's SFTP copy (None: stop using it); kept on this device only.
    pub fn set_sftp_copy(&mut self, input: Option<SftpCopyInput>) -> Result<()> {
        if input.is_some() {
            self.no_copies_yet()?;
        }
        let existing = self.sftp_copy_settings()?;
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        if let Some(i) = &input {
            let records = o.vault.records();
            if records.get(&i.host).and_then(|r| text(r, "kind")).as_deref() != Some("host") {
                return Err(invalid("pick a host of this vault for the copy"));
            }
            if i.path.trim().is_empty() || i.path.trim().ends_with('/') {
                return Err(invalid("the copy needs a file name, like personal.omnimea"));
            }
        }
        if let Some((id, ..)) = &existing {
            o.local.delete(id)?;
        }
        if let Some(i) = input {
            let fields =
                vec![("host".to_string(), Value::from(i.host)), ("path".to_string(), Value::from(i.path.trim()))];
            o.local.add("sftp_copy", fields)?;
        }
        self.persist_local()?;
        self.last_sftp = None;
        Ok(())
    }

    /// How the last SFTP pass went (the runtime makes it, without the app's lock).
    pub(crate) fn sftp_done(&mut self, r: std::result::Result<bool, String>) {
        self.last_sftp = Some(r);
    }

    /// This device's file of another app: its record id, address and name.
    fn document_settings(&self) -> Result<Option<(String, DocumentInput)>> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let records = o.local.records();
        let found = records.into_iter().find(|(_, r)| text(r, "kind").as_deref() == Some("document"));
        Ok(found.map(|(id, r)| {
            (id, DocumentInput { uri: text(&r, "uri").unwrap_or_default(), name: text(&r, "name").unwrap_or_default() })
        }))
    }

    /// The address of this device's file of another app, for the window to reach it.
    pub fn document(&self) -> Result<Option<String>> {
        Ok(self.document_settings()?.map(|(_, d)| d.uri))
    }

    /// Set this device's file of another app (None: stop using it). Kept on this device only.
    pub fn set_document(&mut self, input: Option<DocumentInput>) -> Result<()> {
        if input.is_some() {
            self.no_copies_yet()?;
        }
        let existing = self.document_settings()?;
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        if let Some((id, _)) = existing {
            o.local.delete(&id)?;
        }
        if let Some(d) = input {
            let fields = [("uri", d.uri), ("name", d.name)];
            o.local.add("document", fields.into_iter().map(|(f, v)| (f.to_string(), Value::from(v))).collect())?;
        }
        self.persist_local()?;
        self.last_document = None;
        Ok(())
    }

    /// A vault file another app handed over ("Open with", "Share"). A copy of the open vault is
    /// merged now (None). Otherwise it goes to this app's folder: beside its vault as a conflicted
    /// copy (merged and removed when that vault next syncs), or as the vault on a new device; the
    /// path returned is the one to open.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Option<String>> {
        let (header, _) = sbvault::inspect(bytes).map_err(|_| invalid("not an Omnimea vault file"))?;
        if let Some(o) = self.open.as_mut().filter(|o| o.vault.header().vault_id == header.vault_id) {
            o.vault.merge_bytes(bytes)?;
            self.persist()?;
            return Ok(None);
        }
        let dir = self.dir.join("vaults");
        std::fs::create_dir_all(&dir)?;
        let of_this_vault = |p: &PathBuf| {
            let bytes = std::fs::read(p).ok();
            let h = bytes.as_deref().and_then(|b| sbvault::inspect(b).ok());
            h.is_some_and(|(h, _)| h.vault_id == header.vault_id)
        };
        let vaults = std::fs::read_dir(&dir)?.flatten().map(|e| e.path());
        let main = vaults.filter(|p| sb_core::sync::is_vault_file(p)).find(of_this_vault);
        let id: String = header.vault_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
        let path = match &main {
            Some(m) => {
                let stem = m.file_stem().unwrap_or_default().to_string_lossy();
                let ext = m.extension().unwrap_or_default().to_string_lossy();
                let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                m.with_file_name(format!("{stem} (received conflicted copy {}).{ext}", at.as_millis()))
            }
            None => dir.join(format!("{id}.omnimea")),
        };
        sbvault::write_atomic(&path, bytes)?;
        Ok(Some(main.unwrap_or(path).display().to_string()))
    }

    /// This device's WebDAV copy.
    fn webdav_settings(&self) -> Result<Option<DavSettings>> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        Ok(o.local.records().into_iter().find(|(_, r)| text(r, "kind").as_deref() == Some("webdav")).map(|(id, r)| {
            DavSettings {
                id,
                url: text(&r, "url").unwrap_or_default(),
                user: text(&r, "user").unwrap_or_default(),
                password: Zeroizing::new(text(&r, "password").unwrap_or_default()),
                cert: text(&r, "cert").filter(|c| !c.is_empty()),
                region: text(&r, "region").filter(|c| !c.is_empty()),
            }
        }))
    }

    /// Set this device's WebDAV copy (None: stop using one); `sync_all` then uses it. The settings
    /// stay on this device (the local vault: encrypted, never synced).
    pub fn set_webdav(&mut self, input: Option<WebDavInput>) -> Result<()> {
        if input.is_some() {
            self.no_copies_yet()?;
        }
        if let Some(i) = &input {
            dav(&i.url, &i.user, &i.password, i.cert.as_deref(), i.region.as_deref())?;
        }
        let existing = self.webdav_settings()?;
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        match (input, existing) {
            (None, Some(d)) => o.local.delete(&d.id)?,
            (None, None) => {}
            (Some(i), existing) => {
                let fields = [
                    ("url", i.url.trim()),
                    ("user", i.user.as_str()),
                    ("password", i.password.as_str()),
                    ("cert", i.cert.as_deref().unwrap_or_default()),
                    ("region", i.region.as_deref().unwrap_or_default().trim()),
                ];
                match existing {
                    Some(d) => {
                        for (f, v) in fields {
                            o.local.set(&d.id, f, Value::from(v))?;
                        }
                    }
                    None => {
                        o.local
                            .add("webdav", fields.iter().map(|(f, x)| (f.to_string(), Value::from(*x))).collect())?;
                    }
                }
            }
        }
        self.persist_local()?;
        self.last_remote = None;
        Ok(())
    }

    /// Trust the certificate the WebDAV server showed (its fingerprint, from the sync view): only
    /// the one the last pass refused, so nothing unseen gets trusted.
    pub fn trust_webdav_cert(&mut self, cert: &str) -> Result<()> {
        let d = self.webdav_settings()?.ok_or_else(|| invalid("no WebDAV copy is set"))?;
        let shown = matches!(&self.last_remote, Some(Err((_, Some(r)))) if r.eq_ignore_ascii_case(cert.trim()));
        if !shown {
            return Err(invalid("that is not the certificate the server showed: sync again"));
        }
        dav(&d.url, &d.user, &d.password, Some(cert), d.region.as_deref())?;
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        o.local.set(&d.id, "cert", Value::from(cert.trim().to_ascii_uppercase()))?;
        self.persist_local()?;
        self.last_remote = None;
        Ok(())
    }

    /// The user's lock (or the timer's): with a PIN set, the PIN opens the vault again.
    pub fn lock(&mut self) {
        // Locking again (the phone's timer after a lock) keeps what the first lock holds.
        if self.open.is_some() {
            self.held = self.hold();
        }
        self.close();
    }

    fn close(&mut self) {
        // Commands typed since the last write (see `add_history`); a failure loses only those.
        let _ = self.persist_local();
        self.open = None; // the vault and its data key are dropped (and zeroized) here
    }

    /// This device's PIN (local vault, record `pin`): salt, key (Argon2id of the PIN) and
    /// `password_at`, when the master password last opened the vault here.
    fn pin_record(&self) -> Option<(String, BTreeMap<String, Value>)> {
        let o = self.open.as_ref()?;
        o.local.records().into_iter().find(|(_, r)| text(r, "kind").as_deref() == Some("pin"))
    }

    /// The data key sealed under the PIN, if one is set and the master password was entered here
    /// within the last 24 hours.
    fn hold(&self) -> Option<Held> {
        let o = self.open.as_ref()?;
        let (_, r) = self.pin_record()?;
        let at = r.get("password_at").and_then(Value::as_u64)?;
        let until = at.checked_add(PASSWORD_EVERY)?;
        if !(at..until).contains(&now()) {
            return None;
        }
        let key = Zeroizing::new(<[u8; 32]>::try_from(bytes(&r, "key")?).ok()?);
        let vault_id = o.vault.header().vault_id.clone();
        let sealed = sbvault::pin::seal(&key, &vault_id, &o.vault.data_key());
        let (left, locked_at) = (std::time::Duration::from_secs(until - now()), std::time::Instant::now());
        Some(Held {
            path: o.path.clone(),
            vault_id,
            salt: bytes(&r, "salt")?,
            sealed,
            until,
            left,
            locked_at,
            tries: 0,
        })
    }

    /// The master password opened the vault just now: a PIN works for the next 24 hours.
    fn password_entered(&mut self) {
        let at = now();
        self.password_at = Some(at);
        let Some((id, _)) = self.pin_record() else { return };
        if let Some(o) = self.open.as_mut()
            && o.local.set(&id, "password_at", Value::from(at)).is_ok()
        {
            let _ = self.persist_local();
        }
    }

    /// Set this device's PIN (None: remove it). Kept in the local vault; it opens the vault only
    /// after a lock in this run of the app (`unlock_pin`).
    pub fn set_pin(&mut self, pin: Option<&str>) -> Result<()> {
        if let Some(p) = pin
            && (!(6..=12).contains(&p.len()) || !p.bytes().all(|b| b.is_ascii_digit()))
        {
            // Six digits at least: the key sealed in memory can be guessed offline.
            return Err(invalid("a PIN is 6 to 12 digits"));
        }
        let existing = self.pin_record();
        let at = existing.as_ref().and_then(|(_, r)| r.get("password_at")?.as_u64()).or(self.password_at);
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        if let Some((id, _)) = existing {
            o.local.delete(&id)?;
        }
        if let Some(p) = pin {
            let salt = sbvault::pin::salt();
            let key = sbvault::pin::key(p, &salt).ok_or_else(|| invalid("the PIN key could not be made"))?;
            let fields = [
                ("salt", Value::from(salt.to_vec())),
                ("key", Value::from(key.to_vec())),
                ("password_at", at.map_or(Value::Null, Value::from)),
            ];
            o.local.add("pin", fields.into_iter().map(|(f, v)| (f.to_string(), v)).collect())?;
        }
        self.persist_local()
    }

    /// Open the vault the PIN lock holds. Each wrong PIN counts; after `PIN_TRIES` of them, or a
    /// day after the master password, only the password opens it.
    pub fn unlock_pin(&mut self, pin: &str) -> Result<Opened> {
        let mut h = self.held.take().filter(Held::valid).ok_or_else(|| invalid("enter the master password"))?;
        let key = sbvault::pin::key(pin, &h.salt).ok_or_else(|| invalid("the PIN key could not be made"))?;
        let Some(dek) = sbvault::pin::open(&key, &h.vault_id, &h.sealed) else {
            h.tries += 1;
            if h.tries < PIN_TRIES {
                self.held = Some(h);
            }
            return Err(Error::Vault(sbvault::Error::WrongSecret));
        };
        match Vault::open_file(&h.path, Unlock::DataKey(&dek), self.device.clone()) {
            Ok(vault) => self.opened(&h.path, vault),
            // A new data key from another device: the password opens it. A file out of reach
            // (a network folder) may come back.
            Err(e) => {
                if !matches!(e, sbvault::Error::WrongSecret | sbvault::Error::Rekeyed) {
                    self.held = Some(h);
                }
                Err(e.into())
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn set_quick_unlock(&self, on: bool) -> Result<()> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        if on {
            device::quick_unlock::enable(&o.vault)?;
        } else {
            device::quick_unlock::disable(&o.vault.header().vault_id)?;
        }
        Ok(())
    }

    fn records(&self) -> Result<model::Records> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        Ok(device::all_records(&o.vault, Some(&o.local)))
    }

    /// Write the vault through a sync pass (copies merged, written only if needed), the local
    /// vault, and the device's rollback memory.
    fn persist(&mut self) -> Result<()> {
        let replica = self.open.as_ref().map(|o| self.replica(&o.vault)).ok_or(Error::Locked)?;
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let report = sync::sync(&mut o.vault, &o.path, Some(&replica))?;
        self.persist_local()?;
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        self.state.remember(&o.vault);
        self.state.save(&self.dir.join("device.json"))?;
        self.last_sync = Some(report);
        Ok(())
    }

    /// Save only this device's local vault (no sync pass): for what never leaves the device and
    /// changes often, like the command history.
    fn persist_local(&mut self) -> Result<()> {
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let local_path = device::local_path(&self.dir, &o.vault);
        let on_disk = std::fs::read(&local_path).ok();
        if o.local.needs_write(on_disk.as_deref()) {
            o.local.save(&local_path)?;
        }
        o.local_written = Some(std::time::Instant::now());
        Ok(())
    }

    /// Where this device keeps agent chat data for `vault` (histories, drafts, last views): a vault
    /// linked to it like the local one (spec section 4), never synced.
    fn agent_path(&self, vault: &Vault) -> PathBuf {
        self.dir.join(format!("{}.agent.sbvault", vault.header().vault_id))
    }

    /// Agent chat data of the open vault, by name (each a JSON text the app reads itself).
    pub fn agent_data(&self) -> Result<BTreeMap<String, String>> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let bytes = match std::fs::read(self.agent_path(&o.vault)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e.into()),
        };
        let v = Vault::open(&bytes, Unlock::Linked(&o.vault), self.device.clone())?;
        let mut data = BTreeMap::new();
        for r in v.records().into_values().filter(|r| text(r, "kind").as_deref() == Some(AGENT_DATA)) {
            data.extend(
                r.into_iter().filter(|(f, _)| f != "kind").filter_map(|(f, v)| Some((f, v.as_str()?.to_string()))),
            );
        }
        Ok(data)
    }

    /// Replace the open vault's agent chat data (empty: none kept, the file goes). Written anew
    /// each time, not appended to, so nothing the app dropped stays in the file.
    pub fn set_agent_data(&mut self, data: BTreeMap<String, String>) -> Result<()> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let path = self.agent_path(&o.vault);
        if data.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
                _ => Ok(()),
            };
        }
        let size: usize = data.iter().map(|(k, v)| k.len() + v.len()).sum();
        if size > AGENT_DATA_MAX {
            return Err(invalid(format!("agent data over {} MiB is not kept", AGENT_DATA_MAX >> 20)));
        }
        if let Some(k) = data.keys().find(|k| {
            k.is_empty()
                || k.len() > 64
                || *k == "kind"
                || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        }) {
            return Err(invalid(format!("bad agent data name {k:?}")));
        }
        let mut v = Vault::create_linked(&o.vault, self.device.clone());
        v.add(AGENT_DATA, data.into_iter().map(|(k, s)| (k, Value::String(s))).collect())?;
        v.save(&path)?;
        Ok(())
    }

    /// Commands typed in this host's terminals, oldest first (for the terminal's suggestions).
    pub fn history(&self, host: &str) -> Result<Vec<String>> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        Ok(history_of(&o.local.records(), host).map_or(Vec::new(), |(_, c)| c))
    }

    /// Remember a command for `host`, on this device only (the local vault, encrypted, never
    /// synced). Not kept: empty ones, those starting with a space (as bash's ignorespace), very
    /// long ones. A repeated command moves to the end; the newest `HISTORY_KEPT` stay.
    pub fn add_history(&mut self, host: &str, command: &str) -> Result<()> {
        if command.trim().is_empty() || command.starts_with(' ') || command.len() > 1000 {
            return Ok(());
        }
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let (id, mut commands) = match history_of(&o.local.records(), host) {
            Some(h) => h,
            None => {
                let fields = vec![("host".to_string(), Value::from(host))];
                (o.local.add("history", fields)?, Vec::new())
            }
        };
        commands.retain(|c| c != command);
        commands.push(command.to_string());
        let drop = commands.len().saturating_sub(HISTORY_KEPT);
        commands.drain(..drop);
        o.local.set(&id, "commands", Value::from(commands))?;
        if o.local_written.is_some_and(|t| t.elapsed() < LOCAL_EVERY) {
            return Ok(());
        }
        self.persist_local()
    }

    /// Sync through the folder; the view shows the last WebDAV pass too (`sync_all` makes one).
    pub fn sync(&mut self) -> Result<SyncView> {
        self.persist()?;
        self.sync_view_inner(true)
    }

    pub(crate) fn sync_without_keyring(&mut self) -> Result<SyncView> {
        self.persist()?;
        self.sync_view_inner(false)
    }

    pub(crate) fn sync_view_without_keyring(&self) -> Result<SyncView> {
        self.sync_view_inner(false)
    }

    fn sync_view_inner(&self, check_keyring: bool) -> Result<SyncView> {
        let webdav = self.webdav_settings()?.map(|DavSettings { url, user, cert, region, .. }| {
            let (wrote, error, refused_cert) = match &self.last_remote {
                Some(Ok(w)) => (*w, None, None),
                Some(Err((e, refused))) => (false, Some(e.clone()), refused.clone()),
                None => (false, None, None),
            };
            let cert_changed = refused_cert.is_some() && cert.is_some();
            WebDavView { url, user, cert, cert_changed, wrote, error, refused_cert, region }
        });
        let document = self.document_settings()?.map(|(_, d)| {
            let (wrote, error) = match &self.last_document {
                Some(Ok(w)) => (*w, None),
                Some(Err(e)) => (false, Some(e.clone())),
                None => (false, None),
            };
            DocumentView { name: d.name, wrote, error }
        });
        let sftp = match self.sftp_copy_settings()? {
            Some((_, host, path)) => {
                let (wrote, error) = match &self.last_sftp {
                    Some(Ok(w)) => (*w, None),
                    Some(Err(e)) => (false, Some(e.clone())),
                    None => (false, None),
                };
                let records = self.records()?;
                let host_name = records.get(&host).and_then(|r| text(r, "name")).unwrap_or_else(|| "?".into());
                Some(SftpCopyView { host, host_name, path, wrote, error })
            }
            None => None,
        };
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let me = self.device.id();
        let (wrote, merged, removed, kept, main_error) = match self.last_sync.as_ref() {
            Some(r) => (
                r.wrote,
                r.merged.len(),
                r.removed.len(),
                r.kept.iter().map(|(p, why)| format!("{}: {why}", p.display())).collect(),
                r.main_error.clone(),
            ),
            None => (false, 0, 0, Vec::new(), None),
        };
        // Which files claim a new key, told by the reason each was left with.
        let mut rekeyed_files = Vec::new();
        if !o.vault.rekeyed_copies().is_empty() {
            let new_key = sbvault::Error::Rekeyed.to_string();
            let is = |e: &Option<String>| e.as_ref() == Some(&new_key);
            if is(&main_error) {
                rekeyed_files.push(o.path.display().to_string());
            }
            let kept = self.last_sync.iter().flat_map(|r| &r.kept).filter(|(_, why)| *why == new_key);
            rekeyed_files.extend(kept.map(|(p, _)| p.display().to_string()));
            rekeyed_files.extend(webdav.iter().filter(|w| is(&w.error)).map(|w| w.url.clone()));
            rekeyed_files.extend(document.iter().filter(|d| is(&d.error)).map(|d| d.name.clone()));
            rekeyed_files.extend(sftp.iter().filter(|s| is(&s.error)).map(|s| format!("{}:{}", s.host_name, s.path)));
        }
        Ok(SyncView {
            path: o.path.display().to_string(),
            wrote,
            merged,
            removed,
            kept,
            main_error,
            devices: o
                .vault
                .devices()
                .iter()
                .map(|(id, d)| DeviceView {
                    id: id.clone(),
                    name: d.name.clone(),
                    platform: d.platform.clone(),
                    this_device: *id == me,
                    last_write: d.t.ms,
                })
                .collect(),
            quick_unlock: if check_keyring {
                device::quick_unlock::is_on(&o.vault.header().vault_id).ok()
            } else {
                None
            },
            pin: self.pin_record().is_some(),
            webdav,
            document,
            sftp,
            rekeyed: !o.vault.rekeyed_copies().is_empty(),
            rekeyed_files,
            password_level: self.password_level,
            strong_kdf: strong_kdf(&o.vault),
        })
    }

    // ---- views ----

    pub fn hosts(&self) -> Result<Vec<HostView>> {
        let records = self.records()?;
        let mut out: Vec<HostView> = records
            .iter()
            .filter(|(_, r)| text(r, "kind").as_deref() == Some("host"))
            .map(|(id, r)| {
                let e = model::effective(&records, id);
                let identity = text(&e, "identity").and_then(|i| records.get(&i)).cloned().unwrap_or_default();
                HostView {
                    id: id.clone(),
                    name: text(r, "name").unwrap_or_else(|| id.clone()),
                    address: text(r, "address").or_else(|| text(r, "name")).unwrap_or_default(),
                    port: r.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).unwrap_or(22),
                    user: text(r, "user").or_else(|| text(&identity, "user")).or_else(|| text(&e, "user")),
                    group: text(r, "group"),
                    tags: strings(r, "tags"),
                    notes: text(r, "notes").unwrap_or_default(),
                    color: r.get("color").and_then(Value::as_u64).map_or(0, |c| (c % 8) as u8),
                    os: text(r, "os"),
                    prod: r.get("prod").and_then(Value::as_bool).unwrap_or(false),
                    jump: strings(&e, "jump"),
                    // Same precedence as the connection: own, identity, then groups.
                    key: text(r, "key")
                        .or_else(|| text(&identity, "key"))
                        .or_else(|| text(&e, "key"))
                        .filter(|k| kind_of(&records, k) == Some("key")),
                    has_password: text(r, "password").or_else(|| text(&identity, "password")).is_some(),
                    own_user: text(r, "user"),
                    own_key: text(r, "key"),
                    identity: text(r, "identity"),
                    theme: text(&e, "theme"),
                    own_theme: text(r, "theme"),
                }
            })
            .collect();
        out.sort_by_key(|x| x.name.to_lowercase());
        Ok(out)
    }

    pub fn groups(&self) -> Result<Vec<GroupView>> {
        let records = self.records()?;
        let mut out: Vec<GroupView> = records
            .iter()
            .filter(|(_, r)| text(r, "kind").as_deref() == Some("group"))
            .map(|(id, r)| GroupView {
                id: id.clone(),
                name: text(r, "name").unwrap_or_else(|| id.clone()),
                parent: text(r, "group"),
                user: text(r, "user"),
                key: text(r, "key"),
                identity: text(r, "identity"),
                theme: text(r, "theme"),
            })
            .collect();
        out.sort_by_key(|x| x.name.to_lowercase());
        Ok(out)
    }

    pub fn identities(&self) -> Result<Vec<IdentityView>> {
        let records = self.records()?;
        let mut out: Vec<IdentityView> = records
            .iter()
            .filter(|(_, r)| text(r, "kind").as_deref() == Some("identity"))
            .map(|(id, r)| IdentityView {
                id: id.clone(),
                name: text(r, "name").or_else(|| text(r, "user")).unwrap_or_else(|| id.clone()),
                user: text(r, "user"),
                key: text(r, "key"),
                has_password: text(r, "password").is_some(),
            })
            .collect();
        out.sort_by_key(|x| x.name.to_lowercase());
        Ok(out)
    }

    pub fn keys(&self) -> Result<Vec<KeyView>> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let mut out = Vec::new();
        for (source, local) in [(&o.vault, false), (&o.local, true)] {
            for (id, r) in source.records() {
                if text(&r, "kind").as_deref() != Some("key") {
                    continue;
                }
                let info = text(&r, "private").and_then(|p| keys::import(&p, None).ok()).map(|(_, i)| i);
                out.push(KeyView {
                    id,
                    name: text(&r, "name").unwrap_or_default(),
                    algorithm: info.as_ref().map_or(String::new(), |i| i.algorithm.clone()),
                    fingerprint: info.as_ref().map_or(String::new(), |i| i.fingerprint.clone()),
                    public: text(&r, "public").or(info.as_ref().map(|i| i.public.clone())).unwrap_or_default(),
                    has_passphrase: info.is_some_and(|i| i.encrypted),
                    local,
                });
            }
        }
        out.sort_by_key(|x| x.name.to_lowercase());
        Ok(out)
    }

    pub fn tunnels(&self) -> Result<Vec<TunnelView>> {
        let records = self.records()?;
        let mut out: Vec<TunnelView> = records
            .iter()
            .filter(|(_, r)| text(r, "kind").as_deref() == Some("tunnel"))
            .filter_map(|(id, r)| {
                let rule = sb_core::tunnel::Rule::from_record(r).ok()?;
                Some(TunnelView {
                    id: id.clone(),
                    name: text(r, "name").unwrap_or_default(),
                    host: text(r, "host").unwrap_or_default(),
                    kind: text(r, "type").unwrap_or_default(),
                    bind_address: rule.bind_address,
                    bind_port: rule.bind_port,
                    target_host: rule.target.as_ref().map(|t| t.0.clone()),
                    target_port: rule.target.map(|t| t.1),
                })
            })
            .collect();
        out.sort_by_key(|x| x.name.to_lowercase());
        Ok(out)
    }

    pub fn snippets(&self) -> Result<Vec<SnippetView>> {
        let records = self.records()?;
        let mut out: Vec<SnippetView> = records
            .iter()
            .filter(|(_, r)| text(r, "kind").as_deref() == Some("snippet"))
            .map(|(id, r)| SnippetView {
                id: id.clone(),
                name: text(r, "name").unwrap_or_else(|| id.clone()),
                command: r.get("command").and_then(Value::as_str).unwrap_or_default().to_string(),
                tags: strings(r, "tags"),
                dangerous: r.get("dangerous").and_then(Value::as_bool).unwrap_or(false),
            })
            .collect();
        out.sort_by_key(|x| x.name.to_lowercase());
        Ok(out)
    }

    /// Earlier contents of `path` on `host`, newest first.
    pub fn file_versions(&self, host: &str, path: &str) -> Result<Vec<FileVersionView>> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let mut out: Vec<FileVersionView> = versions_of(&o.local.records(), Some((host, path)))
            .into_iter()
            .map(|(id, saved_at, size)| FileVersionView { id, saved_at, size })
            .collect();
        out.sort_by_key(|v| std::cmp::Reverse(v.saved_at));
        Ok(out)
    }

    pub fn file_version(&self, id: &str) -> Result<String> {
        let o = self.open.as_ref().ok_or(Error::Locked)?;
        let records = o.local.records();
        let r = records.get(id).filter(|r| text(r, "kind").as_deref() == Some("file_version"));
        let r = r.ok_or_else(|| invalid(format!("no file version {id}")))?;
        Ok(r.get("content").and_then(Value::as_str).unwrap_or_default().to_string())
    }

    /// Keep what a save replaced, on this device only (the local vault: encrypted, never synced;
    /// configs hold secrets). The newest `VERSIONS_KEPT` per file stay.
    pub(crate) fn keep_version(
        &mut self,
        host: &str,
        path: &str,
        content: &[u8],
        encoding: &'static encoding_rs::Encoding,
    ) -> Result<()> {
        // A new file had nothing before it. Kept as text (the editor shows it), read as the file was.
        let (text, had_errors) = encoding.decode_without_bom_handling(content);
        if content.is_empty() || had_errors {
            return Ok(());
        }
        let now =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let fields = [
            ("host", Value::from(host)),
            ("path", Value::from(path)),
            ("content", Value::from(text.as_ref())),
            ("saved_at", Value::from(now)),
        ];
        o.local.add("file_version", fields.into_iter().map(|(f, v)| (f.to_string(), v)).collect())?;
        let mut mine = versions_of(&o.local.records(), Some((host, path)));
        mine.sort_by_key(|v| std::cmp::Reverse(v.1));
        for (id, _, _) in mine.into_iter().skip(VERSIONS_KEPT) {
            o.local.delete(&id)?;
        }
        let mut all = versions_of(&o.local.records(), None);
        all.sort_by_key(|v| std::cmp::Reverse(v.1));
        let mut total = 0;
        for (id, _, size) in all {
            total += size;
            if total > VERSIONS_BYTES {
                o.local.delete(&id)?;
            }
        }
        self.persist_local()
    }

    /// Accepted host keys. Deleting one (a reinstalled server) makes the next connection ask again.
    pub fn known_hosts(&self) -> Result<Vec<KnownHostView>> {
        let records = self.records()?;
        let mut out: Vec<KnownHostView> = records
            .iter()
            .filter(|(_, r)| text(r, "kind").as_deref() == Some("known_host"))
            .map(|(id, r)| {
                let k = sb_core::ssh::KnownHost {
                    host: text(r, "host").unwrap_or_default(),
                    key_type: text(r, "key_type").unwrap_or_default(),
                    key: text(r, "key").unwrap_or_default(),
                };
                KnownHostView { id: id.clone(), fingerprint: k.fingerprint(), host: k.host, key_type: k.key_type }
            })
            .collect();
        out.sort_by(|a, b| a.host.cmp(&b.host));
        Ok(out)
    }

    // ---- changes ----

    /// Create (`id` None) or update a record of the synced vault; null clears a field.
    fn write(&mut self, kind: &str, id: Option<&str>, fields: Vec<(&str, Value)>) -> Result<String> {
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let id = match id {
            None => {
                let set = fields.into_iter().filter(|(_, v)| !v.is_null()).map(|(f, v)| (f.to_string(), v)).collect();
                o.vault.add(kind, set)?
            }
            Some(id) => {
                if kind_of(&o.vault.records(), id) != Some(kind) {
                    return Err(invalid(format!("no {kind} {id}")));
                }
                for (f, v) in fields {
                    o.vault.set(id, f, v)?;
                }
                id.to_string()
            }
        };
        self.persist()?;
        Ok(id)
    }

    fn check_ref(records: &model::Records, id: &Option<String>, kind: &str) -> Result<()> {
        match id {
            Some(i) if kind_of(records, i) != Some(kind) => Err(invalid(format!("no {kind} {i}"))),
            _ => Ok(()),
        }
    }

    pub fn save_host(&mut self, h: HostInput) -> Result<String> {
        let records = self.records()?;
        let name = name_ok(&h.name)?;
        let address = h.address.trim();
        if address.is_empty() || address.chars().any(char::is_whitespace) {
            return Err(invalid("an address without spaces is needed"));
        }
        if h.port == Some(0) {
            return Err(invalid("port must be 1 to 65535"));
        }
        Self::check_ref(&records, &h.group, "group")?;
        Self::check_ref(&records, &h.key, "key")?;
        Self::check_ref(&records, &h.identity, "identity")?;
        for j in &h.jump {
            if kind_of(&records, j) != Some("host") || Some(j) == h.id.as_ref() {
                return Err(invalid(format!("bad jump host {j}")));
            }
        }
        tags_ok(&h.tags)?;
        // SSH always sends a user name; OpenSSH would take this computer's login, which differs
        // from device to device (and a phone has none), so the vault keeps one.
        let up = h.group.as_ref().map(|g| model::effective(&records, g)).unwrap_or_default();
        let has_user = |r: Option<&BTreeMap<String, Value>>| r.and_then(|r| text(r, "user")).is_some();
        let identity = h.identity.clone().or_else(|| text(&up, "identity"));
        if opt(h.user.clone()).is_null() && !has_user(identity.and_then(|i| records.get(&i))) && !has_user(Some(&up)) {
            return Err(invalid("a user is needed: on the host, its identity or its group"));
        }
        let mut fields = vec![
            ("name", Value::String(name)),
            ("address", Value::String(address.to_string())),
            ("port", h.port.map_or(Value::Null, Value::from)),
            ("user", opt(h.user)),
            ("group", opt(h.group)),
            ("tags", if h.tags.is_empty() { Value::Null } else { Value::from(h.tags) }),
            ("notes", opt(Some(h.notes))),
            ("color", Value::from(h.color % 8)),
            ("os", opt(h.os)),
            ("prod", if h.prod { Value::Bool(true) } else { Value::Null }),
            ("jump", if h.jump.is_empty() { Value::Null } else { Value::from(h.jump) }),
            ("key", opt(h.key)),
            ("identity", opt(h.identity)),
            ("theme", opt(h.theme)),
        ];
        fields.extend(password_field(h.password, h.clear_password));
        self.write("host", h.id.as_deref(), fields)
    }

    pub fn save_identity(&mut self, i: IdentityInput) -> Result<String> {
        let records = self.records()?;
        let name = name_ok(&i.name)?;
        Self::check_ref(&records, &i.key, "key")?;
        let mut fields = vec![("name", Value::String(name)), ("user", opt(i.user)), ("key", opt(i.key))];
        fields.extend(password_field(i.password, i.clear_password));
        self.write("identity", i.id.as_deref(), fields)
    }

    pub fn save_group(&mut self, g: GroupInput) -> Result<String> {
        let records = self.records()?;
        let name = name_ok(&g.name)?;
        Self::check_ref(&records, &g.parent, "group")?;
        Self::check_ref(&records, &g.key, "key")?;
        Self::check_ref(&records, &g.identity, "identity")?;
        // Not under itself or one of its own subgroups (the core stops at a cycle, but the
        // inheritance would then silently end there).
        let mut up = g.parent.clone();
        for _ in 0..64 {
            let Some(p) = up else { break };
            if Some(&p) == g.id.as_ref() {
                return Err(invalid("a group cannot be inside itself"));
            }
            up = records.get(&p).and_then(|r| text(r, "group"));
        }
        let fields = vec![
            ("name", Value::String(name)),
            ("group", opt(g.parent)),
            ("user", opt(g.user)),
            ("key", opt(g.key)),
            ("identity", opt(g.identity)),
            ("theme", opt(g.theme)),
        ];
        self.write("group", g.id.as_deref(), fields)
    }

    /// Move a host to a group (None: no group), keeping everything else as it is.
    pub fn move_host(&mut self, id: &str, group: Option<String>) -> Result<()> {
        Self::check_ref(&self.records()?, &group, "group")?;
        self.write("host", Some(id), vec![("group", opt(group))]).map(|_| ())
    }

    /// The host's own terminal scheme (None: its group's or this device's), the rest as it is.
    pub fn set_host_theme(&mut self, id: &str, theme: Option<String>) -> Result<()> {
        self.write("host", Some(id), vec![("theme", opt(theme))]).map(|_| ())
    }

    /// A copy of a host under a new name: every field it has of its own (password included).
    pub fn duplicate_host(&mut self, id: &str, name: &str) -> Result<String> {
        let name = name_ok(name)?;
        let records = self.records()?;
        let r = records.get(id).filter(|r| text(r, "kind").as_deref() == Some("host"));
        let r = r.ok_or_else(|| invalid(format!("no host {id}")))?;
        let mut fields: Vec<(&str, Value)> = r
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "kind" | "name"))
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect();
        fields.push(("name", Value::String(name)));
        self.write("host", None, fields)
    }

    /// Log in to `host` with `key` from now on (after sending the key to it).
    pub fn set_host_key(&mut self, host: &str, key: &str) -> Result<()> {
        Self::check_ref(&self.records()?, &Some(key.to_string()), "key")?;
        self.write("host", Some(host), vec![("key", Value::String(key.to_string()))]).map(|_| ())
    }

    /// The command is kept exactly as typed (spaces and line breaks are part of it).
    pub fn save_snippet(&mut self, s: SnippetInput) -> Result<String> {
        let name = name_ok(&s.name)?;
        if s.command.trim().is_empty() {
            return Err(invalid("a command is needed"));
        }
        tags_ok(&s.tags)?;
        let fields = vec![
            ("name", Value::String(name)),
            ("command", Value::String(s.command)),
            ("tags", if s.tags.is_empty() { Value::Null } else { Value::from(s.tags) }),
            ("dangerous", if s.dangerous { Value::Bool(true) } else { Value::Null }),
        ];
        self.write("snippet", s.id.as_deref(), fields)
    }

    pub fn save_tunnel(&mut self, t: TunnelInput) -> Result<String> {
        let records = self.records()?;
        let name = name_ok(&t.name)?;
        if kind_of(&records, &t.host) != Some("host") {
            return Err(invalid(format!("no host {}", t.host)));
        }
        let fields = vec![
            ("name", Value::String(name)),
            ("host", Value::String(t.host)),
            ("type", Value::String(t.kind)),
            ("bind_address", opt(t.bind_address)),
            ("bind_port", Value::from(t.bind_port)),
            ("target_host", opt(t.target_host)),
            ("target_port", t.target_port.map_or(Value::Null, Value::from)),
        ];
        // The core's own parser is the validation.
        let probe: BTreeMap<String, Value> = fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
        sb_core::tunnel::Rule::from_record(&probe).map_err(|e| invalid(e.to_string()))?;
        self.write("tunnel", t.id.as_deref(), fields)
    }

    fn add_key(&mut self, name: &str, private: &str, public: &str, local: bool) -> Result<KeyView> {
        let name = name_ok(name)?;
        let fields = vec![
            ("name".to_string(), Value::String(name)),
            ("private".to_string(), Value::String(private.to_string())),
            ("public".to_string(), Value::String(public.to_string())),
        ];
        let id = {
            let o = self.open.as_mut().ok_or(Error::Locked)?;
            if local { o.local.add("key", fields)? } else { o.vault.add("key", fields)? }
        };
        self.persist()?;
        self.keys()?.into_iter().find(|k| k.id == id).ok_or_else(|| invalid("key not stored"))
    }

    pub fn generate_key(&mut self, name: &str, kind: &str, bits: Option<usize>, local: bool) -> Result<KeyView> {
        let (private, info) = keys::generate(kind, bits, name, None).map_err(invalid)?;
        self.add_key(name, &private, &info.public, local)
    }

    /// An OpenSSH or PuTTY private key, as the user pasted or picked it.
    pub fn import_key(&mut self, name: &str, text: &str, passphrase: Option<&str>, local: bool) -> Result<KeyView> {
        let (private, info) = keys::import(text, passphrase).map_err(invalid)?;
        self.add_key(name, &private, &info.public, local)
    }

    /// Delete a record of either vault.
    pub fn delete(&mut self, id: &str) -> Result<()> {
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        if o.local.records().contains_key(id) {
            o.local.delete(id)?;
        } else {
            o.vault.delete(id)?;
        }
        self.persist()
    }

    pub fn import_ssh_config(&mut self, config: &Path, home: &Path) -> Result<Imported> {
        // Nothing to import: said so, and no empty group is made.
        if !config.is_file() {
            return Err(invalid(format!("there is no {} on this computer", config.display())));
        }
        let parsed = ssh_config::parse(config, home);
        let mut warnings = parsed.warnings.clone();
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let summary = ssh_config::import(&mut o.vault, &parsed, &mut warnings)?;
        self.persist()?;
        Ok(Imported { summary, warnings })
    }

    /// Hosts saved in another SSH client on this computer (`putty`, `mobaxterm`, `securecrt`),
    /// into a group named after it. Importing again adds only what is new.
    pub fn import_client(&mut self, client: &str, home: &Path) -> Result<Imported> {
        let parsed = client_hosts(client, home)?;
        let mut warnings = parsed.warnings.clone();
        let group = match client {
            "putty" => "PuTTY",
            "mobaxterm" => "MobaXterm",
            _ => "SecureCRT",
        };
        let o = self.open.as_mut().ok_or(Error::Locked)?;
        let summary = ssh_config::import_into(&mut o.vault, group, &parsed, &mut warnings)?;
        self.persist()?;
        Ok(Imported { summary, warnings })
    }
}

/// Where each client keeps its sessions on this system, read.
fn client_hosts(client: &str, home: &Path) -> Result<ssh_config::Parsed> {
    let appdata =
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let missing = |what: &str, at: &Path| invalid(format!("no {what} found on this computer ({})", at.display()));
    match client {
        "putty" if cfg!(windows) => {
            // Its sessions live in the registry: exported to a file with Windows' own tool.
            let key = r"HKCU\Software\SimonTatham\PuTTY\Sessions";
            let out = std::env::temp_dir().join(format!("omnimea-putty-{}.reg", std::process::id()));
            let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
            let mut cmd = std::process::Command::new(root.join("System32").join("reg.exe"));
            cmd.args(["export", key]).arg(&out).arg("/y");
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // no console window
            let ok = cmd.output().is_ok_and(|o| o.status.success());
            let body = std::fs::read(&out);
            let _ = std::fs::remove_file(&out);
            match (ok, body) {
                (true, Ok(b)) => Ok(clients::putty_reg(&clients::text(&b))),
                _ => Err(missing("PuTTY sessions", Path::new(key))),
            }
        }
        "putty" => {
            let dir = home.join(".putty").join("sessions");
            if !dir.is_dir() {
                return Err(missing("PuTTY sessions", &dir));
            }
            Ok(clients::putty_dir(&dir))
        }
        "mobaxterm" => {
            let at = [
                appdata.join("MobaXterm").join("MobaXterm.ini"),
                home.join("Documents").join("MobaXterm").join("MobaXterm.ini"),
            ];
            let ini = at.iter().find(|p| p.is_file()).ok_or_else(|| missing("MobaXterm.ini", &at[0]))?;
            Ok(clients::mobaxterm(&clients::text(&std::fs::read(ini)?), home))
        }
        "securecrt" => {
            let config = if cfg!(windows) {
                appdata.join("VanDyke").join("Config")
            } else if cfg!(target_os = "macos") {
                home.join("Library").join("Application Support").join("VanDyke").join("SecureCRT").join("Config")
            } else {
                home.join(".vandyke").join("SecureCRT").join("Config")
            };
            let dir = config.join("Sessions");
            if !dir.is_dir() {
                return Err(missing("SecureCRT sessions", &dir));
            }
            Ok(clients::securecrt(&dir))
        }
        _ => Err(invalid(format!("unknown client {client}"))),
    }
}

#[cfg(test)]
mod tests;
