//! Tmux AI-agent control and session artifact/upload helpers running over an open SSH terminal's session.

use super::{EntryView, Runtime, TextFile};
use crate::{Error, Result};
use sb_core::git::{self, GitCheckpoint, GitDiffResult, GitRepoInfo, HandoffReq, SpawnSessionReq};
use sb_core::herdr;
use sb_core::quick::{self, QuickRun, QuickRunReq};
use sb_core::sftp;
use sb_core::ssh;
use sb_core::tmux::{self, AgentKind, AgentProbe, PaneCapture, TmuxPane};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Max raw byte upload sent through IPC (`tmux_upload_bytes`); local path uploads stream any size.
const UPLOAD_BYTES_LIMIT: usize = 64 << 20;
/// Max artifact size read inline into the chat viewer.
const ARTIFACT_READ_LIMIT: u64 = 4 << 20;
/// A host without a running herdr-core is asked again after this long (hc may be started later).
const HERDR_RECHECK: Duration = Duration::from_secs(60);

fn unix_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

fn hex_hash(b: &[u8]) -> String {
    sb_core::sftp::content_hash(b).iter().map(|x| format!("{x:02x}")).collect()
}

impl Runtime {
    pub(super) async fn terminal_session(&self, id: u64) -> Result<Arc<ssh::Session>> {
        if let Some(t) = self.terminals.lock().await.get(&id) {
            return Ok(t.session.clone());
        }
        if let Some(s) = self.detached_sessions.lock().await.get(&id) {
            return Ok(s.clone());
        }
        Err(Error::Invalid(format!("no SSH terminal {id}")))
    }

    /// The herdr-core launcher of the terminal's host, checked at most once a minute while absent.
    async fn herdr_launcher(&self, terminal_id: u64, session: &ssh::Session) -> Option<herdr::Launcher> {
        if let Some((at, found)) = self.herdr.lock().unwrap_or_else(|e| e.into_inner()).get(&terminal_id)
            && (found.is_some() || at.elapsed() < HERDR_RECHECK)
        {
            return found.clone();
        }
        let found = herdr::detect(session).await.ok().flatten();
        self.herdr.lock().unwrap_or_else(|e| e.into_inner()).insert(terminal_id, (Instant::now(), found.clone()));
        found
    }

    async fn herdr_for(&self, terminal_id: u64, session: &ssh::Session) -> Result<herdr::Launcher> {
        self.herdr_launcher(terminal_id, session)
            .await
            .ok_or_else(|| Error::Invalid("herdr-core is not running on this host".into()))
    }

    /// Forget an unreachable core, so the next call detects it again.
    fn herdr_failed(&self, terminal_id: u64) {
        self.herdr.lock().unwrap_or_else(|e| e.into_inner()).remove(&terminal_id);
    }

    /// tmux panes and herdr-core terminals of the host, in one attention-ordered list. A host
    /// without tmux (Windows) still lists its herdr terminals.
    pub async fn tmux_list(&self, terminal_id: u64) -> Result<Vec<TmuxPane>> {
        let session = self.terminal_session(terminal_id).await?;
        let herdr_list = async {
            let hc = self.herdr_launcher(terminal_id, &session).await?;
            let listed = herdr::list(&session, &hc).await;
            if listed.is_err() {
                self.herdr_failed(terminal_id);
            }
            listed.ok()
        };
        let (panes, extra) = tokio::join!(tmux::list_panes(&session), herdr_list);
        let extra = extra.unwrap_or_default();
        let mut panes = match panes {
            Ok(p) => p,
            Err(_) if !extra.is_empty() => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        if !extra.is_empty() {
            panes.extend(extra);
            tmux::sort_panes(&mut panes);
        }
        Ok(panes)
    }

    pub async fn tmux_capture(&self, terminal_id: u64, pane_id: &str, lines: u32) -> Result<PaneCapture> {
        let session = self.terminal_session(terminal_id).await?;
        if herdr::is_herdr_pane(pane_id) {
            let hc = self.herdr_for(terminal_id, &session).await?;
            let cap = herdr::capture(&session, &hc, pane_id, lines).await;
            if cap.is_err() {
                self.herdr_failed(terminal_id);
            }
            return Ok(cap?);
        }
        Ok(tmux::capture_pane(&session, pane_id, lines).await?)
    }

    pub async fn tmux_send(&self, terminal_id: u64, pane_id: &str, text: &str, submit: bool) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        if herdr::is_herdr_pane(pane_id) {
            let hc = self.herdr_for(terminal_id, &session).await?;
            return Ok(herdr::send(&session, &hc, pane_id, text, submit).await?);
        }
        Ok(tmux::send_to_pane(&session, pane_id, text, submit).await?)
    }

