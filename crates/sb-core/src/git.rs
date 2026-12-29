//! Safe SSH Git operations for Agent workflows: repo/worktree discovery, new session/worktree spawn
//! (with explicit user-approved `.omnimea-setup.sh`), and bounded `git diff` for inline review.

use crate::detect::launch_command_for;
use crate::ssh::{Error, Session, quote, sh};
use crate::tmux::{self, AgentKind, TmuxPane};
use serde::{Deserialize, Serialize};

const MAX_DIFF_BYTES: usize = 512 * 1024;
const MAX_SETUP_PREVIEW_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: String,
    pub head: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitRepoInfo {
    pub is_repo: bool,
    pub root: String,
    pub current_branch: String,
    pub branches: Vec<String>,
    pub worktrees: Vec<WorktreeInfo>,
    pub setup_script_path: Option<String>,
    pub setup_script_preview: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpawnSessionReq {
    pub session_name: String,
    pub dir: String,
    pub agent: AgentKind,
    #[serde(default)]
    pub create_worktree: bool,
    #[serde(default)]
    pub branch_name: String,
    #[serde(default)]
    pub base_branch: String,
    /// Must ONLY be true when the user explicitly reviewed and approved `.omnimea-setup.sh`.
    #[serde(default)]
    pub run_setup_script: bool,
    #[serde(default)]
    pub initial_prompt: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiffFile {
    pub path: String,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitDiffResult {
    pub is_repo: bool,
    pub root: String,
    pub branch: String,
    pub files: Vec<DiffFile>,
    pub diff: String,
    pub truncated: bool,
}

/// Strictly validate a tmux session name against shell/target injection.
pub fn validate_session_name(name: &str) -> Result<(), Error> {
    let t = name.trim();
    if t.is_empty()
        || t.len() > 64
        || t.starts_with('-')
        || !t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(Error::Config(format!("invalid tmux session name: {name}")));
    }
    Ok(())
}

/// Strictly validate a git branch name (safe ref chars, no `..`, no leading `-`, no whitespace).
pub fn validate_branch_name(name: &str) -> Result<(), Error> {
    let t = name.trim();
    if t.is_empty()
        || t.len() > 100
        || t.starts_with('-')
        || t.starts_with('/')
        || t.ends_with('/')
        || t.ends_with('.')
        || t.contains("..")
        || t.contains("//")
        || t.contains("@{")
        || !t.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'/' | b'.'))
    {
        return Err(Error::Config(format!("invalid git branch name: {name}")));
    }
    Ok(())
}

/// Validate a remote directory path (non-empty, no NUL or control characters).
pub fn validate_dir(dir: &str) -> Result<(), Error> {
    let t = dir.trim();
    if t.is_empty() || t.len() > 1024 || t.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(Error::Config("invalid remote directory path".into()));
    }
    Ok(())
}

fn expand_tilde_shell(dir: &str) -> String {
    let t = dir.trim();
    if t == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = t.strip_prefix("~/") {
        format!("\"$HOME/\"{}", quote(rest))
    } else {
        quote(t)
    }
}

