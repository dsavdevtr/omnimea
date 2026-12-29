//! The window (desktop and mobile). Every command is one call into sb-app, where the logic and
//! its tests live; the names and arguments match app/src/api/tauri.ts.

use sb_app::{
    AcpAgentInfo, AcpEvent, AcpSavedSession, AgentKind, AgentProbe, App, DocumentInput, EntryView, Error,
    FileVersionView, FilesOpened, GitCheckpoint, GitDiffResult, GitRepoInfo, GroupInput, GroupView, HandoffReq,
    HostInput, HostView, IdentityInput, IdentityView, Imported, KeyView, KnownHostView, Opened, PaneCapture, QuickRun,
    QuickRunReq, Runtime, SearchView, SftpCopyInput, SnippetInput, SnippetView, SpawnSessionReq, StatusView, SyncView,
    TermEvent, TextFile, TmuxPane, TreeCopied, TunnelInput, TunnelStatus, TunnelView, WebDavInput,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use zeroize::Zeroizing;

#[cfg(target_os = "android")]
mod background;
#[cfg(target_os = "android")]
mod document;
#[cfg(target_os = "android")]
mod quick_unlock;

// Freed memory is wiped: decrypted records do not outlive a lock in the heap.
#[global_allocator]
static WIPE: sbvault::WipeOnFree = sbvault::WipeOnFree;

struct Core {
    app: Mutex<App>,
    rt: Runtime,
}

type R<T> = Result<T, Error>;

fn app(core: &Core) -> MutexGuard<'_, App> {
    core.app.lock().unwrap_or_else(|e| e.into_inner())
}

/// Vault work blocks (key derivation, RSA keys, writing with fsync, waiting for the vault): the
/// worker hands its other tasks, the terminals among them, to the rest of the runtime meanwhile.
fn with_app<T>(core: &Core, f: impl FnOnce(&mut App) -> T) -> T {
    blocking(|| f(&mut app(core)))
}

/// Tauri's runtime is multi-threaded, as `block_in_place` needs.
fn blocking<T>(f: impl FnOnce() -> T) -> T {
    tokio::task::block_in_place(f)
}

fn guard<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Locking after some time in the background with no connection open (phones; background.rs).
/// The window sends the setting at start and when it changes: minutes, None for never.
#[derive(Default)]
struct AutoLock {
    minutes: Mutex<Option<u32>>,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    hidden_since: Mutex<Option<std::time::SystemTime>>,
    /// The app sent the user to a file picker: going to the background then is not leaving.
    picking: std::sync::atomic::AtomicBool,
}

/// Run a file picker of the system (another app on phones) without the auto-lock counting it.
async fn picking<T>(handle: &AppHandle, pick: impl Future<Output = T>) -> T {
    let auto = handle.state::<AutoLock>();
    auto.picking.store(true, std::sync::atomic::Ordering::SeqCst);
    let r = pick.await;
    auto.picking.store(false, std::sync::atomic::Ordering::SeqCst);
    r
}

/// Whether the time is up. Wall-clock time, so a phone's sleep counts (Instant stops during it).
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn due(since: Option<std::time::SystemTime>, minutes: Option<u32>, now: std::time::SystemTime) -> bool {
    match (since, minutes) {
        (Some(s), Some(m)) => now.duration_since(s).unwrap_or_default().as_secs() >= 60 * u64::from(m),
        _ => false,
    }
}

/// The window in front, beside another one, or out of sight (`sb_core::pace`).
#[tauri::command]
fn set_pace(pace: sb_core::pace::Pace) {
    sb_core::pace::set(pace);
}

/// Android: what is open as the user counts it, for the notification: the core's own count has the
/// connections kept for a host's menu and for reopened chats too.
#[tauri::command]
#[allow(unused_variables)]
fn set_shown(app: AppHandle, chats: u32, terminals: u32, files: u32) {
    #[cfg(target_os = "android")]
    background::shown(&app, chats, terminals, files);
}

#[tauri::command]
fn set_auto_lock(auto: State<'_, AutoLock>, minutes: Option<u32>) {
    *guard(&auto.minutes) = minutes;
}

fn home() -> R<PathBuf> {
    // A phone: its shared storage (Download, DCIM...), not the app's private folder.
    if cfg!(target_os = "android") {
        return Ok(PathBuf::from("/storage/emulated/0"));
    }
    std::env::home_dir().ok_or_else(|| Error::Invalid("no home directory".into()))
}

/// The key file is read here, from the path the dialog gave: any size, never through the webview.
fn keyfile(path: Option<String>) -> R<Option<Zeroizing<Vec<u8>>>> {
    Ok(path.map(std::fs::read).transpose()?.map(Zeroizing::new))
}

// shortcut: macOS has no /etc/hostname, so its devices are named "this device"; ask the OS
// (gethostname) if that matters.
fn device_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "this device".into())
}

// ---- the vault ----

#[tauri::command]
async fn status(core: State<'_, Core>) -> R<StatusView> {
    Ok(with_app(&core, |a| a.status()))
}

#[tauri::command]
async fn pick_vault(handle: AppHandle, mode: String) -> R<Option<String>> {
    let dialog = handle.dialog().file().add_filter("Omnimea", &["omnimea", "sbvault"]);
    let picked = blocking(|| {
        if mode == "create" {
            dialog.set_file_name("personal.omnimea").blocking_save_file()
        } else {
            dialog.blocking_pick_file()
        }
    });
    Ok(picked.and_then(|p| p.into_path().ok()).map(|p| p.display().to_string()))
}

#[tauri::command]
async fn pick_keyfile(handle: AppHandle) -> R<Option<String>> {
    let picked = picking(&handle, async { blocking(|| handle.dialog().file().blocking_pick_file()) }).await;
    Ok(picked.and_then(|p| p.into_path().ok()).map(|p| p.display().to_string()))
}

#[tauri::command]
async fn unlock(core: State<'_, Core>, path: String, password: String, keyfile: Option<String>) -> R<Opened> {
    let (password, keyfile) = (Zeroizing::new(password), self::keyfile(keyfile)?);
    with_app(&core, |a| a.unlock(Path::new(&path), &password, keyfile.as_deref().map(Vec::as_slice)))
}

#[tauri::command]
async fn unlock_quick(core: State<'_, Core>, path: String) -> R<Option<Opened>> {
    blocking(|| sb_app::unlock_quick_unlocked(&core.app, Path::new(&path)))
}

#[tauri::command]
async fn quick_start(handle: AppHandle, core: State<'_, Core>) -> R<Opened> {
    let dir = data_dir(&handle).map_err(|e| Error::Invalid(e.to_string()))?.join("vaults");
    std::fs::create_dir_all(&dir)?;
    let mut path = dir.join("personal.omnimea");
    if path.exists() {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        path = dir.join(format!("personal-{n}.omnimea"));
    }
    with_app(&core, |a| a.quick_start(&path))
}

#[tauri::command]
async fn unlock_quick_start(core: State<'_, Core>, path: String) -> R<Option<Opened>> {
    with_app(&core, |a| a.unlock_quick_start(Path::new(&path)))
}

#[tauri::command]
async fn promote_quick_start(core: State<'_, Core>, password: String, keyfile: Option<String>) -> R<String> {
    let (password, keyfile) = (Zeroizing::new(password), self::keyfile(keyfile)?);
    Ok(with_app(&core, |a| a.promote_quick_start(&password, keyfile.as_deref().map(Vec::as_slice)))?.to_string())
}

#[tauri::command]
async fn unlock_pin(core: State<'_, Core>, pin: String) -> R<Opened> {
    let pin = Zeroizing::new(pin);
    with_app(&core, |a| a.unlock_pin(&pin))
}