    pub async fn tmux_send_key(&self, terminal_id: u64, pane_id: &str, key: &str) -> Result<()> {
        if herdr::is_herdr_pane(pane_id) {
            return self.tmux_send_keys(terminal_id, pane_id, &[key.to_string()]).await;
        }
        let session = self.terminal_session(terminal_id).await?;
        Ok(tmux::send_key(&session, pane_id, key).await?)
    }

    pub async fn tmux_send_keys(&self, terminal_id: u64, pane_id: &str, keys: &[String]) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        if herdr::is_herdr_pane(pane_id) {
            let hc = self.herdr_for(terminal_id, &session).await?;
            return Ok(herdr::send_keys(&session, &hc, pane_id, keys).await?);
        }
        Ok(tmux::send_keys_seq(&session, pane_id, keys).await?)
    }

    pub async fn tmux_probe_agent(
        &self,
        terminal_id: u64,
        pane_id: &str,
        agent: AgentKind,
        cwd: &str,
        model_hint: &str,
    ) -> Result<AgentProbe> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(tmux::probe_agent(&session, pane_id, agent, cwd, model_hint).await?)
    }

    /// Upload in-memory bytes (camera/gallery/pasted image/file) to `<cwd>/.omnimea-uploads/`
    /// with automatic fallback to `/tmp/omnimea-uploads/`. Returns the full remote path.
    pub async fn tmux_upload_bytes(&self, terminal_id: u64, cwd: &str, filename: &str, bytes: &[u8]) -> Result<String> {
        if bytes.len() > UPLOAD_BYTES_LIMIT {
            return Err(Error::Invalid(format!(
                "file is larger than the {} MiB inline upload limit",
                UPLOAD_BYTES_LIMIT >> 20
            )));
        }
        let session = self.terminal_session(terminal_id).await?;
        let sftp = sftp::open(&session).await?;
        let safe = tmux::safe_upload_name(filename);
        let stamp = unix_ms();
        let mut last_err = None;
        for dir in tmux::upload_dirs(cwd) {
            if sftp.stat(&dir).await.is_err()
                && let Err(e) = sftp.mkdir(&dir).await
                && sftp.stat(&dir).await.is_err()
            {
                last_err = Some(e);
                continue;
            }
            let remote = format!("{dir}/{stamp}-{safe}");
            match sftp.save(&remote, bytes, None, None).await {
                Ok(_) => return Ok(remote),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.map(Error::Ssh).unwrap_or_else(|| Error::Invalid("upload failed".into())))
    }

    /// Stream a single base64-encoded chunk (up to 8 MiB per call) via SFTP so large videos/files
    /// never bloat IPC JSON or hit RAM ceilings. Returns the remote upload path.
    pub async fn tmux_upload_chunk(
        &self,
        terminal_id: u64,
        cwd: &str,
        filename: &str,
        remote_path: Option<&str>,
        data_b64: &str,
    ) -> Result<String> {
        use base64ct::{Base64, Encoding};
        const MAX_CHUNK: usize = 8 << 20;
        let bytes = Base64::decode_vec(data_b64).map_err(|_| Error::Invalid("invalid base64 chunk".into()))?;
        if bytes.len() > MAX_CHUNK {
            return Err(Error::Invalid("upload chunk exceeds 8 MiB limit".into()));
        }
        let session = self.terminal_session(terminal_id).await?;
        let sftp = sftp::open(&session).await?;
        if let Some(existing) = remote_path.filter(|p| !p.trim().is_empty()) {
            // Strict trust boundary: only append to paths inside `.omnimea-uploads/` without traversal.
            if !existing.contains("/.omnimea-uploads/") || existing.contains("..") {
                return Err(Error::Invalid("refusing to append outside .omnimea-uploads".into()));
            }
            sftp.write_chunk(existing, false, &bytes).await?;
            return Ok(existing.to_string());
        }
        let safe = tmux::safe_upload_name(filename);
        let stamp = unix_ms();
        let mut last_err = None;
        for dir in tmux::upload_dirs(cwd) {
            if sftp.stat(&dir).await.is_err()
                && let Err(e) = sftp.mkdir(&dir).await
                && sftp.stat(&dir).await.is_err()
            {
                last_err = Some(e);
                continue;
            }
            let remote = format!("{dir}/{stamp}-{safe}");
            match sftp.write_chunk(&remote, true, &bytes).await {
                Ok(()) => return Ok(remote),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.map(Error::Ssh).unwrap_or_else(|| Error::Invalid("chunked upload failed".into())))
    }

    /// Stream a local file from disk via SFTP to `<cwd>/.omnimea-uploads/` (fallback `/tmp/omnimea-uploads/`).
    pub async fn tmux_upload_local(&self, terminal_id: u64, cwd: &str, local_path: &Path) -> Result<String> {
        if !local_path.is_file() {
            return Err(Error::Invalid(format!("{} is not a file", local_path.display())));
        }
        let session = self.terminal_session(terminal_id).await?;
        let sftp = sftp::open(&session).await?;
        let name = local_path.file_name().and_then(|n| n.to_str()).unwrap_or("attachment.bin");
        let safe = tmux::safe_upload_name(name);
        let stamp = unix_ms();
        let cancel = AtomicBool::new(false);
        let mut last_err = None;
        for dir in tmux::upload_dirs(cwd) {
            if sftp.stat(&dir).await.is_err()
                && let Err(e) = sftp.mkdir(&dir).await
                && sftp.stat(&dir).await.is_err()
            {
                last_err = Some(e);
                continue;
            }
            let remote = format!("{dir}/{stamp}-{safe}");
            match sftp.upload(local_path, &remote, &cancel, |_, _| {}).await {
                Ok(()) => return Ok(remote),
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.map(Error::Ssh).unwrap_or_else(|| Error::Invalid("upload failed".into())))
    }

    async fn expand_remote_tilde(sftp: &sftp::Sftp, raw: &str) -> Result<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "~" {
            return Ok(sftp.home().await?);
        }
        if let Some(rest) = trimmed.strip_prefix("~/") {
            let home = sftp.home().await?;
            return Ok(format!("{}/{}", home.trim_end_matches('/'), rest));
        }
        Ok(trimmed.to_string())
    }

    /// List entries in a session workspace directory over the terminal's SSH session.
    pub async fn tmux_list_dir(&self, terminal_id: u64, dir: &str) -> Result<Vec<EntryView>> {
        let session = self.terminal_session(terminal_id).await?;
        let sftp = sftp::open(&session).await?;
        let target = Self::expand_remote_tilde(&sftp, dir).await?;
        Ok(sftp.list(&target).await?.into_iter().map(EntryView::from).collect())
    }

    /// Read a text artifact over the terminal's SSH session for the inline viewer.
    pub async fn tmux_read_file(&self, terminal_id: u64, path: &str) -> Result<TextFile> {
        let session = self.terminal_session(terminal_id).await?;
        let sftp = sftp::open(&session).await?;
        let target = Self::expand_remote_tilde(&sftp, path).await?;
        let bytes = sftp.read_file(&target, ARTIFACT_READ_LIMIT).await?;
        if bytes.iter().take(8192).any(|&b| b == 0) {
            return Err(Error::NotText(format!("{target} appears to be a binary file")));
        }
        let hash = hex_hash(&bytes);
        let content =
            String::from_utf8(bytes).map_err(|_| Error::NotText(format!("{target} is not valid UTF-8 text")))?;
        Ok(TextFile { content, hash, encoding: "UTF-8".to_string() })
    }

    /// Download a binary/media/document artifact to a local scratch file for opening in the OS viewer.
    pub async fn tmux_download_file(&self, terminal_id: u64, remote: &str, local: &Path) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        let sftp = sftp::open(&session).await?;
        let target = Self::expand_remote_tilde(&sftp, remote).await?;
        let cancel = AtomicBool::new(false);
        Ok(sftp.download(&target, local, &cancel, |_, _| {}).await?)
    }

    /// Inspect git repo branches, worktrees, and optional `.omnimea-setup.sh` preview in `dir`.
    pub async fn tmux_repo_info(&self, terminal_id: u64, dir: &str) -> Result<GitRepoInfo> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(git::repo_info(&session, dir).await?)
    }

    /// Spawn a new tmux session (optionally creating a git worktree and running approved `.omnimea-setup.sh`).
    pub async fn tmux_spawn(&self, terminal_id: u64, req: &SpawnSessionReq) -> Result<TmuxPane> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(git::spawn_session(&session, req).await?)
    }

    /// Fetch modified/untracked files and bounded unified `git diff` in `dir`.
    pub async fn tmux_focus_client(
        &self,
        terminal_id: u64,
        session_name: &str,
        window_index: u32,
        pane_id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<bool> {
        if herdr::is_herdr_pane(pane_id) {
            return Ok(false); // a herdr terminal is entered with `hc attach`, never switched out-of-band
        }
        let session = self.terminal_session(terminal_id).await?;
        Ok(tmux::focus_client(&session, session_name, window_index, pane_id, cols, rows).await?)
    }

    /// Scroll a tmux pane's history out-of-band (`lines > 0` back, `< 0` forward, `0` leave copy
    /// mode). A herdr terminal has no such command: nothing happens.
    pub async fn tmux_scroll(&self, terminal_id: u64, pane_id: &str, lines: i32) -> Result<()> {
        if herdr::is_herdr_pane(pane_id) {
            return Ok(());
        }
        let session = self.terminal_session(terminal_id).await?;
        Ok(tmux::scroll_pane(&session, pane_id, lines).await?)
    }

    /// End the tmux session that holds `pane_id`, or the program of a herdr terminal (`hc kill`).
    pub async fn tmux_kill_session(&self, terminal_id: u64, pane_id: &str) -> Result<()> {
        if herdr::is_herdr_pane(pane_id) {
            let session = self.terminal_session(terminal_id).await?;
            let hc = self.herdr_for(terminal_id, &session).await?;
            return Ok(herdr::kill(&session, &hc, pane_id).await?);
        }
        let script = tmux::kill_session_script(pane_id)?;
        let session = self.terminal_session(terminal_id).await?;
        Ok(tmux::run_tmux(&session, &script, "tmux kill-session").await?)
    }

    /// Rename the tmux session that holds `pane_id`.
    pub async fn tmux_rename_session(&self, terminal_id: u64, pane_id: &str, name: &str) -> Result<()> {
        if herdr::is_herdr_pane(pane_id) {
            return Err(Error::Invalid("a herdr terminal is not a tmux session".into()));
        }
        let script = tmux::rename_session_script(pane_id, name)?;
        let session = self.terminal_session(terminal_id).await?;
        Ok(tmux::run_tmux(&session, &script, "tmux rename-session").await?)
    }

    /// Start a Quick Action (snippet) in its own window of the `omnimea-actions` tmux session.
    /// On a herdr-core host (`req.herdr`, Windows without tmux) it is an hc terminal of its own.
    pub async fn quick_run(&self, terminal_id: u64, req: &QuickRunReq) -> Result<QuickRun> {
        let session = self.terminal_session(terminal_id).await?;
        if req.herdr {
            let hc = self.herdr_for(terminal_id, &session).await?;
            return Ok(herdr::run_action(&session, &hc, req).await?);
        }
        Ok(quick::run(&session, req).await?)
    }

    /// Close a Quick Action window (refused for panes outside `omnimea-actions`).
    pub async fn quick_close(&self, terminal_id: u64, pane_id: &str) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        if herdr::is_herdr_pane(pane_id) {
            let hc = self.herdr_for(terminal_id, &session).await?;
            return Ok(herdr::close_action(&session, &hc, pane_id).await?);
        }
        Ok(quick::close(&session, pane_id).await?)
    }

    pub async fn tmux_git_diff(&self, terminal_id: u64, dir: &str) -> Result<GitDiffResult> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(git::diff_summary(&session, dir).await?)
    }

    pub async fn git_create_checkpoint(
        &self,
        terminal_id: u64,
        dir: &str,
        session_name: &str,
        label: &str,
    ) -> Result<GitCheckpoint> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(git::create_checkpoint(&session, dir, session_name, label).await?)
    }

    pub async fn git_list_checkpoints(
        &self,
        terminal_id: u64,
        dir: &str,
        session_name: &str,
    ) -> Result<Vec<GitCheckpoint>> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(git::list_checkpoints(&session, dir, session_name).await?)
    }

    pub async fn git_restore_checkpoint(
        &self,
        terminal_id: u64,
        dir: &str,
        session_name: &str,
        ref_name: &str,
    ) -> Result<GitCheckpoint> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(git::restore_checkpoint(&session, dir, session_name, ref_name).await?)
    }

    pub async fn tmux_handoff(&self, terminal_id: u64, req: &HandoffReq) -> Result<TmuxPane> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(git::handoff_session(&session, req).await?)
    }
}
