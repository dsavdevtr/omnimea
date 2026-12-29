//! Remote files: one SFTP connection per file panel, transfers with progress and cancel, and the
//! editor's read and save. As with terminals, nothing waits on a server under the table lock.

use super::{Runtime, connect};
use crate::{App, Error, Result};
use sb_core::sftp::{self, Kind};
use serde::Serialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The editor opens text files up to this size.
const EDIT_LIMIT: u64 = 8 << 20;

#[derive(Debug, Serialize, PartialEq)]
pub struct EntryView {
    pub name: String,
    /// `dir`, `file`, `symlink` or `other`.
    pub kind: &'static str,
    pub size: u64,
    /// Permission bits (0o755 is 493).
    pub mode: u32,
    /// Unix seconds.
    pub mtime: Option<u64>,
    pub owner: Option<String>,
    pub group: Option<String>,
}

impl From<sftp::Entry> for EntryView {
    fn from(e: sftp::Entry) -> Self {
        let kind = match e.kind {
            Kind::Dir => "dir",
            Kind::File => "file",
            Kind::Symlink => "symlink",
            Kind::Other => "other",
        };
        EntryView {
            name: e.name,
            kind,
            size: e.size,
            mode: e.mode,
            mtime: e.mtime.map(u64::from),
            owner: e.owner,
            group: e.group,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct FilesOpened {
    pub id: u64,
    /// The login's home directory, where the panel starts.
    pub home: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct MatchView {
    pub path: String,
    pub line: u64,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct SearchView {
    pub matches: Vec<MatchView>,
    /// More matches than shown.
    pub truncated: bool,
}

/// A text file opened for editing. `hash` goes back with the save, so that a file changed on the
/// server in the meantime is not overwritten; `encoding` too, so it is written as it was read.
#[derive(Debug, Serialize)]
pub struct TextFile {
    pub content: String,
    pub hash: String,
    /// WHATWG name: `UTF-8`, `windows-1251`, `KOI8-R`...
    pub encoding: String,
}

fn encoding(label: Option<&str>) -> Result<&'static encoding_rs::Encoding> {
    let label = label.unwrap_or("utf-8");
    let enc = encoding_rs::Encoding::for_label(label.as_bytes())
        .ok_or_else(|| Error::Invalid(format!("unknown encoding {label}")))?;
    // UTF-16 and a few others are only decoded: a save would silently turn the file into UTF-8.
    if enc.output_encoding() != enc {
        return Err(Error::Invalid(format!("{} files cannot be edited here", enc.name())));
    }
    Ok(enc)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    if s.len() != 64 {
        return None;
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// At most one progress report per 100 ms (and the last one): a big file has many chunks.
fn throttled(mut f: impl FnMut(u64, u64)) -> impl FnMut(u64, u64) {
    let mut last: Option<Instant> = None;
    move |done, total| {
        let now = Instant::now();
        if done >= total || last.is_none_or(|t| now - t >= Duration::from_millis(100)) {
            last = Some(now);
            f(done, total)
        }
    }
}

impl Runtime {
    pub async fn open_files(&self, app: &Mutex<App>, host: &str, accept: &[(String, String)]) -> Result<FilesOpened> {
        let epoch = self.epoch.load(SeqCst);
        let sftp = match self.sftp_beside(app, host).await? {
            Some(s) => s,
            None => {
                let session = Arc::new(connect(app, host, accept).await?);
                Arc::new(sftp::open(&session).await?)
            }
        };
        let home = sftp.home().await?;
        let id = self.next.fetch_add(1, Relaxed) + 1;
        let mut files = self.files.lock().await;
        if self.epoch.load(SeqCst) != epoch {
            return Err(Error::Locked); // locked meanwhile; dropping the session ends it
        }
        files.insert(id, (sftp, host.to_string()));
        drop(files);
        self.changed().await;
        Ok(FilesOpened { id, home })
    }

    /// SFTP over the connection of a terminal open to the same host, if there is one: looking at
    /// files, a shell's history or the names for a hint takes no connection of its own (each
    /// terminal had two).
    async fn sftp_beside(&self, app: &Mutex<App>, host: &str) -> Result<Option<Arc<sftp::Sftp>>> {
        let route = super::lock(app).route(host)?;
        let beside = {
            let terminals = self.terminals.lock().await;
            terminals.values().find(|t| t.route == route && !t.session.is_closed()).map(|t| t.session.clone())
        };
        let Some(session) = beside else { return Ok(None) };
        // The server may allow only so many channels: a connection of its own then.
        let open = tokio::time::timeout(super::STOP_WAIT, sftp::open(&session)).await;
        Ok(open.ok().and_then(std::result::Result::ok).map(Arc::new))
    }

    /// Whether a file panel runs over this connection.
    pub(super) async fn files_use(&self, session: &Arc<sb_core::ssh::Session>) -> bool {
        self.files.lock().await.values().any(|(f, _)| Arc::ptr_eq(f.session(), session))
    }

    /// A panel's connection for moving files: its own, so that typing in the terminal does not
    /// wait behind them. The panel keeps it.
    async fn mover(&self, app: &Mutex<App>, id: u64) -> Result<Arc<sftp::Sftp>> {
        let (cur, host) = self.conn(app, id).await?;
        let shared = self.terminals.lock().await.values().any(|t| Arc::ptr_eq(&t.session, cur.session()))
            || self.acp.lock().await.values().any(|(_, s, _, _)| Arc::ptr_eq(s, cur.session()));
        if !shared {
            return Ok(cur);
        }
        let session = Arc::new(connect(app, &host, &[]).await?);
        let own = Arc::new(sftp::open(&session).await?);
        let kept = match self.files.lock().await.get_mut(&id) {
            // Another transfer made one meanwhile: that one.
            Some((now, _)) if !Arc::ptr_eq(now, &cur) => now.clone(),
            Some((now, _)) => {
                *now = own.clone();
                own
            }
            None => return Err(Error::Invalid(format!("no file connection {id}"))),
        };
        self.changed().await;
        Ok(kept)
    }

    /// A panel's connection. One that was dropped (the computer slept, the server restarted) is
    /// made again first, to the same host and with the host keys on record, under the same id.
    async fn conn(&self, app: &Mutex<App>, id: u64) -> Result<(Arc<sftp::Sftp>, String)> {
        let gone = || Error::Invalid(format!("no file connection {id}"));
        let (old, host) = self.files.lock().await.get(&id).cloned().ok_or_else(gone)?;
        if !old.is_closed() {
            return Ok((old, host));
        }
        let session = Arc::new(connect(app, &host, &[]).await?);
        let sftp = Arc::new(sftp::open(&session).await?);
        let mut files = self.files.lock().await;
        match files.get_mut(&id) {
            // Another call made it again meanwhile: use that one.
            Some((cur, _)) if !Arc::ptr_eq(cur, &old) => Ok((cur.clone(), host)),
            Some((cur, _)) => {
                *cur = sftp.clone();
                Ok((sftp, host))
            }
            // Closed, or the vault locked, meanwhile.
            None => Err(gone()),
        }
    }

    async fn sftp(&self, app: &Mutex<App>, id: u64) -> Result<Arc<sftp::Sftp>> {
        Ok(self.conn(app, id).await?.0)
    }

    pub async fn list(&self, app: &Mutex<App>, id: u64, dir: &str) -> Result<Vec<EntryView>> {
        Ok(self.sftp(app, id).await?.list(dir).await?.into_iter().map(EntryView::from).collect())
    }

    pub async fn mkdir(&self, app: &Mutex<App>, id: u64, path: &str) -> Result<()> {
        Ok(self.sftp(app, id).await?.mkdir(path).await?)
    }

    /// A file, an empty directory, or a symlink itself.
    pub async fn remove(&self, app: &Mutex<App>, id: u64, path: &str) -> Result<()> {
        Ok(self.sftp(app, id).await?.remove(path).await?)
    }

    /// Refuses to replace an existing `to` unless `replace` (the user confirmed it).
    pub async fn rename(&self, app: &Mutex<App>, id: u64, from: &str, to: &str, replace: bool) -> Result<()> {
        let sftp = self.sftp(app, id).await?;
        if !replace && sftp.stat(to).await.is_ok() {
            return Err(Error::Invalid(format!("{to} already exists")));
        }
        Ok(sftp.rename(from, to).await?)
    }

    pub async fn chmod(&self, app: &Mutex<App>, id: u64, path: &str, mode: u32) -> Result<()> {
        Ok(self.sftp(app, id).await?.chmod(path, mode).await?)
    }

    /// `transfer` is an id the interface picks, for `cancel_transfer`. An interrupted or
    /// cancelled transfer resumes when started again (see `sftp::Sftp::download`).
    pub async fn download(
        &self,
        app: &Mutex<App>,
        id: u64,
        remote: &str,
        local: &Path,
        transfer: u64,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let sftp = self.mover(app, id).await?;
        let cancel = self.start_transfer(transfer);
        let r = sftp.download(remote, local, &cancel, throttled(progress)).await;
        self.transfers.lock().unwrap_or_else(|e| e.into_inner()).remove(&transfer);
        Ok(r?)
    }

    pub async fn upload(
        &self,
        app: &Mutex<App>,
        id: u64,
        local: &Path,
        remote: &str,
        transfer: u64,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let sftp = self.mover(app, id).await?;
        let cancel = self.start_transfer(transfer);
        let r = sftp.upload(local, remote, &cancel, throttled(progress)).await;
        self.transfers.lock().unwrap_or_else(|e| e.into_inner()).remove(&transfer);
        Ok(r?)
    }

    /// Copy a file from one panel's server to another's, streamed through this computer (resumable
    /// as uploads are).
    #[allow(clippy::too_many_arguments)]
    pub async fn copy_between(
        &self,
        app: &Mutex<App>,
        from: u64,
        path: &str,
        to: u64,
        dest: &str,
        transfer: u64,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let (src, dst) = (self.mover(app, from).await?, self.mover(app, to).await?);
        let cancel = self.start_transfer(transfer);
        let r = src.copy_to(path, &dst, dest, &cancel, throttled(progress)).await;
        self.transfers.lock().unwrap_or_else(|e| e.into_inner()).remove(&transfer);
        Ok(r?)
    }

    /// Copy the folder `path` (with everything in it; a file alone) between this computer (`None`) and a panel's
    /// server, or two servers, into `dest`, as one transfer: progress over all its files, one
    /// cancel. The source is walked to the end first, so a copy into itself or a tree growing
    /// meanwhile still ends. An existing `dest` folder is merged into, files of the same name
    /// replaced (the interface asks first). Symlinks, devices and names the destination cannot hold
    /// are left out and listed; nothing outside `dest` is written, whatever names a server sends.
    #[allow(clippy::too_many_arguments)]
    pub async fn copy_tree(
        &self,
        app: &Mutex<App>,
        from: Option<u64>,
        path: &str,
        to: Option<u64>,
        dest: &str,
        transfer: u64,
        progress: impl FnMut(u64, u64),
    ) -> Result<TreeCopied> {
        let src = match from {
            Some(id) => Side::Remote(self.mover(app, id).await?),
            None => Side::Local,
        };
        let dst = match to {
            Some(id) => Side::Remote(self.mover(app, id).await?),
            None => Side::Local,
        };
        if matches!((&src, &dst), (Side::Local, Side::Local)) {
            return Err(Error::Invalid("both sides are this computer".into()));
        }
        let cancel = self.start_transfer(transfer);
        let r = copy_tree(&src, path, &dst, dest, &cancel, throttled(progress)).await;
        self.transfers.lock().unwrap_or_else(|e| e.into_inner()).remove(&transfer);
        r
    }

    fn start_transfer(&self, transfer: u64) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        self.transfers.lock().unwrap_or_else(|e| e.into_inner()).insert(transfer, cancel.clone());
        cancel
    }

    pub fn cancel_transfer(&self, transfer: u64) {
        if let Some(c) = self.transfers.lock().unwrap_or_else(|e| e.into_inner()).get(&transfer) {
            c.store(true, Relaxed);
        }
    }

    /// A shell's history file, for the hints: read only, so bytes that are not UTF-8 (an old
    /// cp1251 line) are replaced rather than refused.
    pub async fn read_history(&self, app: &Mutex<App>, id: u64, path: &str) -> Result<String> {
        let bytes = self.sftp(app, id).await?.read_file(path, EDIT_LIMIT).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// For the editor: text up to 8 MiB in `encoding` (UTF-8 if None). Bytes that are not text
    /// in it are refused (`Error::NotText`) rather than garbled: saving would write the garbage back.
    pub async fn read_text(&self, app: &Mutex<App>, id: u64, path: &str, encoding: Option<&str>) -> Result<TextFile> {
        let enc = self::encoding(encoding)?;
        let bytes = self.sftp(app, id).await?.read_file(path, EDIT_LIMIT).await?;
        let hash = hex(&sftp::content_hash(&bytes));
        let (content, had_errors) = enc.decode_without_bom_handling(&bytes);
        if had_errors {
            return Err(Error::NotText(format!("{path} is not {} text", enc.name())));
        }
        // Some bytes decode to text that is written back as other bytes (Shift_JIS duplicates,
        // ISO-2022-JP half-width kana): a save would change lines nobody edited.
        if *enc.encode(&content).0 != *bytes {
            return Err(Error::NotText(format!("{path} would not be written back unchanged in {}", enc.name())));
        }
        Ok(TextFile { content: content.into_owned(), hash, encoding: enc.name().to_string() })
    }

    /// Save the editor's text if the file still has the content it was opened with (`hash`);
    /// returns the new hash. `sudo`: when the login cannot write, retry through sudo with this
    /// password (empty for passwordless sudo). The content it replaced goes to the file's local
    /// history (`App::file_versions`).
    #[allow(clippy::too_many_arguments)]
    pub async fn save_text(
        &self,
        app: &Mutex<App>,
        id: u64,
        path: &str,
        content: &str,
        hash: &str,
        encoding: Option<&str>,
        sudo: Option<&str>,
    ) -> Result<String> {
        let expected = unhex(hash).ok_or_else(|| Error::Invalid("bad content hash".into()))?;
        let enc = self::encoding(encoding)?;
        let (bytes, _, unmappable) = enc.encode(content);
        if unmappable {
            return Err(Error::Invalid(format!("some characters cannot be written in {}", enc.name())));
        }
        let (sftp, host) = self.conn(app, id).await?;
        let previous = sftp.save(path, &bytes, Some(expected), sudo).await?;
        // The file is saved by now: a history that cannot be written must not read as a failed save.
        let _ = super::lock(app).keep_version(&host, path, &previous, enc);
        Ok(hex(&sftp::content_hash(&bytes)))
    }

    /// Where `pattern` occurs under `dir` on the panel's server (grep there), at most 200 lines.
    pub async fn search(&self, app: &Mutex<App>, id: u64, dir: &str, pattern: &str, regex: bool) -> Result<SearchView> {
        if pattern.is_empty() {
            return Err(Error::Invalid("nothing to search for".into()));
        }
        let (found, truncated) = self.sftp(app, id).await?.grep(dir, pattern, regex, 200).await?;
        let matches = found.into_iter().map(|m| MatchView { path: m.path, line: m.line, text: m.text }).collect();
        Ok(SearchView { matches, truncated })
    }

    /// Its channel ends, and its connection unless a terminal's.
    pub async fn close_files(&self, id: u64) {
        let gone = self.files.lock().await.remove(&id);
        if let Some((f, _)) = gone {
            f.close().await;
        }
        self.changed().await;
    }
}

/// What a folder copy did.
#[derive(Debug, Serialize, Default, PartialEq)]
pub struct TreeCopied {
    pub files: u64,
    pub folders: u64,
    /// Left out, as paths inside the folder: symlinks, devices, names the destination cannot hold.
    pub skipped: Vec<String>,
}

/// A folder copy takes at most this many entries, and folders this deep.
const TREE_LIMIT: usize = 100_000;
const TREE_DEPTH: usize = 64;

/// One side of a folder copy: this computer or a panel's server.
enum Side {
    Local,
    Remote(Arc<sftp::Sftp>),
}

impl Side {
    /// `root` with the relative path `rel` under it, in this side's form.
    fn at(&self, root: &str, rel: &[String]) -> String {
        match self {
            Side::Local => {
                rel.iter().fold(std::path::PathBuf::from(root), |p, n| p.join(n)).to_string_lossy().into_owned()
            }
            Side::Remote(_) if rel.is_empty() => root.to_string(),
            Side::Remote(_) => format!("{}/{}", root.trim_end_matches('/'), rel.join("/")),
        }
    }

    /// Entries of a folder: name (None: not UTF-8), kind (a symlink as itself) and size.
    async fn list(&self, dir: &str) -> Result<Vec<(Option<String>, Kind, u64)>> {
        match self {
            Side::Remote(s) => Ok(s.list(dir).await?.into_iter().map(|e| (Some(e.name), e.kind, e.size)).collect()),
            Side::Local => {
                let mut out = Vec::new();
                for e in std::fs::read_dir(dir)? {
                    let e = e?;
                    let t = e.file_type()?;
                    let kind = if t.is_symlink() {
                        Kind::Symlink
                    } else if t.is_dir() {
                        Kind::Dir
                    } else if t.is_file() {
                        Kind::File
                    } else {
                        Kind::Other
                    };
                    let size = if kind == Kind::File { e.metadata()?.len() } else { 0 };
                    out.push((e.file_name().into_string().ok(), kind, size));
                }
                Ok(out)
            }
        }
    }

    /// A file's size (following a symlink).
    async fn size(&self, path: &str) -> Result<u64> {
        Ok(match self {
            Side::Local => std::fs::metadata(path)?.len(),
            Side::Remote(s) => s.stat(path).await?.size,
        })
    }

    async fn is_dir(&self, path: &str) -> bool {
        match self {
            Side::Local => Path::new(path).is_dir(),
            Side::Remote(s) => s.stat(path).await.is_ok_and(|e| e.kind == Kind::Dir),
        }
    }

    /// A folder, or one that is there already.
    async fn make_dir(&self, path: &str) -> Result<()> {
        let made: Result<()> = match self {
            Side::Local => std::fs::create_dir(path).map_err(Error::from),
            Side::Remote(s) => s.mkdir(path).await.map_err(Error::from),
        };
        match made {
            Err(_) if self.is_dir(path).await => Ok(()),
            r => r,
        }
    }
}

/// A name that is one entry where it goes: never a path ("..", a separator) and, on Windows, not
/// a name Windows takes for something else (a drive or stream with ':', a device such as NUL).
fn holdable(name: &str, windows: bool) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return false;
    }
    if !windows {
        return true;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    !(device
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 32))
}

fn cancelled() -> Error {
    Error::Ssh(sb_core::ssh::Error::Cancelled)
}

async fn copy_tree(
    src: &Side,
    root: &str,
    dst: &Side,
    dest: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<TreeCopied> {
    let windows = cfg!(windows) && matches!(dst, Side::Local);
    // The whole tree first: what is copied is what was there when the copy started.
    let (mut dirs, mut files, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    let folder = src.is_dir(root).await;
    let mut todo = if folder { vec![Vec::<String>::new()] } else { Vec::new() };
    if !folder {
        files.push((Vec::new(), src.size(root).await?));
    }
    while let Some(rel) = todo.pop() {
        if cancel.load(Relaxed) {
            return Err(cancelled());
        }
        for (name, kind, size) in src.list(&src.at(root, &rel)).await? {
            let mut p = rel.clone();
            match name {
                Some(n) if holdable(&n, windows) => p.push(n),
                n => {
                    p.push(n.unwrap_or_else(|| "?".into()));
                    skipped.push(p.join("/"));
                    continue;
                }
            }
            match kind {
                Kind::Dir if p.len() <= TREE_DEPTH => {
                    dirs.push(p.clone());
                    todo.push(p);
                }
                Kind::File => files.push((p, size)),
                _ => skipped.push(p.join("/")),
            }
            if dirs.len() + files.len() > TREE_LIMIT {
                return Err(Error::Invalid(format!(
                    "{root}: more than {TREE_LIMIT} files and folders; copy it in parts"
                )));
            }
        }
    }
    // Parents come before what is in them: a folder is listed before it is walked.
    if folder {
        dst.make_dir(dest).await?;
    }
    for d in &dirs {
        if cancel.load(Relaxed) {
            return Err(cancelled());
        }
        dst.make_dir(&dst.at(dest, d)).await?;
    }
    let total: u64 = files.iter().map(|(_, n)| n).sum();
    let mut base = 0;
    progress(0, total);
    for (rel, size) in &files {
        if cancel.load(Relaxed) {
            return Err(cancelled());
        }
        let (from, to) = (src.at(root, rel), dst.at(dest, rel));
        let each = |done: u64, _| progress(base + done.min(*size), total);
        match (src, dst) {
            (Side::Remote(s), Side::Local) => s.download(&from, Path::new(&to), cancel, each).await?,
            (Side::Local, Side::Remote(d)) => d.upload(Path::new(&from), &to, cancel, each).await?,
            (Side::Remote(s), Side::Remote(d)) => s.copy_to(&from, d, &to, cancel, each).await?,
            (Side::Local, Side::Local) => unreachable!("refused by Runtime::copy_tree"),
        }
        base += size;
    }
    progress(total, total);
    Ok(TreeCopied { files: files.len() as u64, folders: dirs.len() as u64 + u64::from(folder), skipped })
}

/// This computer's side of the file panel, sorted like the remote one (directories first).
pub fn list_local(dir: &Path) -> Result<Vec<EntryView>> {
    let mut out: Vec<EntryView> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let link = e.file_type().ok()?.is_symlink();
            // A symlink is shown as one; a broken one still lists.
            let meta = std::fs::metadata(e.path()).or_else(|_| e.metadata()).ok()?;
            #[cfg(unix)]
            let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777;
            #[cfg(not(unix))]
            let mode = 0;
            Some(EntryView {
                name: e.file_name().to_string_lossy().into_owned(),
                kind: if link {
                    "symlink"
                } else if meta.is_dir() {
                    "dir"
                } else if meta.is_file() {
                    "file"
                } else {
                    "other"
                },
                size: meta.len(),
                mode,
                mtime: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
                owner: None,
                group: None,
            })
        })
        .collect();
    out.sort_by(|a, b| (a.kind != "dir", &a.name).cmp(&(b.kind != "dir", &b.name)));
    Ok(out)
}

/// This computer's side, as a server's: a new folder.
pub fn local_mkdir(path: &Path) -> Result<()> {
    Ok(std::fs::create_dir(path)?)
}

/// A file, an empty folder, or a symlink itself (never what it points to).
pub fn local_remove(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() {
        return Ok(std::fs::remove_dir(path)?);
    }
    // A symlink to a folder is removed as a folder on Windows.
    std::fs::remove_file(path).or_else(|e| if meta.is_symlink() { std::fs::remove_dir(path) } else { Err(e) })?;
    Ok(())
}

/// Refuses to replace an existing `to` unless `replace` (the user confirmed it).
pub fn local_rename(from: &Path, to: &Path, replace: bool) -> Result<()> {
    if !replace && std::fs::symlink_metadata(to).is_ok() {
        return Err(Error::Invalid(format!("{} already exists", to.display())));
    }
    Ok(std::fs::rename(from, to)?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn hashes_round_trip_and_bad_ones_are_refused() {
        let h = [7u8; 32];
        assert_eq!(super::unhex(&super::hex(&h)), Some(h));
        assert_eq!(super::unhex("zz"), None);
        assert_eq!(super::unhex(&"g".repeat(64)), None);
    }

    #[test]
    fn folder_copy_names_stay_one_entry() {
        use super::holdable;
        for bad in ["", ".", "..", "a/b", "../x", "a\0b"] {
            assert!(!holdable(bad, false) && !holdable(bad, true), "{bad:?}");
        }
        assert!(holdable("a\\b", false) && holdable("a:b", false) && holdable("nul", false), "fine on a server");
        for bad in ["a\\b", "..\\x", "C:x", "f:stream", "NUL", "nul.txt", "COM1", "lpt9.log", "x.", "x ", "a*b"] {
            assert!(!holdable(bad, true), "{bad:?} on Windows");
        }
        assert!(holdable("COMMON", true) && holdable("con2.txt", true) && holdable(".bashrc", true));
    }

    #[test]
    fn local_folder_rename_and_remove() {
        let dir = std::env::temp_dir().join(format!("sb-app-local-ops-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a");
        super::local_mkdir(&a).unwrap();
        std::fs::write(a.join("f"), b"x").unwrap();
        std::fs::write(dir.join("g"), b"y").unwrap();
        // Not an empty folder, and no silent replacing.
        assert!(super::local_remove(&a).is_err());
        assert!(super::local_rename(&dir.join("g"), &a.join("f"), false).is_err());
        super::local_rename(&dir.join("g"), &a.join("f"), true).unwrap();
        assert_eq!(std::fs::read(a.join("f")).unwrap(), b"y");
        super::local_remove(&a.join("f")).unwrap();
        super::local_remove(&a).unwrap();
        assert!(!a.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