#[tauri::command]
async fn set_pin(core: State<'_, Core>, pin: Option<String>) -> R<()> {
    let pin = pin.map(Zeroizing::new);
    with_app(&core, |a| a.set_pin(pin.as_deref().map(String::as_str)))
}

#[tauri::command]
async fn quick_unlock_on(path: String) -> R<bool> {
    Ok(blocking(|| sb_app::quick_unlock_on_unlocked(Path::new(&path))))
}

#[tauri::command]
async fn recover(
    core: State<'_, Core>,
    path: String,
    phrase: String,
    password: String,
    keyfile: Option<String>,
) -> R<Opened> {
    let (phrase, password, keyfile) = (Zeroizing::new(phrase), Zeroizing::new(password), self::keyfile(keyfile)?);
    with_app(&core, |a| a.recover(Path::new(&path), &phrase, &password, keyfile.as_deref().map(Vec::as_slice)))
}

#[tauri::command]
async fn create(
    core: State<'_, Core>,
    path: String,
    password: String,
    keyfile: Option<String>,
    strong: Option<bool>,
) -> R<String> {
    let (password, keyfile) = (Zeroizing::new(password), self::keyfile(keyfile)?);
    let (path, key, strong) = (Path::new(&path), keyfile.as_deref().map(Vec::as_slice), strong.unwrap_or(false));
    Ok(with_app(&core, |a| a.create_with(path, &password, key, strong))?.to_string())
}

/// How hard a new master password is to guess, while it is typed.
#[tauri::command]
async fn password_strength(password: String, strong: bool) -> R<sb_core::password::Strength> {
    let password = Zeroizing::new(password);
    Ok(blocking(|| sb_core::password::strength(&password, strong)))
}

/// A random passphrase to use as the master password.
#[tauri::command]
async fn suggest_password() -> R<String> {
    Ok(sbvault::passphrase().to_string())
}

/// Revoke devices: a new data key, master password and recovery phrase (returned, shown once).
#[tauri::command]
async fn rekey(
    core: State<'_, Core>,
    revoke: Vec<String>,
    password: String,
    keyfile: Option<String>,
    strong: Option<bool>,
) -> R<String> {
    let (password, keyfile) = (Zeroizing::new(password), self::keyfile(keyfile)?);
    let key = keyfile.as_deref().map(Vec::as_slice);
    Ok(with_app(&core, |a| a.rekey_with(&revoke, &password, key, strong))?.to_string())
}

/// The vault got a new key on another device: open that copy with the new password.
#[tauri::command]
async fn reopen(core: State<'_, Core>, password: String, keyfile: Option<String>) -> R<Opened> {
    let (password, keyfile) = (Zeroizing::new(password), self::keyfile(keyfile)?);
    with_app(&core, |a| a.reopen(&password, keyfile.as_deref().map(Vec::as_slice)))
}

/// The copies that claim a new key are not the user's: never taken again, then a sync.
#[tauri::command]
async fn not_mine(core: State<'_, Core>) -> R<SyncView> {
    with_app(&core, |a| a.not_mine())?;
    blocking(|| sb_app::sync_all(&core.app))
}

/// The data key is dropped first, so no new connection starts; then every connection ends.
#[tauri::command]
async fn lock(core: State<'_, Core>) -> R<()> {
    with_app(&core, |a| a.lock());
    core.rt.close_all().await;
    Ok(())
}

/// This device's WebDAV copy of the vault (None: stop using one), then a sync.
#[tauri::command]
async fn set_webdav(core: State<'_, Core>, input: Option<WebDavInput>) -> R<SyncView> {
    with_app(&core, |a| a.set_webdav(input))?;
    blocking(|| sb_app::sync_all(&core.app))
}

/// Trust the certificate the WebDAV server showed (a self-signed one), then a sync.
#[tauri::command]
async fn trust_webdav_cert(core: State<'_, Core>, cert: String) -> R<SyncView> {
    with_app(&core, |a| a.trust_webdav_cert(&cert))?;
    blocking(|| sb_app::sync_all(&core.app))
}

/// A new device opens its vault from WebDAV.
#[tauri::command]
async fn open_webdav(
    core: State<'_, Core>,
    input: WebDavInput,
    password: String,
    keyfile: Option<String>,
) -> R<Opened> {
    let (password, keyfile) = (Zeroizing::new(password), self::keyfile(keyfile)?);
    blocking(|| sb_app::open_webdav(&core.app, input, &password, keyfile.as_deref().map(Vec::as_slice)))
}

/// Where a new vault goes when there is no file dialog to ask (phones): this app's own folder.
#[tauri::command]
async fn app_vault_path(handle: AppHandle, name: String) -> R<String> {
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ')).collect();
    let name = if name.trim().is_empty() { "personal".to_string() } else { name.trim().to_string() };
    let dir = data_dir(&handle).map_err(|e| Error::Invalid(e.to_string()))?.join("vaults");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{name}.omnimea")).display().to_string())
}

#[tauri::command]
async fn sync_status(core: State<'_, Core>) -> R<SyncView> {
    blocking(|| sb_app::sync_status(&core.app))
}

#[tauri::command]
async fn sync(handle: AppHandle, core: State<'_, Core>) -> R<SyncView> {
    core.rt.sync_sftp(&core.app).await;
    sync_now(&handle, &core)
}

#[tauri::command]
async fn share_vault(handle: AppHandle, core: State<'_, Core>) -> R<Option<String>> {
    let src = with_app(&core, |a| a.export_path())?;
    let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("personal.omnimea").to_string();
    #[cfg(target_os = "android")]
    {
        let dir = handle.path().cache_dir().unwrap_or_else(|_| std::env::temp_dir()).join("omnimea-share");
        std::fs::create_dir_all(&dir)?;
        let dst = dir.join(safe_name(&name));
        std::fs::copy(&src, &dst)?;
        picking(&handle, document::share_file(&handle, &dst)).await?;
        Ok(Some(dst.display().to_string()))
    }
    #[cfg(not(target_os = "android"))]
    {
        let dialog = handle.dialog().file().add_filter("Omnimea", &["omnimea", "sbvault"]).set_file_name(&name);
        let picked = blocking(|| dialog.blocking_save_file());
        if let Some(p) = picked.and_then(|p| p.into_path().ok()) {
            std::fs::copy(&src, &p)?;
            return Ok(Some(p.display().to_string()));
        }
        Ok(None)
    }
}

/// This device's copy on a vault host over SFTP (None: stop using it), then a sync.
#[tauri::command]
async fn set_sftp_copy(handle: AppHandle, core: State<'_, Core>, input: Option<SftpCopyInput>) -> R<SyncView> {
    with_app(&core, |a| a.set_sftp_copy(input))?;
    core.rt.sync_sftp(&core.app).await;
    sync_now(&handle, &core)
}

/// The file of another app first (phones), then the folder and WebDAV. The network parts run
/// without the app's lock (sb_app::sync_webdav).
fn sync_now(handle: &AppHandle, core: &Core) -> R<SyncView> {
    #[cfg(target_os = "android")]
    if let Ok(Some(uri)) = with_app(core, |a| a.document()) {
        let doc = document::document(handle, uri);
        blocking(|| sb_app::sync_document(&core.app, &doc));
    }
    #[cfg(not(target_os = "android"))]
    let _ = handle;
    blocking(|| sb_app::sync_all(&core.app))
}