/// Inspect git repository metadata, branches, worktrees, and optional `.omnimea-setup.sh` preview.
pub async fn repo_info(session: &Session, dir: &str) -> Result<GitRepoInfo, Error> {
    validate_dir(dir)?;
    let qdir = expand_tilde_shell(dir);
    let script = format!(
        r#"cd {qdir} 2>/dev/null || exit 0
ROOT=$(git rev-parse --show-toplevel 2>/dev/null || true)
[ -n "$ROOT" ] || exit 0
printf 'ROOT\t%s\n' "$ROOT"
BR=$(git symbolic-ref --short HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null || true)
printf 'BRANCH\t%s\n' "$BR"
printf -- '---OMNIMEA-%s---\n' BRANCHES
git branch --format='%(refname:short)' 2>/dev/null | head -n 40 || true
printf -- '---OMNIMEA-%s---\n' WORKTREES
git worktree list --porcelain 2>/dev/null || true
printf -- '---OMNIMEA-%s---\n' SETUP
if [ -f "$ROOT/.omnimea-setup.sh" ]; then
  printf 'PATH\t%s/.omnimea-setup.sh\n' "$ROOT"
  head -c {MAX_SETUP_PREVIEW_BYTES} "$ROOT/.omnimea-setup.sh" 2>/dev/null || true
fi"#
    );
    let mut out = Vec::new();
    let _ = session
        .exec(&sh(&script), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    Ok(parse_repo_info(&String::from_utf8_lossy(&out)))
}

pub fn parse_repo_info(raw: &str) -> GitRepoInfo {
    let mut info = GitRepoInfo::default();
    let (head_part, rest1) = match raw.split_once("---OMNIMEA-BRANCHES---") {
        Some(p) => p,
        None => return info,
    };
    for line in head_part.lines() {
        if let Some(v) = line.strip_prefix("ROOT\t") {
            info.root = v.trim().to_string();
            info.is_repo = !info.root.is_empty();
        } else if let Some(v) = line.strip_prefix("BRANCH\t") {
            info.current_branch = v.trim().to_string();
        }
    }
    if !info.is_repo {
        return info;
    }
    let (branches_part, rest2) = rest1.split_once("---OMNIMEA-WORKTREES---").unwrap_or((rest1, ""));
    info.branches = branches_part.lines().map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();

    let (wt_part, setup_part) = rest2.split_once("---OMNIMEA-SETUP---").unwrap_or((rest2, ""));
    let mut cur = WorktreeInfo::default();
    for line in wt_part.lines() {
        let t = line.trim();
        if t.is_empty() {
            if !cur.path.is_empty() {
                info.worktrees.push(std::mem::take(&mut cur));
            }
        } else if let Some(p) = t.strip_prefix("worktree ") {
            cur.path = p.trim().to_string();
        } else if let Some(h) = t.strip_prefix("HEAD ") {
            cur.head = h.trim().chars().take(8).collect();
        } else if let Some(b) = t.strip_prefix("branch ") {
            cur.branch = b.trim().strip_prefix("refs/heads/").unwrap_or(b.trim()).to_string();
        }
    }
    if !cur.path.is_empty() {
        info.worktrees.push(cur);
    }

    let setup_trim = setup_part.trim_start_matches(['\r', '\n']);
    if let Some((first, body)) = setup_trim.split_once('\n') {
        if let Some(p) = first.strip_prefix("PATH\t") {
            info.setup_script_path = Some(p.trim().to_string());
            info.setup_script_preview = Some(body.to_string());
        }
    } else if let Some(p) = setup_trim.strip_prefix("PATH\t") {
        info.setup_script_path = Some(p.trim().to_string());
        info.setup_script_preview = Some(String::new());
    }

    info
}

/// Spawn a new tmux session (optionally creating a Git worktree and running user-approved
/// `.omnimea-setup.sh`), launch the chosen agent, and optionally send an initial prompt.
pub async fn spawn_session(session: &Session, req: &SpawnSessionReq) -> Result<TmuxPane, Error> {
    validate_session_name(&req.session_name)?;
    validate_dir(&req.dir)?;
    if req.create_worktree {
        validate_branch_name(&req.branch_name)?;
        if !req.base_branch.trim().is_empty() {
            validate_branch_name(&req.base_branch)?;
        }
    }

    let qdir = expand_tilde_shell(&req.dir);
    let qsess = quote(req.session_name.trim());
    let agent_cmd = launch_command_for(req.agent);
    let setup_flag = if req.run_setup_script { "1" } else { "0" };

    let wt_block = if req.create_worktree {
        let qbr = quote(req.branch_name.trim());
        let safe_slug: String = req
            .branch_name
            .trim()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '-' })
            .collect();
        let qslug = quote(&safe_slug);
        let qbase = if req.base_branch.trim().is_empty() { String::new() } else { quote(req.base_branch.trim()) };
        format!(
            r#"ROOT=$(git -C "$TARGET" rev-parse --show-toplevel) || {{ echo "not a git repository" >&2; exit 1; }}
PARENT=$(dirname "$ROOT")
BASE_NAME=$(basename "$ROOT")
WT_DIR="$PARENT/${{BASE_NAME}}-wt-{qslug}"
if git -C "$ROOT" show-ref --verify --quiet "refs/heads/"{qbr}; then
  git -C "$ROOT" worktree add "$WT_DIR" {qbr}
else
  git -C "$ROOT" worktree add -b {qbr} "$WT_DIR" {qbase}
fi
TARGET="$WT_DIR"
if [ "{setup_flag}" = "1" ] && [ -f "$ROOT/.omnimea-setup.sh" ]; then
  (cd "$TARGET" && sh "$ROOT/.omnimea-setup.sh")
fi"#
        )
    } else {
        format!(
            r#"if [ "{setup_flag}" = "1" ] && [ -f "$TARGET/.omnimea-setup.sh" ]; then
  (cd "$TARGET" && sh "$TARGET/.omnimea-setup.sh")
fi"#
        )
    };

    let launch = if req.agent == AgentKind::Tmux {
        String::new()
    } else {
        // Keep interactive shell open if agent exits so user can inspect errors cleanly.
        format!(" {}", quote(&format!("export COLORTERM=truecolor; {agent_cmd}; exec ${{SHELL:-bash}}")))
    };

    let script = format!(
        r#"set -e
export PATH="$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.cargo/bin:/usr/local/bin:$PATH"
TARGET={qdir}
[ -d "$TARGET" ] || {{ echo "directory not found: $TARGET" >&2; exit 1; }}
{wt_block}
tmux has-session -t {qsess} 2>/dev/null && {{ echo "tmux session already exists" >&2; exit 1; }} || true
tmux new-session -d -s {qsess} -c "$TARGET"{launch}
tmux display-message -p -t {qsess} '#{{pane_id}}'"#
    );

    let mut out = Vec::new();
    let mut err = Vec::new();
    let status = session
        .exec(&sh(&script), |stderr, data| {
            if stderr {
                err.extend_from_slice(data);
            } else {
                out.extend_from_slice(data);
            }
        })
        .await?;
    if status != Some(0) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { "failed to spawn tmux session".into() } else { msg }));
    }

    let created_pane_id = String::from_utf8_lossy(&out).trim().to_string();
    if !req.initial_prompt.trim().is_empty() && !created_pane_id.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        let _ = tmux::send_to_pane(session, &created_pane_id, req.initial_prompt.trim(), true).await;
    }

    let panes = tmux::list_panes(session).await?;
    panes
        .into_iter()
        .find(|p| p.pane_id == created_pane_id || p.session_name == req.session_name.trim())
        .ok_or_else(|| Error::Config("session spawned but not found in tmux list".into()))
}

