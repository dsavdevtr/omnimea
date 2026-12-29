//! SFTP over an SSH session: browse, permissions, transfers with resume, and saving edited files
//! (atomically when possible, through sudo when the login lacks the rights).

use crate::ssh::{Error, Session, quote};
use russh_sftp::client::SftpSession;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

const CHUNK: usize = 256 * 1024;
/// Largest file `save` reads back as the previous version.
const MAX_EDIT: u64 = 64 << 20;
/// A folder search stops after this long (where the host has `timeout`).
const GREP_SECS: u32 = 60;

fn err(path: &str, e: SftpError) -> Error {
    match e {
        SftpError::Status(s) if s.status_code == StatusCode::PermissionDenied => Error::PermissionDenied(path.into()),
        e => Error::Sftp(format!("{path}: {e}")),
    }
}

fn io_err(path: &Path, e: std::io::Error) -> Error {
    Error::Sftp(format!("{}: {e}", path.display()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Dir,
    File,
    Symlink,
    Other,
}

/// A line found by `Sftp::grep`.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub path: String,
    pub line: u64,
    pub text: String,
}

/// One directory entry, as the file panel shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    // shortcut: names that are not UTF-8 are shown lossily and cannot be opened; keep bytes if it matters.
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// Permission bits (`0o755`), without the file type.
    pub mode: u32,
    pub mtime: Option<u32>,
    pub owner: Option<String>,
    pub group: Option<String>,
}

fn entry(name: String, a: &FileAttributes) -> Entry {
    let kind = if a.is_dir() {
        Kind::Dir
    } else if a.is_symlink() {
        Kind::Symlink
    } else if a.is_regular() {
        Kind::File
    } else {
        Kind::Other
    };
    Entry {
        name,
        kind,
        size: a.size.unwrap_or(0),
        mode: a.permissions.unwrap_or(0) & 0o7777,
        mtime: a.mtime,
        owner: a.user.clone().or(a.uid.map(|u| u.to_string())),
        group: a.group.clone().or(a.gid.map(|g| g.to_string())),
    }
}

/// `dir/name` for a remote path.
fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') { format!("{dir}{name}") } else { format!("{dir}/{name}") }
}

fn parent(path: &str) -> &str {
    match path.rfind('/') {
        Some(0) => "/",
        Some(i) => &path[..i],
        None => ".",
    }
}

fn tmp_name(path: &str, tag: &str) -> String {
    let name = &path[path.rfind('/').map_or(0, |i| i + 1)..];
    let rnd: [u8; 4] = rand_bytes();
    join(parent(path), &format!(".{name}.{tag}-{:02x}{:02x}{:02x}{:02x}", rnd[0], rnd[1], rnd[2], rnd[3]))
}

fn rand_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("OS random generator unavailable");
    b
}

pub struct Sftp {
    sftp: SftpSession,
    session: Arc<Session>,
}

pub async fn open(session: &Arc<Session>) -> Result<Sftp, Error> {
    let ch = session.handle().channel_open_session().await?;
    ch.request_subsystem(true, "sftp").await?;
    let sftp = SftpSession::new(ch.into_stream()).await.map_err(|e| err("sftp", e))?;
    Ok(Sftp { sftp, session: session.clone() })
}