/// A phone: the vault file of another app (Nextcloud, a Syncthing folder) through the system's
/// file picker; None when the user backed out.
#[tauri::command]
async fn pick_document(handle: AppHandle) -> R<Option<DocumentInput>> {
    #[cfg(target_os = "android")]
    return picking(&handle, document::pick(&handle)).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = handle;
        Err(Error::Invalid("files of other apps are for phones; use the folder of the sync app".into()))
    }
}

/// This device's file of another app (None: stop using it), then a sync.
#[tauri::command]
async fn set_document(handle: AppHandle, core: State<'_, Core>, input: Option<DocumentInput>) -> R<SyncView> {
    with_app(&core, |a| a.set_document(input))?;
    sync_now(&handle, &core)
}

/// A new phone opens its vault from the file of another app.
#[tauri::command]
async fn open_document(
    handle: AppHandle,
    core: State<'_, Core>,
    input: DocumentInput,
    password: String,
    keyfile: Option<String>,
) -> R<Opened> {
    let (password, keyfile) = (Zeroizing::new(password), self::keyfile(keyfile)?);
    #[cfg(target_os = "android")]
    {
        let doc = document::document(&handle, input.uri.clone());
        blocking(|| sb_app::open_document(&core.app, &doc, input, &password, keyfile.as_deref().map(Vec::as_slice)))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (handle, core, input, password, keyfile);
        Err(Error::Invalid("files of other apps are for phones".into()))
    }
}

/// What became of a file handed over by another app: the path to open, or None when it was
/// merged into the open vault.
#[derive(Serialize)]
struct Received {
    path: Option<String>,
}

/// A vault file handed over with "Open with" or "Share" (phones); None when there is none.
#[tauri::command]
async fn received(handle: AppHandle, core: State<'_, Core>) -> R<Option<Received>> {
    #[cfg(target_os = "android")]
    {
        let Some(bytes) = document::received(&handle).await? else { return Ok(None) };
        Ok(Some(Received { path: with_app(&core, |a| a.receive(&bytes))? }))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (handle, core);
        Ok(None)
    }
}

#[tauri::command]
async fn set_quick_unlock(core: State<'_, Core>, on: bool) -> R<()> {
    blocking(|| sb_app::set_quick_unlock_unlocked(&core.app, on))
}

#[tauri::command]
async fn import_ssh_config(core: State<'_, Core>) -> R<Imported> {
    let home = home()?;
    with_app(&core, |a| a.import_ssh_config(&home.join(".ssh").join("config"), &home))
}

/// `client`: putty, mobaxterm or securecrt.
#[tauri::command]
async fn import_client(core: State<'_, Core>, client: String) -> R<Imported> {
    let home = home()?;
    with_app(&core, |a| a.import_client(&client, &home))
}

// ---- records ----

#[tauri::command]
async fn hosts(core: State<'_, Core>) -> R<Vec<HostView>> {
    with_app(&core, |a| a.hosts())
}

#[tauri::command]
async fn groups(core: State<'_, Core>) -> R<Vec<GroupView>> {
    with_app(&core, |a| a.groups())
}

#[tauri::command]
async fn keys(core: State<'_, Core>) -> R<Vec<KeyView>> {
    with_app(&core, |a| a.keys())
}

#[tauri::command]
async fn tunnels(core: State<'_, Core>) -> R<Vec<TunnelView>> {
    with_app(&core, |a| a.tunnels())
}

#[tauri::command]
async fn known_hosts(core: State<'_, Core>) -> R<Vec<KnownHostView>> {
    with_app(&core, |a| a.known_hosts())
}

#[tauri::command]
async fn identities(core: State<'_, Core>) -> R<Vec<IdentityView>> {
    with_app(&core, |a| a.identities())
}

#[tauri::command]
async fn save_identity(core: State<'_, Core>, input: IdentityInput) -> R<String> {
    with_app(&core, |a| a.save_identity(input))
}

#[tauri::command]
async fn snippets(core: State<'_, Core>) -> R<Vec<SnippetView>> {
    with_app(&core, |a| a.snippets())
}

#[tauri::command]
async fn save_snippet(core: State<'_, Core>, input: SnippetInput) -> R<String> {
    with_app(&core, |a| a.save_snippet(input))
}

#[tauri::command]
async fn save_host(core: State<'_, Core>, input: HostInput) -> R<String> {
    with_app(&core, |a| a.save_host(input))
}

#[tauri::command]
async fn save_group(core: State<'_, Core>, input: GroupInput) -> R<String> {
    with_app(&core, |a| a.save_group(input))
}

#[tauri::command]
async fn save_tunnel(core: State<'_, Core>, input: TunnelInput) -> R<String> {
    with_app(&core, |a| a.save_tunnel(input))
}

/// A running tunnel stops before its record goes.
#[tauri::command]
async fn move_host(core: State<'_, Core>, id: String, group: Option<String>) -> R<()> {
    with_app(&core, |a| a.move_host(&id, group))
}

#[tauri::command]
async fn set_host_theme(core: State<'_, Core>, id: String, theme: Option<String>) -> R<()> {
    with_app(&core, |a| a.set_host_theme(&id, theme))
}

#[tauri::command]
async fn duplicate_host(core: State<'_, Core>, id: String, name: String) -> R<String> {
    with_app(&core, |a| a.duplicate_host(&id, &name))
}

#[tauri::command]
async fn delete_record(core: State<'_, Core>, id: String) -> R<()> {
    core.rt.stop_tunnel(&id).await?;
    with_app(&core, |a| a.delete(&id))
}

#[tauri::command]
async fn generate_key(
    core: State<'_, Core>,
    name: String,
    kind: String,
    bits: Option<usize>,
    local: bool,
) -> R<KeyView> {
    with_app(&core, |a| a.generate_key(&name, &kind, bits, local))
}

#[tauri::command]
async fn import_key(
    core: State<'_, Core>,
    name: String,
    text: String,
    passphrase: Option<String>,
    local: bool,
) -> R<KeyView> {
    let (text, passphrase) = (Zeroizing::new(text), passphrase.map(Zeroizing::new));
    with_app(&core, |a| a.import_key(&name, &text, passphrase.as_deref().map(String::as_str), local))
}

// ---- tunnels and terminals ----

/// ssh-copy-id: the vault key into the host's ~/.ssh/authorized_keys.
#[tauri::command]
async fn copy_id(
    core: State<'_, Core>,
    host: String,
    key: String,
    accept: Vec<(String, String)>,
    use_it: bool,
) -> R<bool> {
    core.rt.copy_id(&core.app, &host, &key, &accept, "~/.ssh/authorized_keys", use_it).await
}

#[tauri::command]
async fn start_tunnel(core: State<'_, Core>, id: String, accept: Vec<(String, String)>) -> R<TunnelStatus> {
    core.rt.start_tunnel(&core.app, &id, &accept).await
}

#[tauri::command]
async fn stop_tunnel(core: State<'_, Core>, id: String) -> R<()> {
    core.rt.stop_tunnel(&id).await
}

#[tauri::command]
async fn tunnel_status(core: State<'_, Core>) -> R<Vec<TunnelStatus>> {
    Ok(core.rt.tunnel_status().await)
}

#[tauri::command]
async fn open_terminal(
    core: State<'_, Core>,
    host: String,
    accept: Vec<(String, String)>,
    cols: u32,
    rows: u32,
    events: Channel<TermEvent>,
) -> R<u64> {
    core.rt
        .open_terminal(&core.app, &host, &accept, (cols, rows), move |e| {
            let _ = events.send(e);
        })
        .await
}