/// Fetch modified/untracked file summary and bounded unified `git diff` for inline review.
pub async fn diff_summary(session: &Session, dir: &str) -> Result<GitDiffResult, Error> {
    validate_dir(dir)?;
    let qdir = expand_tilde_shell(dir);
    let script = format!(
        r#"cd {qdir} 2>/dev/null || exit 0
ROOT=$(git rev-parse --show-toplevel 2>/dev/null || true)
[ -n "$ROOT" ] || exit 0
printf 'ROOT\t%s\n' "$ROOT"
BR=$(git symbolic-ref --short HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null || true)
printf 'BRANCH\t%s\n' "$BR"
printf -- '---OMNIMEA-%s---\n' STATUS
git status --porcelain=v1 -uall 2>/dev/null | head -n 120 || true
printf -- '---OMNIMEA-%s---\n' NUMSTAT
git diff HEAD --numstat 2>/dev/null || git diff --numstat 2>/dev/null || true
printf -- '---OMNIMEA-%s---\n' DIFF
(git diff HEAD --no-color -U3 2>/dev/null || git diff --no-color -U3 2>/dev/null || true) | head -c {limit}"#,
        limit = MAX_DIFF_BYTES + 1
    );

    let mut out = Vec::new();
    let _ = session
        .exec(&sh(&script), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    Ok(parse_diff_summary(&String::from_utf8_lossy(&out)))
}

pub fn parse_diff_summary(raw: &str) -> GitDiffResult {
    let mut res = GitDiffResult::default();
    let (head_part, rest1) = match raw.split_once("---OMNIMEA-STATUS---") {
        Some(p) => p,
        None => return res,
    };
    for line in head_part.lines() {
        if let Some(v) = line.strip_prefix("ROOT\t") {
            res.root = v.trim().to_string();
            res.is_repo = !res.root.is_empty();
        } else if let Some(v) = line.strip_prefix("BRANCH\t") {
            res.branch = v.trim().to_string();
        }
    }
    if !res.is_repo {
        return res;
    }

    let (status_part, rest2) = rest1.split_once("---OMNIMEA-NUMSTAT---").unwrap_or((rest1, ""));
    let (numstat_part, diff_part) = rest2.split_once("---OMNIMEA-DIFF---").unwrap_or((rest2, ""));

    let mut stats: std::collections::HashMap<String, (u32, u32, bool)> = std::collections::HashMap::new();
    for line in numstat_part.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() >= 3 {
            let path = cols[2].trim().to_string();
            if cols[0] == "-" || cols[1] == "-" {
                stats.insert(path, (0, 0, true));
            } else {
                let a = cols[0].parse().unwrap_or(0);
                let d = cols[1].parse().unwrap_or(0);
                stats.insert(path, (a, d, false));
            }
        }
    }

    for line in status_part.lines() {
        if line.len() < 4 {
            continue;
        }
        let code = line[..2].trim().to_string();
        let path = line[3..].trim().trim_matches('"').to_string();
        if path.is_empty() {
            continue;
        }
        let (additions, deletions, binary) = stats.get(&path).copied().unwrap_or((0, 0, false));
        res.files.push(DiffFile {
            path,
            status: if code.is_empty() { "M".to_string() } else { code },
            additions,
            deletions,
            binary,
        });
    }

    let trimmed_diff = diff_part.strip_prefix("\r\n").or_else(|| diff_part.strip_prefix('\n')).unwrap_or(diff_part);
    if trimmed_diff.len() > MAX_DIFF_BYTES {
        res.truncated = true;
        let mut end = MAX_DIFF_BYTES;
        while end > 0 && !trimmed_diff.is_char_boundary(end) {
            end -= 1;
        }
        res.diff = trimmed_diff[..end].to_string();
    } else {
        res.diff = trimmed_diff.to_string();
    }
    res
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GitCheckpoint {
    pub ref_name: String,
    pub label: String,
    pub created_at: u64,
    pub short_sha: String,
    pub branch: String,
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HandoffReq {
    pub dir: String,
    pub source_session: String,
    pub source_agent: AgentKind,
    pub target_agent: AgentKind,
    #[serde(default)]
    pub target_session: String,
    #[serde(default)]
    pub summary_markdown: String,
}

fn sanitize_ref_slug(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars().take(40) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            out.push(ch);
        } else if (ch.is_whitespace() || matches!(ch, '/' | '.' | ':')) && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() { "turn".to_string() } else { trimmed }
}

pub fn validate_checkpoint_ref(ref_name: &str) -> Result<(), Error> {
    let r = ref_name.trim();
    if !r.starts_with("refs/omnimea/checkpoints/")
        || r.len() > 220
        || r.contains("..")
        || r.contains("//")
        || !r.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
    {
        return Err(Error::Config(format!("invalid checkpoint ref: {ref_name}")));
    }
    Ok(())
}

/// Save a hidden per-turn Git snapshot under `refs/omnimea/checkpoints/<session>/<ts>_<slug>`.
/// Uses `git stash create` (never pollutes `git log`, `git branch`, or `git stash list`).
pub async fn create_checkpoint(
    session: &Session,
    dir: &str,
    session_name: &str,
    label: &str,
) -> Result<GitCheckpoint, Error> {
    validate_dir(dir)?;
    let qdir = expand_tilde_shell(dir);
    let sess_slug = sanitize_ref_slug(if session_name.trim().is_empty() { "default" } else { session_name });
    let lbl_slug = sanitize_ref_slug(label);
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let ref_name = format!("refs/omnimea/checkpoints/{sess_slug}/{ts}_{lbl_slug}");
    validate_checkpoint_ref(&ref_name)?;
    let qref = quote(&ref_name);
    let qprefix = quote(&format!("refs/omnimea/checkpoints/{sess_slug}/"));

    let script = format!(
        r#"set -e
cd {qdir}
ROOT=$(git rev-parse --show-toplevel 2>/dev/null || true)
[ -n "$ROOT" ] || {{ echo "not a git repository" >&2; exit 1; }}
cd "$ROOT"
BR=$(git symbolic-ref --short HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null || echo HEAD)
# Empty output with success: nothing to save (a clean tree). Any failure stops here: a restore
# must never go on believing an unsaved tree was clean.
SHA=$(git stash create "omnimea-checkpoint") || {{ echo "git stash create failed: the working tree was not saved" >&2; exit 1; }}
if [ -z "$SHA" ]; then
  SHA=$(git rev-parse HEAD)
  SUMMARY="clean tree"
else
  SUMMARY=$(git diff --shortstat HEAD 2>/dev/null | tr '\n' ' ' | sed 's/^ *//;s/ *$//')
  [ -n "$SUMMARY" ] || SUMMARY="working tree snapshot"
fi
git update-ref {qref} "$SHA"
SHORT=$(git rev-parse --short "$SHA")
# Keep only the 25 newest checkpoints for this session
git for-each-ref --sort=-committerdate --format='%(refname)' {qprefix} | tail -n +26 | while IFS= read -r old; do
  [ -n "$old" ] && git update-ref -d "$old" 2>/dev/null || true
done
printf '%s\t%s\t%s\n' "$SHORT" "$BR" "$SUMMARY""#
    );

    let mut out = Vec::new();
    let mut err = Vec::new();
    let status = session
        .exec(&sh(&script), |stderr, data| {
            if stderr {
                err.extend_from_slice(data);
            } else {
                out.extend_from_slice(data);
            }
        })
        .await?;
    if status != Some(0) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { "failed to create git checkpoint".into() } else { msg }));
    }
    let line = String::from_utf8_lossy(&out);
    let cols: Vec<&str> = line.trim().split('\t').collect();
    Ok(GitCheckpoint {
        ref_name,
        label: if label.trim().is_empty() { "Snapshot".into() } else { label.trim().chars().take(60).collect() },
        created_at: ts,
        short_sha: cols.first().copied().unwrap_or("").to_string(),
        branch: cols.get(1).copied().unwrap_or("HEAD").to_string(),
        summary: cols.get(2).copied().unwrap_or("").to_string(),
    })
}