impl Sftp {
    /// Its connection is gone (keepalives unanswered, the server went away).
    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }
    /// The connection it runs over.
    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }
    /// End its channel; the connection may be a terminal's too.
    pub async fn close(&self) {
        let _ = self.sftp.close().await;
    }
    /// The login's home directory.
    pub async fn home(&self) -> Result<String, Error> {
        self.sftp.canonicalize(".").await.map(|p| p.to_string()).map_err(|e| err(".", e))
    }

    /// Directories first, then by name; `.` and `..` left out.
    pub async fn list(&self, dir: &str) -> Result<Vec<Entry>, Error> {
        let mut out: Vec<Entry> = self
            .sftp
            .read_dir(dir)
            .await
            .map_err(|e| err(dir, e))?
            .map(|e| entry(e.file_name().to_string(), &e.metadata()))
            .filter(|e| e.name != "." && e.name != "..")
            .collect();
        out.sort_by(|a, b| (a.kind != Kind::Dir, &a.name).cmp(&(b.kind != Kind::Dir, &b.name)));
        Ok(out)
    }

    pub async fn stat(&self, path: &str) -> Result<Entry, Error> {
        let a = self.sftp.metadata(path).await.map_err(|e| err(path, e))?;
        Ok(entry(path.rsplit('/').next().unwrap_or(path).to_string(), &a))
    }

    pub async fn chmod(&self, path: &str, mode: u32) -> Result<(), Error> {
        let attrs = FileAttributes { permissions: Some(mode & 0o7777), ..FileAttributes::empty() };
        self.sftp.set_metadata(path, attrs).await.map_err(|e| err(path, e))
    }

    pub async fn mkdir(&self, path: &str) -> Result<(), Error> {
        self.sftp.create_dir(path).await.map_err(|e| err(path, e))
    }

    /// Remove a file, an empty directory, or a symlink itself (never what it points to).
    pub async fn remove(&self, path: &str) -> Result<(), Error> {
        let a = self.sftp.symlink_metadata(path).await.map_err(|e| err(path, e))?;
        if a.is_dir() { self.sftp.remove_dir(path).await } else { self.sftp.remove_file(path).await }
            .map_err(|e| err(path, e))
    }

    /// Rename, replacing `to` if it exists (posix-rename when the server has it).
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), Error> {
        if self.sftp.posix_rename(from, to).await.map_err(|e| err(from, e))? {
            return Ok(());
        }
        if self.sftp.try_exists(to).await.unwrap_or(false) {
            self.sftp.remove_file(to).await.map_err(|e| err(to, e))?;
        }
        self.sftp.rename(from, to).await.map_err(|e| err(from, e))
    }

    /// Download `remote` to `local`. Data goes to a private `.part` file named after the source
    /// (path, size, mtime), so an interrupted or cancelled transfer resumes where it stopped, a
    /// different or changed source never continues it, and `local` appears only when complete,
    /// with the remote permissions minus group/other write. `progress(done, total)` follows chunks.
    pub async fn download(
        &self,
        remote: &str,
        local: &Path,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<(), Error> {
        let meta = self.sftp.metadata(remote).await.map_err(|e| err(remote, e))?;
        if meta.is_dir() {
            return Err(Error::Sftp(format!("{remote} is a directory")));
        }
        let total = meta.size.unwrap_or(0);
        let mut part = local.as_os_str().to_owned();
        part.push(format!(".{}.part", part_tag(remote, total, meta.mtime.map(u64::from))));
        let part = PathBuf::from(part);
        let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        let offset = if have <= total { have } else { 0 };
        let mut src = self.sftp.open(remote).await.map_err(|e| err(remote, e))?;
        src.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| io_err(Path::new(remote), e))?;
        let mut opts = tokio::fs::OpenOptions::new();
        opts.create(true).write(true).truncate(offset == 0);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut dst = opts.open(&part).await.map_err(|e| io_err(&part, e))?;
        dst.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| io_err(&part, e))?;
        let done = copy_chunks(&mut src, &mut dst, offset, total, cancel, &mut progress)
            .await
            .map_err(|e| transfer_err(remote, e))?;
        dst.sync_all().await.map_err(|e| io_err(&part, e))?;
        // More than stat said is fine (a growing log, read to its end); less means it was cut.
        if done < total {
            return Err(Error::Sftp(format!("{remote}: got {done} of {total} bytes; try again to resume")));
        }
        #[cfg(unix)]
        if let Some(mode) = meta.permissions {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(mode & 0o755);
            tokio::fs::set_permissions(&part, perms).await.map_err(|e| io_err(&part, e))?;
        }
        tokio::fs::rename(&part, local).await.map_err(|e| io_err(local, e))
    }

    /// Upload `local` to `remote` (see `receive` for resume, symlinks and permissions).
    pub async fn upload(
        &self,
        local: &Path,
        remote: &str,
        cancel: &AtomicBool,
        progress: impl FnMut(u64, u64),
    ) -> Result<(), Error> {
        let meta = std::fs::metadata(local).map_err(|e| io_err(local, e))?;
        let mtime =
            meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
        #[cfg(unix)]
        let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777;
        #[cfg(not(unix))]
        let mode = 0o644;
        let mut src = tokio::fs::File::open(local).await.map_err(|e| io_err(local, e))?;
        let source = format!("local:{}", local.display());
        self.receive(&mut src, remote, &source, meta.len(), mtime, mode, cancel, progress).await
    }

    /// Copy `path` here to `dest_path` on another server, streamed through this computer.
    pub async fn copy_to(
        &self,
        path: &str,
        dest: &Sftp,
        dest_path: &str,
        cancel: &AtomicBool,
        progress: impl FnMut(u64, u64),
    ) -> Result<(), Error> {
        let meta = self.sftp.metadata(path).await.map_err(|e| err(path, e))?;
        let mode = meta.permissions.unwrap_or(0o644) & 0o7777;
        let mut src = self.sftp.open(path).await.map_err(|e| err(path, e))?;
        let (total, mtime) = (meta.size.unwrap_or(0), meta.mtime.map(u64::from));
        dest.receive(&mut src, dest_path, &format!("sftp:{path}"), total, mtime, mode, cancel, progress).await
    }

    /// Write `src` to `dest` on this server through a private `.part` file named after the source,
    /// resuming a previous attempt, then rename it into place. An existing file keeps its
    /// permissions (a new one gets `new_mode`); a symlink keeps pointing to the new content.
    #[allow(clippy::too_many_arguments)]
    async fn receive(
        &self,
        src: &mut (impl AsyncRead + AsyncSeek + Unpin),
        dest: &str,
        source: &str,
        total: u64,
        mtime: Option<u64>,
        new_mode: u32,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<(), Error> {
        let existing = self.sftp.metadata(dest).await.ok();
        if existing.as_ref().is_some_and(FileAttributes::is_dir) {
            return Err(Error::Sftp(format!("{dest} is a directory")));
        }
        let target = match existing {
            Some(_) => self.sftp.canonicalize(dest).await.map_err(|e| err(dest, e))?.to_string(),
            None => dest.to_string(),
        };
        let mode = existing.and_then(|a| a.permissions).map_or(new_mode, |p| p & 0o7777);
        let part = format!("{target}.{}.part", part_tag(source, total, mtime));
        let have = self.sftp.metadata(&part).await.ok().and_then(|a| a.size).unwrap_or(0);
        let offset = if have <= total { have } else { 0 };
        let flags =
            OpenFlags::WRITE | OpenFlags::CREATE | if offset == 0 { OpenFlags::TRUNCATE } else { OpenFlags::empty() };
        let private = FileAttributes { permissions: Some(0o600), ..FileAttributes::empty() };
        let mut dst =
            self.sftp.open_with_flags_and_attributes(&part, flags, private).await.map_err(|e| err(&part, e))?;
        dst.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| io_err(Path::new(&part), e))?;
        src.seek(std::io::SeekFrom::Start(offset)).await.map_err(|e| io_err(Path::new(source), e))?;
        copy_chunks(src, &mut dst, offset, total, cancel, &mut progress).await.map_err(|e| transfer_err(dest, e))?;
        dst.shutdown().await.map_err(|e| io_err(Path::new(&part), e))?;
        let final_mode = FileAttributes { permissions: Some(mode), ..FileAttributes::empty() };
        self.sftp.set_metadata(&part, final_mode).await.map_err(|e| err(&part, e))?;
        self.rename(&part, &target).await
    }

    /// Read at most `limit` bytes; more is an error (stat sizes can be wrong: /proc, devices, a
    /// file growing, a lying server).
    async fn read_limited(&self, path: &str, limit: u64) -> Result<Vec<u8>, Error> {
        let mut f = self.sftp.open(path).await.map_err(|e| err(path, e))?;
        let mut out = Vec::new();
        (&mut f).take(limit + 1).read_to_end(&mut out).await.map_err(|e| io_err(Path::new(path), e))?;
        if out.len() as u64 > limit {
            return Err(Error::Sftp(format!("{path}: larger than {limit} bytes, too large to open here")));
        }
        Ok(out)
    }

    /// Files under `dir` that contain `pattern` (fixed text, or an extended regex with `regex`),
    /// text files only, at most `max` matches; true when there may be more (over `max`, or the
    /// search ran out of time). Runs `grep` on the host over this panel's connection; pattern and
    /// directory are quoted, never interpreted. An error is reported only when nothing was found:
    /// unreadable files on the way are left out quietly (`-s`).
    pub async fn grep(&self, dir: &str, pattern: &str, regex: bool, max: usize) -> Result<(Vec<Match>, bool), Error> {
        let mode = if regex { "-E" } else { "-F" };
        // --null: a NUL after each file name, so names with ':' still split right (not -Z: on
        // macOS and BSD that means "decompress"). Where `timeout` exists, a search left running
        // (from /, or stuck on a device file) stops after a minute. grep's status goes past the
        // pipe on stderr.
        let cmd = format!(
            "t=; command -v timeout >/dev/null 2>&1 && t='timeout {GREP_SECS}'; \
             {{ $t grep -rnIs --null {mode} -e {} -- {}; echo \"status $?\" >&2; }} | head -n {}",
            quote(pattern),
            quote(dir),
            max + 1
        );
        let (mut out, mut err) = (Vec::new(), Vec::new());
        self.session
            .exec(&crate::ssh::sh(&cmd), |e, d| if e { err.extend_from_slice(d) } else { out.extend_from_slice(d) })
            .await?;
        let err = String::from_utf8_lossy(&err);
        let status = err.lines().rev().find_map(|l| l.strip_prefix("status ")?.trim().parse::<u32>().ok());
        let mut found: Vec<Match> = out
            .split(|b| *b == b'\n')
            .filter_map(|l| {
                let nul = l.iter().position(|b| *b == 0)?;
                let rest = String::from_utf8_lossy(&l[nul + 1..]);
                let (line, text) = rest.split_once(':')?;
                Some(Match {
                    path: String::from_utf8_lossy(&l[..nul]).into_owned(),
                    line: line.parse().ok()?,
                    text: text.chars().take(300).collect(),
                })
            })
            .collect();
        let timed_out = status == Some(124);
        if found.is_empty() && timed_out {
            return Err(Error::Sftp(format!("{dir}: the search ran over {GREP_SECS} s and was stopped")));
        }
        if found.is_empty() && !matches!(status, Some(0 | 1)) {
            let msg: Vec<&str> = err.lines().filter(|l| !l.starts_with("status ")).collect();
            return Err(Error::Sftp(format!("{dir}: grep failed: {}", msg.join("; "))));
        }
        let more = found.len() > max || timed_out;
        found.truncate(max);
        Ok((found, more))
    }

    /// A whole file, or None when there is none (larger than `limit` bytes: an error).
    pub async fn read_if_any(&self, path: &str, limit: u64) -> Result<Option<Vec<u8>>, Error> {
        match self.sftp.metadata(path).await {
            Err(SftpError::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(None),
            Err(e) => Err(err(path, e)),
            Ok(_) => self.read_limited(path, limit).await.map(Some),
        }
    }

    /// Read a file for the editor; refuses files larger than `limit` bytes.
    pub async fn read_file(&self, path: &str, limit: u64) -> Result<Vec<u8>, Error> {
        self.read_limited(path, limit).await
    }

    /// Save edited content. Returns the previous content, for the local version history.
    ///
    /// - `expected`: hash (`content_hash`) of the content the user opened; if the file changed on
    ///   the server since, nothing is written (`Error::Changed`).
    /// - Symlinks are followed: the link stays, its target gets the new content.
    /// - Normally the new content is written to a temp file next to the target and renamed over it
    ///   with the old permissions, so a dropped connection never leaves a half-written file.
    ///   If the directory is not writable or the file has another owner or group, the file is
    ///   rewritten in place instead (a rename would change them).
    /// - `sudo`: when the login cannot write, retry through `sudo` (Some("") for passwordless sudo).
    // shortcut: a file with several hard links is replaced by the rename, so the other names keep
    // the old content (SFTP v3 does not report link counts); detect via `stat -c %h` if it matters.
    pub async fn save(
        &self,
        path: &str,
        content: &[u8],
        expected: Option<[u8; 32]>,
        sudo: Option<&str>,
    ) -> Result<Vec<u8>, Error> {
        let real = match self.sftp.canonicalize(path).await {
            Ok(p) => p.to_string(),
            Err(_) => path.to_string(), // a new file
        };
        let old = self.sftp.metadata(&real).await.ok();
        let previous = match &old {
            None => Vec::new(),
            Some(_) => match self.read_limited(&real, MAX_EDIT).await {
                Ok(p) => p,
                Err(Error::PermissionDenied(_)) if sudo.is_some() => self.sudo_read(&real, sudo.unwrap_or("")).await?,
                Err(e) => return Err(e),
            },
        };
        if expected.is_some_and(|h| h != content_hash(&previous)) {
            return Err(Error::Changed(path.into()));
        }
        match self.write_atomic(&real, content, old.as_ref()).await {
            Ok(()) => return Ok(previous),
            Err(Error::PermissionDenied(_)) => {}
            Err(e) => return Err(e),
        }
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE;
        let in_place = async {
            let mut f = self.sftp.open_with_flags(&real, flags).await.map_err(|e| err(&real, e))?;
            f.write_all(content).await.map_err(|e| io_err(Path::new(&real), e))?;
            f.shutdown().await.map_err(|e| io_err(Path::new(&real), e))
        };
        match (in_place.await, sudo) {
            (Ok(()), _) => Ok(previous),
            (Err(Error::PermissionDenied(_)), Some(pw)) => self.sudo_write(&real, content, pw).await.map(|()| previous),
            (Err(e), _) => Err(e),
        }
    }

    /// Stream a single chunk to `path` (creating/truncating when `create` is true, appending otherwise).
    pub async fn write_chunk(&self, path: &str, create: bool, chunk: &[u8]) -> Result<(), Error> {
        let flags = if create {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE
        } else {
            OpenFlags::WRITE | OpenFlags::APPEND
        };
        let mut f = self.sftp.open_with_flags(path, flags).await.map_err(|e| err(path, e))?;
        f.write_all(chunk).await.map_err(|e| io_err(Path::new(path), e))?;
        f.shutdown().await.map_err(|e| io_err(Path::new(path), e))
    }

    /// Temp file next to `real`, old permissions, rename over. PermissionDenied when the directory
    /// is not writable or the file's owner or group differs from a new file's.
    async fn write_atomic(&self, real: &str, content: &[u8], old: Option<&FileAttributes>) -> Result<(), Error> {
        let tmp = tmp_name(real, "sbsave");
        let flags = OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE;
        let private = FileAttributes { permissions: Some(0o600), ..FileAttributes::empty() };
        let mut f = self.sftp.open_with_flags_and_attributes(&tmp, flags, private).await.map_err(|e| err(real, e))?;
        let written = async {
            f.write_all(content).await.map_err(|e| io_err(Path::new(&tmp), e))?;
            f.shutdown().await.map_err(|e| io_err(Path::new(&tmp), e))?;
            let mine = self.sftp.metadata(&tmp).await.map_err(|e| err(&tmp, e))?;
            if let Some(old) = old {
                if (old.uid, old.gid) != (mine.uid, mine.gid) {
                    return Err(Error::PermissionDenied(real.into()));
                }
                let mode =
                    FileAttributes { permissions: old.permissions.map(|p| p & 0o7777), ..FileAttributes::empty() };
                self.sftp.set_metadata(&tmp, mode).await.map_err(|e| err(&tmp, e))?;
            }
            self.rename(&tmp, real).await
        }
        .await;
        if written.is_err() {
            let _ = self.sftp.remove_file(&tmp).await;
        }
        written
    }

    /// `sudo` reading the password from stdin, or `sudo -n` when there is none.
    fn sudo(password: &str) -> (&'static str, Option<Zeroizing<Vec<u8>>>) {
        match password {
            "" => ("sudo -n --", None),
            pw => ("sudo -S -p '' --", Some(Zeroizing::new(format!("{pw}\n").into_bytes()))),
        }
    }

    /// Run a command; its stdout (at most MAX_EDIT bytes) on success, its stderr as the error.
    async fn run(&self, cmd: &str, input: Option<&[u8]>) -> Result<Vec<u8>, Error> {
        let (mut out, mut errs, mut over) = (Vec::new(), Vec::new(), false);
        let status = self
            .session
            .exec_input(&crate::ssh::sh(cmd), input, |is_err, d| {
                let buf = if is_err { &mut errs } else { &mut out };
                if (buf.len() + d.len()) as u64 > MAX_EDIT {
                    over = true;
                } else {
                    buf.extend_from_slice(d);
                }
            })
            .await?;
        match (status, over) {
            (_, true) => Err(Error::Sftp("command output too large".into())),
            (Some(0), _) => Ok(out),
            _ => Err(Error::Sftp(String::from_utf8_lossy(&errs).trim().to_string())),
        }
    }

    async fn sudo_read(&self, real: &str, password: &str) -> Result<Vec<u8>, Error> {
        let (sudo, input) = Self::sudo(password);
        self.run(&format!("{sudo} cat -- {}", quote(real)), input.as_deref().map(|v| v.as_slice())).await
    }

    /// The content goes through stdin into a new private temp file whose name we choose (nothing is
    /// parsed from the login shell's output), then `sudo cp` copies it over the file: cp opens the
    /// source before truncating the target, and keeps the target's owner and permissions. The temp
    /// file is removed in every case.
    async fn sudo_write(&self, real: &str, content: &[u8], password: &str) -> Result<(), Error> {
        let rnd: [u8; 8] = rand_bytes();
        let tmp = format!("/tmp/.sbsave-{}", rnd.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let t = quote(&tmp);
        // noclobber: refuse to follow a planted file or link of that name.
        let (sudo, input) = Self::sudo(password);
        let copied = match self.run(&format!("set -C; umask 077; cat > {t}"), Some(content)).await {
            Ok(_) => {
                self.run(&format!("{sudo} cp -- {t} {}", quote(real)), input.as_deref().map(|v| v.as_slice())).await
            }
            Err(e) => Err(e),
        };
        let removed = self.run(&format!("rm -f -- {t}"), None).await;
        copied.map_err(|e| Error::Sftp(format!("{real}: sudo: {e}")))?;
        removed.map(|_| ())
    }
}

fn transfer_err(path: &str, e: std::io::Error) -> Error {
    match e.kind() {
        std::io::ErrorKind::Interrupted => Error::Cancelled,
        _ => Error::Sftp(format!("{path}: {e}")),
    }
}

/// Copy to the end in chunks with progress, stopping early on `cancel` (as `Interrupted`).
/// Whatever happens, what was written is flushed, so the next attempt resumes from it.
async fn copy_chunks(
    src: &mut (impl AsyncRead + Unpin),
    dst: &mut (impl AsyncWrite + Unpin),
    mut done: u64,
    total: u64,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64, u64),
) -> std::io::Result<u64> {
    progress(done, total);
    let mut buf = vec![0u8; CHUNK];
    let copied = loop {
        if cancel.load(Relaxed) {
            break Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "cancelled"));
        }
        match src.read(&mut buf).await {
            Ok(0) => break Ok(done),
            Ok(n) => {
                if let Err(e) = dst.write_all(&buf[..n]).await {
                    break Err(e);
                }
                done += n as u64;
                progress(done, total);
            }
            Err(e) => break Err(e),
        }
    };
    let flushed = dst.flush().await;
    copied.and_then(|d| flushed.map(|()| d))
}

/// 8 hex digits naming a partial file after its source, so only the same source resumes it.
fn part_tag(source: &str, size: u64, mtime: Option<u64>) -> String {
    let h = content_hash(format!("{source}\0{size}\0{mtime:?}").as_bytes());
    h[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// Hash of file content as `Sftp::save` compares it.
pub fn content_hash(content: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(content).into()
}