/// A shell on this computer (desktops).
#[tauri::command]
async fn open_local_terminal(core: State<'_, Core>, cols: u32, rows: u32, events: Channel<TermEvent>) -> R<u64> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    return core.rt.open_local_terminal((cols, rows), move |e| {
        let _ = events.send(e);
    });
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (core, cols, rows, events);
        Err(Error::Invalid("the local terminal is for computers".into()))
    }
}

/// This computer's shell history files as (file name, the end of its text): the local terminal's
/// hints. None on phones.
#[tauri::command]
async fn local_shell_history() -> R<Vec<(String, String)>> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    return Ok(Vec::new());
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        use std::io::{Read, Seek, SeekFrom};
        const TAIL: u64 = 256 * 1024;
        let mut files = Vec::new();
        if let Some(home) = std::env::home_dir() {
            for f in [".bash_history", ".zsh_history", ".local/share/fish/fish_history"] {
                files.push((f.to_string(), home.join(f)));
            }
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let p =
                std::path::Path::new(&appdata).join(r"Microsoft\Windows\PowerShell\PSReadLine\ConsoleHost_history.txt");
            files.push(("ConsoleHost_history.txt".to_string(), p));
        }
        let mut out = Vec::new();
        for (name, path) in files {
            let Ok(mut file) = std::fs::File::open(&path) else { continue };
            let len = file.metadata().map(|m| m.len()).unwrap_or(0);
            let skip = len.saturating_sub(TAIL);
            let mut bytes = Vec::new();
            if file.seek(SeekFrom::Start(skip)).and_then(|_| file.read_to_end(&mut bytes)).is_err() {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            // Started mid-file: the first line is cut.
            let text = if skip > 0 { text.split_once('\n').map_or("", |(_, rest)| rest) } else { &text };
            out.push((name, text.to_string()));
        }
        Ok(out)
    }
}

#[tauri::command]
async fn write_terminal(core: State<'_, Core>, id: u64, bytes: Vec<u8>) -> R<()> {
    core.rt.write(id, &bytes).await
}

#[tauri::command]
async fn resize_terminal(core: State<'_, Core>, id: u64, cols: u32, rows: u32) -> R<()> {
    core.rt.resize(id, cols, rows).await
}

#[tauri::command]
async fn close_terminal(core: State<'_, Core>, id: u64) -> R<()> {
    core.rt.close_terminal(id).await
}

// ---- tmux AI agents ----

#[tauri::command]
async fn tmux_list(core: State<'_, Core>, id: u64) -> R<Vec<TmuxPane>> {
    core.rt.tmux_list(id).await
}

#[tauri::command]
async fn tmux_capture(core: State<'_, Core>, id: u64, pane_id: String, lines: Option<u32>) -> R<PaneCapture> {
    core.rt.tmux_capture(id, &pane_id, lines.unwrap_or(600)).await
}

#[tauri::command]
async fn tmux_send(core: State<'_, Core>, id: u64, pane_id: String, text: String, submit: bool) -> R<()> {
    core.rt.tmux_send(id, &pane_id, &text, submit).await
}

#[tauri::command]
async fn tmux_send_key(core: State<'_, Core>, id: u64, pane_id: String, key: String) -> R<()> {
    core.rt.tmux_send_key(id, &pane_id, &key).await
}

#[tauri::command]
async fn tmux_send_keys(core: State<'_, Core>, id: u64, pane_id: String, keys: Vec<String>) -> R<()> {
    core.rt.tmux_send_keys(id, &pane_id, &keys).await
}

#[tauri::command]
async fn tmux_probe_agent(
    core: State<'_, Core>,
    id: u64,
    pane_id: String,
    agent: AgentKind,
    cwd: String,
    model_hint: Option<String>,
) -> R<AgentProbe> {
    core.rt.tmux_probe_agent(id, &pane_id, agent, &cwd, model_hint.as_deref().unwrap_or("")).await
}

#[tauri::command]
async fn tmux_repo_info(core: State<'_, Core>, id: u64, dir: String) -> R<GitRepoInfo> {
    core.rt.tmux_repo_info(id, &dir).await
}

#[tauri::command]
async fn tmux_spawn(core: State<'_, Core>, id: u64, req: SpawnSessionReq) -> R<TmuxPane> {
    core.rt.tmux_spawn(id, &req).await
}

#[tauri::command]
async fn quick_run(core: State<'_, Core>, id: u64, req: QuickRunReq) -> R<QuickRun> {
    core.rt.quick_run(id, &req).await
}

#[tauri::command]
async fn quick_close(core: State<'_, Core>, id: u64, pane_id: String) -> R<()> {
    core.rt.quick_close(id, &pane_id).await
}

#[tauri::command]
async fn tmux_git_diff(core: State<'_, Core>, id: u64, dir: String) -> R<GitDiffResult> {
    core.rt.tmux_git_diff(id, &dir).await
}

#[tauri::command]
async fn tmux_focus_client(
    core: State<'_, Core>,
    id: u64,
    session_name: String,
    window_index: u32,
    pane_id: String,
    cols: u16,
    rows: u16,
) -> R<bool> {
    core.rt.tmux_focus_client(id, &session_name, window_index, &pane_id, cols, rows).await
}

#[tauri::command]
async fn tmux_kill_session(core: State<'_, Core>, id: u64, pane_id: String) -> R<()> {
    core.rt.tmux_kill_session(id, &pane_id).await
}

#[tauri::command]
async fn tmux_rename_session(core: State<'_, Core>, id: u64, pane_id: String, name: String) -> R<()> {
    core.rt.tmux_rename_session(id, &pane_id, &name).await
}

#[tauri::command]
async fn tmux_scroll(core: State<'_, Core>, id: u64, pane_id: String, lines: i32) -> R<()> {
    core.rt.tmux_scroll(id, &pane_id, lines).await
}

#[tauri::command]
async fn git_create_checkpoint(
    core: State<'_, Core>,
    id: u64,
    dir: String,
    session_name: String,
    label: String,
) -> R<GitCheckpoint> {
    core.rt.git_create_checkpoint(id, &dir, &session_name, &label).await
}

#[tauri::command]
async fn git_list_checkpoints(
    core: State<'_, Core>,
    id: u64,
    dir: String,
    session_name: String,
) -> R<Vec<GitCheckpoint>> {
    core.rt.git_list_checkpoints(id, &dir, &session_name).await
}

#[tauri::command]
async fn git_restore_checkpoint(
    core: State<'_, Core>,
    id: u64,
    dir: String,
    session_name: String,
    ref_name: String,
) -> R<GitCheckpoint> {
    core.rt.git_restore_checkpoint(id, &dir, &session_name, &ref_name).await
}

#[tauri::command]
async fn tmux_handoff(core: State<'_, Core>, id: u64, req: HandoffReq) -> R<TmuxPane> {
    core.rt.tmux_handoff(id, &req).await
}

#[tauri::command]
async fn acp_discover(core: State<'_, Core>, id: u64) -> R<Vec<AcpAgentInfo>> {
    core.rt.acp_discover(id).await
}

#[tauri::command]
async fn acp_list_sessions(core: State<'_, Core>, id: u64, agent: AgentKind, cwd: String) -> R<Vec<AcpSavedSession>> {
    core.rt.acp_list_sessions(id, agent, &cwd).await
}

/// The ACP agents running on the host of terminal `id`, this device's and others'.
#[tauri::command]
async fn acp_running(core: State<'_, Core>, id: u64) -> R<Vec<sb_app::runtime::RunningAcpView>> {
    core.rt.acp_running(id).await
}