/// List hidden Omnimea checkpoints in the git repository at `dir`.
pub async fn list_checkpoints(session: &Session, dir: &str, session_name: &str) -> Result<Vec<GitCheckpoint>, Error> {
    validate_dir(dir)?;
    let qdir = expand_tilde_shell(dir);
    let prefix = if session_name.trim().is_empty() {
        "refs/omnimea/checkpoints/".to_string()
    } else {
        format!("refs/omnimea/checkpoints/{}/", sanitize_ref_slug(session_name))
    };
    let qprefix = quote(&prefix);
    let script = format!(
        r#"cd {qdir} 2>/dev/null || exit 0
ROOT=$(git rev-parse --show-toplevel 2>/dev/null || true)
[ -n "$ROOT" ] || exit 0
cd "$ROOT"
BR=$(git symbolic-ref --short HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null || echo HEAD)
git for-each-ref --sort=-committerdate --format='%(refname)	%(objectname:short)	%(committerdate:unix)	%(subject)' {qprefix} 2>/dev/null | head -n 30 | while IFS= read -r row; do
  printf '%s\t%s\n' "$row" "$BR"
done"#
    );
    let mut out = Vec::new();
    let _ = session
        .exec(&sh(&script), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    Ok(parse_checkpoints(&String::from_utf8_lossy(&out)))
}

pub fn parse_checkpoints(raw: &str) -> Vec<GitCheckpoint> {
    let mut list = Vec::new();
    for line in raw.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 4 {
            continue;
        }
        let ref_name = cols[0].trim().to_string();
        if !ref_name.starts_with("refs/omnimea/checkpoints/") {
            continue;
        }
        let tail = ref_name.rsplit('/').next().unwrap_or("");
        let (ts_part, slug_part) = tail.split_once('_').unwrap_or(("0", tail));
        let created_at =
            ts_part.parse::<u64>().ok().filter(|&v| v > 0).or_else(|| cols[2].trim().parse::<u64>().ok()).unwrap_or(0);
        let label = slug_part.replace('-', " ");
        list.push(GitCheckpoint {
            ref_name,
            label: if label.is_empty() { "Snapshot".into() } else { label },
            created_at,
            short_sha: cols[1].trim().to_string(),
            branch: cols.get(4).map(|s| s.trim()).unwrap_or("HEAD").to_string(),
            summary: cols[3].trim().to_string(),
        });
    }
    list
}