/// Take over the agent `keep` another device started, over the connection of terminal `id`.
#[tauri::command]
async fn acp_join(
    core: State<'_, Core>,
    id: u64,
    keep: String,
    from: Option<u64>,
    on_event: Channel<AcpEvent>,
) -> R<AcpStarted> {
    let (acp_id, session_id, keep) = core
        .rt
        .acp_join(id, &keep, from.unwrap_or(0), move |ev| {
            let _ = on_event.send(ev);
        })
        .await?;
    Ok(AcpStarted { acp_id, session_id, keep })
}

#[derive(serde::Serialize)]
struct AcpStarted {
    acp_id: u64,
    session_id: String,
    /// The agent's folder on the host: the key its kept conversation goes with (`Checkpoint`).
    keep: String,
}

#[tauri::command]
async fn acp_start(
    core: State<'_, Core>,
    id: u64,
    agent: AgentKind,
    cwd: String,
    open: sb_core::acp::AcpOpen,
    on_event: Channel<AcpEvent>,
) -> R<AcpStarted> {
    let (acp_id, session_id, keep) = core
        .rt
        .acp_start(id, agent, &cwd, &open, move |ev| {
            let _ = on_event.send(ev);
        })
        .await?;
    Ok(AcpStarted { acp_id, session_id, keep })
}

/// Wake the ACP agent in `delay` seconds with `text`, from its host (works with no device on).
#[tauri::command]
async fn acp_wake_set(core: State<'_, Core>, acp_id: u64, delay: u64, text: String) -> R<u64> {
    core.rt.acp_wake_set(acp_id, delay, &text).await
}

#[tauri::command]
async fn acp_wake_cancel(core: State<'_, Core>, acp_id: u64) -> R<()> {
    core.rt.acp_wake_cancel(acp_id).await
}

#[tauri::command]
async fn acp_wake_left(core: State<'_, Core>, acp_id: u64) -> R<Option<u64>> {
    core.rt.acp_wake_left(acp_id).await
}

#[tauri::command]
async fn tmux_wake_set(core: State<'_, Core>, id: u64, pane_id: String, delay: u64, text: String) -> R<u64> {
    core.rt.tmux_wake_set(id, &pane_id, delay, &text).await
}

#[tauri::command]
async fn tmux_wake_cancel(core: State<'_, Core>, id: u64, pane_id: String) -> R<()> {
    core.rt.tmux_wake_cancel(id, &pane_id).await
}

#[tauri::command]
async fn tmux_wake_left(core: State<'_, Core>, id: u64, pane_id: String) -> R<Option<u64>> {
    core.rt.tmux_wake_left(id, &pane_id).await
}

/// The daily «start the limit window» requests on the host of terminal `id`.
#[tauri::command]
async fn nudges(core: State<'_, Core>, id: u64) -> R<sb_core::wake::NudgeState> {
    core.rt.nudges(id).await
}

#[tauri::command]
async fn set_nudges(
    core: State<'_, Core>,
    id: u64,
    agent: AgentKind,
    times: Vec<String>,
    prompt: Option<String>,
) -> R<()> {
    core.rt.set_nudges(id, agent, &times, prompt.as_deref()).await
}

#[tauri::command]
async fn acp_prompt(core: State<'_, Core>, acp_id: u64, text: String, images: Vec<sb_core::acp::AcpImage>) -> R<()> {
    core.rt.acp_prompt(acp_id, &text, &images).await
}

/// Rename (`title`) or delete (null) a session kept on the host of terminal `id`.
#[tauri::command]
async fn acp_change_saved(
    core: State<'_, Core>,
    id: u64,
    agent: AgentKind,
    session_id: String,
    title: Option<String>,
) -> R<()> {
    core.rt.acp_change_saved(id, agent, &session_id, title.as_deref()).await
}

#[tauri::command]
async fn acp_set_title(core: State<'_, Core>, acp_id: u64, title: String) -> R<()> {
    core.rt.acp_set_title(acp_id, &title).await
}

#[tauri::command]
async fn acp_goal(core: State<'_, Core>, acp_id: u64, action: String) -> R<()> {
    core.rt.acp_goal(acp_id, &action).await
}

#[tauri::command]
async fn acp_stop_task(core: State<'_, Core>, acp_id: u64, task_id: String) -> R<()> {
    core.rt.acp_stop_task(acp_id, &task_id).await
}

#[tauri::command]
async fn acp_set_model(core: State<'_, Core>, acp_id: u64, model_id: String) -> R<Option<sb_core::acp::AcpEffort>> {
    core.rt.acp_set_model(acp_id, &model_id).await
}

#[tauri::command]
async fn acp_set_effort(core: State<'_, Core>, acp_id: u64, level: String) -> R<Option<sb_core::acp::AcpEffort>> {
    core.rt.acp_set_effort(acp_id, &level).await
}

#[tauri::command]
async fn acp_set_option(
    core: State<'_, Core>,
    acp_id: u64,
    id: String,
    value: String,
) -> R<Option<Vec<sb_core::acp::AcpOption>>> {
    core.rt.acp_set_option(acp_id, &id, &value).await
}

#[tauri::command]
async fn acp_steer(core: State<'_, Core>, acp_id: u64, text: String, images: Vec<sb_core::acp::AcpImage>) -> R<bool> {
    core.rt.acp_steer(acp_id, &text, &images).await
}

#[tauri::command]
async fn acp_quota(core: State<'_, Core>, acp_id: u64) -> R<Option<sb_core::tmux::UsageMetrics>> {
    core.rt.acp_quota(acp_id).await
}

#[tauri::command]
async fn acp_cancel(core: State<'_, Core>, acp_id: u64) -> R<()> {
    core.rt.acp_cancel(acp_id).await
}

#[tauri::command]
async fn acp_respond_permission(
    core: State<'_, Core>,
    acp_id: u64,
    request_id: String,
    option_id: Option<String>,
) -> R<()> {
    core.rt.acp_respond_permission(acp_id, &request_id, option_id.as_deref()).await
}

/// The steps of the last connections to a host (the connection log).
#[tauri::command]
fn connection_log(host: String) -> Vec<sb_core::ssh::Step> {
    sb_app::connlog::get(&host)
}

/// The ACP agent of `acp_id` over the connection of terminal `id`, after its own went.
#[tauri::command]
async fn acp_reattach(core: State<'_, Core>, acp_id: u64, id: u64) -> R<()> {
    core.rt.acp_reattach(acp_id, id).await
}

#[tauri::command]
async fn acp_close(core: State<'_, Core>, acp_id: u64) -> R<()> {
    core.rt.acp_close(acp_id).await;
    Ok(())
}

#[tauri::command]
#[allow(unused_variables)]
async fn notify_agent(
    app: AppHandle,
    host_id: String,
    pane_id: String,
    title: String,
    body: String,
    level: String,
) -> R<()> {
    #[cfg(target_os = "android")]
    background::notify_agent(&app, &host_id, &pane_id, &title, &body, &level).await;
    Ok(())
}

/// Android: the window out of screenshots while the recovery words are shown (FLAG_SECURE).
#[tauri::command]
#[allow(unused_variables)]
async fn secure_screen(app: AppHandle, on: bool) -> R<()> {
    #[cfg(target_os = "android")]
    background::secure_screen(&app, on).await;
    Ok(())
}

#[tauri::command]
async fn tmux_upload_bytes(core: State<'_, Core>, id: u64, cwd: String, filename: String, bytes: Vec<u8>) -> R<String> {
    core.rt.tmux_upload_bytes(id, &cwd, &filename, &bytes).await
}

#[tauri::command]
async fn tmux_upload_chunk(
    core: State<'_, Core>,
    id: u64,
    cwd: String,
    filename: String,
    remote_path: Option<String>,
    data_b64: String,
) -> R<String> {
    core.rt.tmux_upload_chunk(id, &cwd, &filename, remote_path.as_deref(), &data_b64).await
}

#[tauri::command]
async fn tmux_upload_local(core: State<'_, Core>, id: u64, cwd: String, local_path: String) -> R<String> {
    core.rt.tmux_upload_local(id, &cwd, Path::new(&local_path)).await
}

/// A picture of this computer the user attached, to go inside a message: base64.
#[tauri::command]
async fn local_image(path: String) -> R<String> {
    use base64ct::Encoding as _;
    const MAX: u64 = 30 << 20;
    let path = PathBuf::from(path);
    let known = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(e.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "avif")
    });
    blocking(|| {
        let size = std::fs::metadata(&path).ok().filter(|m| m.is_file()).map_or(0, |m| m.len());
        if !known || size == 0 || size > MAX {
            return Err(Error::Invalid("not a picture that can go inside a message".into()));
        }
        let bytes = std::fs::read(&path).map_err(|e| Error::Invalid(e.to_string()))?;
        Ok(base64ct::Base64::encode_string(&bytes))
    })
}

#[tauri::command]
async fn tmux_pick_files(handle: AppHandle) -> R<Vec<String>> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = handle;
        Ok(Vec::new())
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let picked = blocking(|| handle.dialog().file().blocking_pick_files());
        Ok(picked
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok().map(|p| p.display().to_string()))
            .collect())
    }
}

#[tauri::command]
async fn tmux_list_dir(core: State<'_, Core>, id: u64, dir: String) -> R<Vec<EntryView>> {
    core.rt.tmux_list_dir(id, &dir).await
}

#[tauri::command]
async fn tmux_read_file(core: State<'_, Core>, id: u64, path: String) -> R<TextFile> {
    core.rt.tmux_read_file(id, &path).await
}

#[tauri::command]
async fn tmux_download_file(core: State<'_, Core>, id: u64, remote: String, local: String) -> R<()> {
    core.rt.tmux_download_file(id, &remote, Path::new(&local)).await
}

// ---- files ----

#[derive(Serialize)]
struct LocalDir {
    path: String,
    entries: Vec<EntryView>,
}

#[tauri::command]
async fn open_files(core: State<'_, Core>, host: String, accept: Vec<(String, String)>) -> R<FilesOpened> {
    core.rt.open_files(&core.app, &host, &accept).await
}

#[tauri::command]
async fn list_files(core: State<'_, Core>, id: u64, dir: String) -> R<Vec<EntryView>> {
    core.rt.list(&core.app, id, &dir).await
}

#[tauri::command]
async fn list_local(dir: Option<String>) -> R<LocalDir> {
    // Above a drive's root: the drives (on Windows "/" alone is the current drive's root).
    if cfg!(windows) && dir.as_deref() == Some("/") {
        let entries = ('A'..='Z')
            .map(|d| format!("{d}:\\"))
            .filter(|d| Path::new(d).is_dir())
            .map(|name| EntryView { name, kind: "dir", size: 0, mode: 0, mtime: None, owner: None, group: None })
            .collect();
        return Ok(LocalDir { entries, path: "/".into() });
    }
    let path = match dir {
        Some(d) => PathBuf::from(d),
        None => home()?,
    };
    Ok(LocalDir { entries: sb_app::list_local(&path)?, path: path.display().to_string() })
}

/// Android: whether the Files tab may use the phone's storage (`ask`: ask for it). Elsewhere: yes.
#[tauri::command]
async fn storage_access(handle: AppHandle, ask: bool) -> R<bool> {
    #[cfg(target_os = "android")]
    return document::storage(&handle, ask).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = (handle, ask);
        Ok(true)
    }
}

#[tauri::command]
async fn search_files(core: State<'_, Core>, id: u64, dir: String, pattern: String, regex: bool) -> R<SearchView> {
    core.rt.search(&core.app, id, &dir, &pattern, regex).await
}

// No `id`: this computer's side of the file screen.
#[tauri::command]
async fn mkdir(core: State<'_, Core>, id: Option<u64>, path: String) -> R<()> {
    match id {
        Some(id) => core.rt.mkdir(&core.app, id, &path).await,
        None => sb_app::local_mkdir(Path::new(&path)),
    }
}

#[tauri::command]
async fn remove_file(core: State<'_, Core>, id: Option<u64>, path: String) -> R<()> {
    match id {
        Some(id) => core.rt.remove(&core.app, id, &path).await,
        None => sb_app::local_remove(Path::new(&path)),
    }
}

#[tauri::command]
async fn rename_file(core: State<'_, Core>, id: Option<u64>, from: String, to: String, replace: bool) -> R<()> {
    match id {
        Some(id) => core.rt.rename(&core.app, id, &from, &to, replace).await,
        None => sb_app::local_rename(Path::new(&from), Path::new(&to), replace),
    }
}

#[tauri::command]
async fn chmod_file(core: State<'_, Core>, id: u64, path: String, mode: u32) -> R<()> {
    core.rt.chmod(&core.app, id, &path, mode & 0o7777).await
}

/// A fresh place for a server's file opened on this computer: `<temp>/omnimea-open/<n>/<name>`,
/// the name made one Windows keeps as it is (see `safe_name`). Copies from earlier days are
/// removed first: they are copies of servers' files (configs too).
#[tauri::command]
fn scratch_path(handle: AppHandle, name: String) -> R<String> {
    #[cfg(target_os = "android")]
    let root = handle.path().cache_dir().unwrap_or_else(|_| std::env::temp_dir()).join("omnimea-open");
    #[cfg(not(target_os = "android"))]
    let root = {
        let _ = &handle;
        std::env::temp_dir().join("omnimea-open")
    };
    let day = std::time::Duration::from_secs(24 * 3600);
    for e in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let old =
            e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day);
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = root.join(n.to_string());
    // Copies of servers' files: on a shared computer nobody else reads them, and a folder another
    // user made at this known place first is not used.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&root)?;
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700))?;
        let meta = std::fs::symlink_metadata(&root)?;
        if !meta.is_dir() || meta.mode() & 0o077 != 0 {
            return Err(Error::Invalid(format!("{} belongs to someone else", root.display())));
        }
    }
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(safe_name(&name)).display().to_string())
}

/// A server's file name as Windows would store it, so what is checked (a program? a script?) is
/// what gets opened: no path separators or characters Windows refuses, no trailing dots or
/// spaces (Windows drops them: "x.bat." is x.bat), no device names (CON, NUL, COM1...).
fn safe_name(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c }).collect();
    let n = n.trim_end_matches(['.', ' ']).trim_start();
    let n = if n.is_empty() || n.chars().all(|c| c == '.') { "file" } else { n };
    let stem = n.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if device { format!("_{n}") } else { n.to_string() }
}