/// Safely restore tracked files to a hidden Omnimea checkpoint commit.
/// ALWAYS creates a `backup-before-restore` checkpoint first so no uncommitted work can ever be lost.
pub async fn restore_checkpoint(
    session: &Session,
    dir: &str,
    session_name: &str,
    ref_name: &str,
) -> Result<GitCheckpoint, Error> {
    validate_dir(dir)?;
    validate_checkpoint_ref(ref_name)?;
    // 1. Safety backup BEFORE mutating the working tree (zero data loss guarantee!)
    let backup = create_checkpoint(session, dir, session_name, "backup-before-restore").await?;
    let qdir = expand_tilde_shell(dir);
    let qref = quote(ref_name.trim());
    let script = format!(
        r#"set -e
cd {qdir}
ROOT=$(git rev-parse --show-toplevel)
cd "$ROOT"
SHA=$(git rev-parse --verify {qref})
# The backup holds tracked files only: an untracked file the checkpoint would overwrite stops it.
CLASH=$(git -c core.quotePath=false ls-files --others --exclude-standard | while IFS= read -r f; do
  git cat-file -e "$SHA:$f" 2>/dev/null && printf '%s\n' "$f"
done | head -n 5)
if [ -n "$CLASH" ]; then
  echo "untracked files would be overwritten (they are not in the backup): $CLASH" >&2
  exit 3
fi
git checkout "$SHA" -- ."#
    );
    let mut err = Vec::new();
    let status = session
        .exec(&sh(&script), |stderr, data| {
            if stderr {
                err.extend_from_slice(data);
            }
        })
        .await?;
    if status != Some(0) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { "failed to restore checkpoint".into() } else { msg }));
    }
    Ok(backup)
}