/// Opens a file of this computer in its default program, or (`choose`, Windows) asks which one,
/// as the system's file manager does on a double click. `downloaded`: a copy of a server's file,
/// marked on Windows as from the internet (Zone.Identifier), so the system warns before running
/// a program or a script and Office opens it in protected view.
#[tauri::command]
async fn open_local(
    handle: AppHandle,
    window: tauri::WebviewWindow,
    path: String,
    choose: bool,
    downloaded: bool,
) -> R<()> {
    // Windows: "C:\\dir/file" (the panel joins with "/") is refused by "Open with": one separator.
    let p = PathBuf::from(if cfg!(windows) { path.replace('/', "\\") } else { path.clone() });
    if !p.is_file() {
        return Err(Error::Invalid(format!("{path} is not a file")));
    }
    #[cfg(windows)]
    {
        let _ = &handle;
        if downloaded {
            let mut ads = p.as_os_str().to_owned();
            ads.push(":Zone.Identifier");
            std::fs::write(&ads, "[ZoneTransfer]\r\nZoneId=3\r\n")?;
        }
        let hwnd = window.hwnd().map_err(|e| Error::Invalid(e.to_string()))?.0 as isize;
        // The shell may show a warning or a choice and wait for it: not on the window's thread.
        tauri::async_runtime::spawn_blocking(move || shell_open(hwnd, &p, choose))
            .await
            .map_err(|e| Error::Invalid(e.to_string()))??;
    }
    #[cfg(target_os = "android")]
    {
        let _ = (window, downloaded);
        picking(&handle, document::open_file(&handle, &p, choose)).await?;
    }
    #[cfg(all(not(windows), not(target_os = "android")))]
    {
        let _ = (handle, window, choose, downloaded);
        let open = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(open).arg(&p).spawn()?;
    }
    Ok(())
}

/// Open an external http/https URL in the OS default browser (never inside the embedded WebView).
#[tauri::command]
async fn open_url(handle: AppHandle, window: tauri::WebviewWindow, url: String) -> R<()> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        || trimmed.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(Error::Invalid("only http/https URLs can be opened".into()));
    }
    #[cfg(target_os = "android")]
    {
        picking(&handle, document::open_url(&handle, trimmed)).await?;
    }
    // The default browser through the shell, allowed to come to the front, its failure told: a
    // click on a terminal's link opened nothing to be seen through `rundll32` (Windows 11).
    #[cfg(windows)]
    {
        let _ = &handle;
        let hwnd = window.hwnd().map_err(|e| Error::Invalid(e.to_string()))?.0 as isize;
        let u = PathBuf::from(trimmed);
        tauri::async_runtime::spawn_blocking(move || shell_open(hwnd, &u, false))
            .await
            .map_err(|e| Error::Invalid(e.to_string()))??;
    }
    #[cfg(not(windows))]
    let _ = &window;
    #[cfg(all(not(windows), not(target_os = "android")))]
    {
        let _ = &handle;
        let open = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(open).arg(trimmed).spawn()?;
    }
    Ok(())
}

/// Releases COM on drop, if this thread's `CoInitializeEx` succeeded (S_OK or S_FALSE).
#[cfg(windows)]
struct Com(bool);
#[cfg(windows)]
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: paired with the successful CoInitializeEx on this same thread.
            unsafe { windows_sys::Win32::System::Com::CoUninitialize() }
        }
    }
}

/// ShellExecuteEx (the default program) or SHOpenWithDialog ("Open with"), owned by the app's
/// window and allowed to come to the front. The user declining the warning is not an error.
#[cfg(windows)]
fn shell_open(hwnd: isize, path: &Path, choose: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
    use windows_sys::Win32::UI::Shell::{
        OAIF_ALLOW_REGISTRATION, OAIF_EXEC, OPENASINFO, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHOpenWithDialog,
        ShellExecuteExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
    const CANCELLED: i32 = 1223; // ERROR_CANCELLED
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let hwnd = hwnd as windows_sys::Win32::Foundation::HWND;
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that outlives both calls; the structs are
    // initialised as the API documents. The shell needs COM on this (blocking-pool) thread: set up
    // here and released after, when this call was the one that set it up.
    unsafe {
        let com = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let _com = Com(com >= 0);
        AllowSetForegroundWindow(ASFW_ANY);
        if choose {
            let info = OPENASINFO {
                pcszFile: wide.as_ptr(),
                pcszClass: std::ptr::null(),
                oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION,
            };
            let hr = SHOpenWithDialog(hwnd, &info);
            if hr < 0 && hr != (0x8007_0000u32 as i32 | CANCELLED) {
                return Err(std::io::Error::other(format!("Open with: error 0x{hr:08X}")));
            }
        } else {
            let mut info = SHELLEXECUTEINFOW {
                cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOASYNC,
                hwnd,
                lpFile: wide.as_ptr(),
                nShow: SW_SHOWNORMAL,
                ..Default::default()
            };
            if ShellExecuteExW(&mut info) == 0 {
                let e = std::io::Error::last_os_error();
                if e.raw_os_error() != Some(CANCELLED) {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

#[tauri::command]
async fn download(
    core: State<'_, Core>,
    id: u64,
    remote: String,
    local: String,
    transfer: u64,
    progress: Channel<(u64, u64)>,
) -> R<()> {
    core.rt
        .download(&core.app, id, &remote, Path::new(&local), transfer, |done, total| {
            let _ = progress.send((done, total));
        })
        .await
}

#[tauri::command]
async fn upload(
    core: State<'_, Core>,
    id: u64,
    local: String,
    remote: String,
    transfer: u64,
    progress: Channel<(u64, u64)>,
) -> R<()> {
    core.rt
        .upload(&core.app, id, Path::new(&local), &remote, transfer, |done, total| {
            let _ = progress.send((done, total));
        })
        .await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn copy_between(
    core: State<'_, Core>,
    from: u64,
    path: String,
    to: u64,
    dest: String,
    transfer: u64,
    progress: Channel<(u64, u64)>,
) -> R<()> {
    core.rt
        .copy_between(&core.app, from, &path, to, &dest, transfer, |done, total| {
            let _ = progress.send((done, total));
        })
        .await
}

/// A folder with everything in it; `None` on a side is this computer.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn copy_tree(
    core: State<'_, Core>,
    from: Option<u64>,
    path: String,
    to: Option<u64>,
    dest: String,
    transfer: u64,
    progress: Channel<(u64, u64)>,
) -> R<TreeCopied> {
    core.rt
        .copy_tree(&core.app, from, &path, to, &dest, transfer, |done, total| {
            let _ = progress.send((done, total));
        })
        .await
}

#[tauri::command]
async fn cancel_transfer(core: State<'_, Core>, transfer: u64) -> R<()> {
    core.rt.cancel_transfer(transfer);
    Ok(())
}

#[tauri::command]
async fn read_history(core: State<'_, Core>, id: u64, path: String) -> R<String> {
    core.rt.read_history(&core.app, id, &path).await
}

#[tauri::command]
async fn read_text(core: State<'_, Core>, id: u64, path: String, encoding: Option<String>) -> R<TextFile> {
    core.rt.read_text(&core.app, id, &path, encoding.as_deref()).await
}

#[tauri::command]
async fn save_text(
    core: State<'_, Core>,
    id: u64,
    path: String,
    content: String,
    hash: String,
    encoding: Option<String>,
    sudo: Option<String>,
) -> R<String> {
    let sudo = sudo.map(Zeroizing::new);
    core.rt
        .save_text(&core.app, id, &path, &content, &hash, encoding.as_deref(), sudo.as_deref().map(String::as_str))
        .await
}

#[tauri::command]
async fn history(core: State<'_, Core>, host: String) -> R<Vec<String>> {
    with_app(&core, |a| a.history(&host))
}

/// Agent chat data of the open vault (histories, drafts), from its encrypted file on this device.
#[tauri::command]
async fn agent_data(core: State<'_, Core>) -> R<std::collections::BTreeMap<String, String>> {
    with_app(&core, |a| a.agent_data())
}

#[tauri::command]
async fn set_agent_data(core: State<'_, Core>, data: std::collections::BTreeMap<String, String>) -> R<()> {
    with_app(&core, |a| a.set_agent_data(data))
}

#[tauri::command]
async fn add_history(core: State<'_, Core>, host: String, command: String) -> R<()> {
    with_app(&core, |a| a.add_history(&host, &command))
}

#[tauri::command]
async fn file_versions(core: State<'_, Core>, host: String, path: String) -> R<Vec<FileVersionView>> {
    with_app(&core, |a| a.file_versions(&host, &path))
}

#[tauri::command]
async fn file_version(core: State<'_, Core>, id: String) -> R<String> {
    with_app(&core, |a| a.file_version(&id))
}

#[tauri::command]
async fn close_files(core: State<'_, Core>, id: u64) -> R<()> {
    core.rt.close_files(id).await;
    Ok(())
}

/// Before 0.5 the app was called Shellbridge: its data folder moves to Omnimea's once, before any
/// window could create the new one (`sb_app::move_data_dir`).
#[cfg(desktop)]
fn move_shellbridge_data() {
    if let Some(base) = dirs::data_dir() {
        sb_app::move_data_dir(&base.join(LEGACY_ID), &base.join("app.omnimea"));
    }
}

const LEGACY_ID: &str = "org.shellbridge.desktop";

/// This app's data folder; Shellbridge's while it could not be moved (it was running, say).
fn data_dir(h: &AppHandle) -> tauri::Result<PathBuf> {
    let (old, new) = (h.path().data_dir()?.join(LEGACY_ID), h.path().app_data_dir()?);
    Ok(if old.join("device.json").is_file() && !new.join("device.json").exists() { old } else { new })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(desktop)]
    move_shellbridge_data();
    sb_core::device::quick_unlock::use_os_keyring();
    let builder = tauri::Builder::default();
    // Registered first, as the plugin asks: a second start only brings the open window up.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }));
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_window_state::Builder::default().build());
    let builder = builder.plugin(tauri_plugin_dialog::init()).plugin(tauri_plugin_clipboard_manager::init());
    #[cfg(target_os = "android")]
    let builder = builder.plugin(quick_unlock::init()).plugin(background::init()).plugin(document::init());
    // WebView2 goes on drawing a minimized window unless told that it is not in sight.
    #[cfg(windows)]
    let builder = builder.on_window_event(|w, e| {
        if let tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(true) = e
            && let Some(view) = w.get_webview_window(w.label())
        {
            let view: &tauri::Webview = view.as_ref();
            let _ = if w.is_minimized().unwrap_or(false) { view.hide() } else { view.show() };
        }
    });
    builder
        .on_page_load(|view, load| {
            if load.event() == tauri::webview::PageLoadEvent::Started {
                let app = view.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(core) = app.try_state::<Core>() {
                        core.rt.drop_page().await;
                    }
                });
            }
        })
        .setup(|a| {
            // Device identity, this device's own records and replicas live in the app data folder.
            let app = App::new(&data_dir(a.handle())?, &device_name()).map_err(|e| e.to_string())?;
            a.manage(Core { app: Mutex::new(app), rt: Runtime::default() });
            a.manage(AutoLock::default());
            #[cfg(target_os = "android")]
            background::start(a.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status,
            pick_vault,
            pick_keyfile,
            unlock,
            unlock_quick,
            quick_start,
            unlock_quick_start,
            promote_quick_start,
            quick_unlock_on,
            unlock_pin,
            set_pin,
            recover,
            create,
            rekey,
            reopen,
            not_mine,
            lock,
            sync_status,
            sync,
            share_vault,
            set_webdav,
            trust_webdav_cert,
            pick_document,
            set_document,
            open_document,
            received,
            open_webdav,
            app_vault_path,
            set_quick_unlock,
            set_auto_lock,
            set_pace,
            set_shown,
            import_ssh_config,
            import_client,
            set_sftp_copy,
            hosts,
            groups,
            keys,
            tunnels,
            known_hosts,
            identities,
            save_identity,
            snippets,
            save_snippet,
            save_host,
            save_group,
            save_tunnel,
            delete_record,
            move_host,
            duplicate_host,
            set_host_theme,
            generate_key,
            import_key,
            copy_id,
            start_tunnel,
            stop_tunnel,
            tunnel_status,
            open_terminal,
            write_terminal,
            resize_terminal,
            close_terminal,
            tmux_list,
            tmux_capture,
            tmux_send,
            tmux_send_key,
            tmux_send_keys,
            tmux_probe_agent,
            tmux_repo_info,
            tmux_spawn,
            tmux_git_diff,
            quick_run,
            quick_close,
            tmux_focus_client,
            tmux_scroll,
            tmux_kill_session,
            tmux_rename_session,
            git_create_checkpoint,
            git_list_checkpoints,
            git_restore_checkpoint,
            tmux_handoff,
            acp_discover,
            acp_list_sessions,
            acp_start,
            acp_running,
            acp_join,
            acp_wake_set,
            acp_wake_cancel,
            acp_wake_left,
            tmux_wake_set,
            tmux_wake_cancel,
            tmux_wake_left,
            nudges,
            set_nudges,
            acp_prompt,
            acp_set_model,
            acp_set_effort,
            acp_set_option,
            acp_steer,
            acp_change_saved,
            acp_set_title,
            acp_goal,
            acp_stop_task,
            password_strength,
            suggest_password,
            acp_quota,
            acp_cancel,
            acp_respond_permission,
            acp_reattach,
            connection_log,
            acp_close,
            notify_agent,
            secure_screen,
            open_url,
            tmux_upload_bytes,
            tmux_upload_chunk,
            tmux_upload_local,
            tmux_pick_files,
            local_image,
            tmux_list_dir,
            tmux_read_file,
            tmux_download_file,
            open_files,
            list_files,
            list_local,
            storage_access,
            open_local_terminal,
            local_shell_history,
            search_files,
            mkdir,
            chmod_file,
            scratch_path,
            open_local,
            remove_file,
            rename_file,
            download,
            upload,
            copy_between,
            copy_tree,
            cancel_transfer,
            read_text,
            read_history,
            save_text,
            history,
            add_history,
            agent_data,
            set_agent_data,
            file_versions,
            file_version,
            close_files,
        ])
        .build(tauri::generate_context!())
        .expect("Omnimea could not start")
        .run(|handle, event| {
            // Quitting writes what waits (commands typed last) and drops the data key.
            if let tauri::RunEvent::Exit = event {
                app(&handle.state::<Core>()).lock();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::due;
    use std::time::{Duration, SystemTime};

    #[test]
    fn auto_lock_is_due() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let after = |s| t + Duration::from_secs(s);
        assert!(!due(None, Some(5), after(3600)), "never went to the background");
        assert!(!due(Some(t), None, after(3600)), "set to never");
        assert!(!due(Some(t), Some(5), after(299)));
        assert!(due(Some(t), Some(5), after(300)));
        assert!(due(Some(t), Some(0), t), "right away");
        assert!(!due(Some(after(10)), Some(5), t), "the clock went back: not yet");
    }
}

#[cfg(test)]
mod safe_name_tests {
    #[test]
    fn names_as_windows_keeps_them() {
        assert_eq!(super::safe_name("x.bat. . "), "x.bat");
        assert_eq!(super::safe_name("run.exe "), "run.exe");
        assert_eq!(super::safe_name("a/b\\c:d*e?.txt"), "a_b_c_d_e_.txt");
        assert_eq!(super::safe_name("CON.txt"), "_CON.txt");
        assert_eq!(super::safe_name("com1"), "_com1");
        assert_eq!(super::safe_name("console.log"), "console.log");
        assert_eq!(super::safe_name(".."), "file");
        assert_eq!(super::safe_name(".bashrc"), ".bashrc");
    }
}