/// Mid-thread Handoff: write git context + recent conversation summary to `.omnimea-uploads/handoff-<ts>.md`
/// and spawn the target agent in the exact same directory/branch with an automatic handoff prompt.
pub async fn handoff_session(session: &Session, req: &HandoffReq) -> Result<TmuxPane, Error> {
    validate_dir(&req.dir)?;
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let target_name = if req.target_session.trim().is_empty() {
        format!(
            "{}-{}",
            req.target_agent.default_label().to_ascii_lowercase().split_whitespace().next().unwrap_or("agent"),
            ts % 10000
        )
    } else {
        req.target_session.trim().to_string()
    };
    validate_session_name(&target_name)?;

    let qdir = expand_tilde_shell(&req.dir);
    let filename = format!("handoff-{ts}.md");
    let qfile = quote(&filename);
    let qsrc = quote(&req.source_session);
    let qsrc_agent = quote(req.source_agent.default_label());
    let qtgt_agent = quote(req.target_agent.default_label());

    let write_script = format!(
        r#"set -e
TARGET={qdir}
[ -d "$TARGET" ] || {{ echo "directory not found: $TARGET" >&2; exit 1; }}
mkdir -p "$TARGET/.omnimea-uploads"
OUT="$TARGET/.omnimea-uploads/"{qfile}
BR=$(git -C "$TARGET" symbolic-ref --short HEAD 2>/dev/null || echo "n/a")
ST=$(git -C "$TARGET" status --short 2>/dev/null | head -n 40 || true)
STAT=$(git -C "$TARGET" diff --stat 2>/dev/null | head -n 40 || true)
{{
  printf '# Omnimea Agent Handoff\n\n'
  printf -- '- From: %s (%s)\n' {qsrc_agent} {qsrc}
  printf -- '- To: %s\n' {qtgt_agent}
  printf -- '- Directory: %s\n' "$TARGET"
  printf -- '- Git branch: %s\n\n' "$BR"
  if [ -n "$ST" ]; then
    printf '## Git Status\n```\n%s\n```\n\n' "$ST"
  fi
  if [ -n "$STAT" ]; then
    printf '## Git Diff Stat\n```\n%s\n```\n\n' "$STAT"
  fi
  printf '## Recent Conversation Context\n\n'
  cat
}} > "$OUT"
printf '%s\n' "$OUT""#
    );

    let mut out = Vec::new();
    let mut err = Vec::new();
    let body = if req.summary_markdown.trim().is_empty() {
        "(No recent messages captured — inspect git status and workspace files.)\n".as_bytes()
    } else {
        req.summary_markdown.as_bytes()
    };
    let status = session
        .exec_input(&sh(&write_script), Some(body), |stderr, data| {
            if stderr {
                err.extend_from_slice(data);
            } else {
                out.extend_from_slice(data);
            }
        })
        .await?;
    if status != Some(0) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { "failed to write handoff context".into() } else { msg }));
    }
    let handoff_path = String::from_utf8_lossy(&out).trim().to_string();
    let initial_prompt = format!(
        "Continue this task handed off from {} ({}). Read the full context & git summary first: {}",
        req.source_agent.default_label(),
        req.source_session,
        handoff_path
    );

    spawn_session(
        session,
        &SpawnSessionReq {
            session_name: target_name,
            dir: req.dir.clone(),
            agent: req.target_agent,
            create_worktree: false,
            branch_name: String::new(),
            base_branch: String::new(),
            run_setup_script: false,
            initial_prompt,
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_session_and_branch_names_strictly() {
        assert!(validate_session_name("feat-auth_1.0").is_ok());
        assert!(validate_session_name("-bad").is_err());
        assert!(validate_session_name("a;rm -rf /").is_err());
        assert!(validate_branch_name("feat/agent-inbox").is_ok());
        assert!(validate_branch_name("feat/../escape").is_err());
        assert!(validate_branch_name("-flag").is_err());
        assert!(validate_dir("/home/alice/app").is_ok());
        assert!(validate_dir("/bad\npath").is_err());
    }

    #[test]
    fn parses_repo_info_and_diff_summary() {
        let raw_repo = "ROOT\t/home/alice/app\nBRANCH\tmain\n---OMNIMEA-BRANCHES---\nmain\nfeat/ui\n---OMNIMEA-WORKTREES---\nworktree /home/alice/app\nHEAD 1234567890abcdef\nbranch refs/heads/main\n\n---OMNIMEA-SETUP---\nPATH\t/home/alice/app/.omnimea-setup.sh\n#!/bin/sh\ncp ../.env .env\n";
        let info = parse_repo_info(raw_repo);
        assert!(info.is_repo);
        assert_eq!(info.root, "/home/alice/app");
        assert_eq!(info.branches, vec!["main", "feat/ui"]);
        assert_eq!(info.worktrees.len(), 1);
        assert_eq!(info.setup_script_path.as_deref(), Some("/home/alice/app/.omnimea-setup.sh"));
        assert!(info.setup_script_preview.as_deref().unwrap().contains("cp ../.env"));

        let raw_diff = "ROOT\t/home/alice/app\nBRANCH\tmain\n---OMNIMEA-STATUS---\n M src/main.rs\n?? notes.md\n---OMNIMEA-NUMSTAT---\n12\t3\tsrc/main.rs\n---OMNIMEA-DIFF---\ndiff --git a/src/main.rs b/src/main.rs\n@@ -1,2 +1,3 @@\n+println!(\"hi\");\n";
        let diff = parse_diff_summary(raw_diff);
        assert!(diff.is_repo);
        assert_eq!(diff.files.len(), 2);
        assert_eq!(diff.files[0].additions, 12);
        assert_eq!(diff.files[0].deletions, 3);
        assert!(!diff.truncated);
        assert!(diff.diff.contains("+println!"));
    }

    #[test]
    fn validates_and_parses_git_checkpoints() {
        assert!(validate_checkpoint_ref("refs/omnimea/checkpoints/claude-dev/1796830000_before-refactor").is_ok());
        assert!(validate_checkpoint_ref("refs/heads/main").is_err());
        assert!(validate_checkpoint_ref("refs/omnimea/checkpoints/../../HEAD").is_err());

        let raw = "refs/omnimea/checkpoints/claude-dev/1796830000_fix-auth\tabc1234\t1796830000\tWIP on main\tmain\n";
        let cps = parse_checkpoints(raw);
        assert_eq!(cps.len(), 1);
        assert_eq!(cps[0].short_sha, "abc1234");
        assert_eq!(cps[0].label, "fix auth");
        assert_eq!(cps[0].branch, "main");
    }
}
