//! Tmux AI-agent session discovery, capture and safe multi-line control over an existing SSH session.

use crate::detect::{self, AgentState, StateSource};
use crate::ssh::{Error, Session, quote, sh};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

static BUF_SEQ: AtomicU64 = AtomicU64::new(1);

/// Recognized AI coding agents running inside tmux panes, plus generic tmux fallback.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Claude,
    Codex,
    Antigravity,
    Opencode,
    Aider,
    Gemini,
    Goose,
    // Agents reached over ACP (2026-12-12); their TUIs in tmux show as plain tmux sessions.
    Copilot,
    Qwen,
    Kimi,
    Cline,
    Auggie,
    Grok,
    Kilo,
    Vibe,
    Tmux,
}

impl AgentKind {
    pub fn is_agent(self) -> bool {
        self != AgentKind::Tmux
    }

    pub fn default_label(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude Code",
            AgentKind::Codex => "Codex CLI",
            AgentKind::Antigravity => "Antigravity CLI",
            AgentKind::Opencode => "OpenCode",
            AgentKind::Aider => "Aider",
            AgentKind::Gemini => "Gemini CLI",
            AgentKind::Goose => "Goose / Cline",
            AgentKind::Copilot => "GitHub Copilot CLI",
            AgentKind::Qwen => "Qwen Code",
            AgentKind::Kimi => "Kimi Code",
            AgentKind::Cline => "Cline",
            AgentKind::Auggie => "Auggie",
            AgentKind::Grok => "Grok Build",
            AgentKind::Kilo => "Kilo Code",
            AgentKind::Vibe => "Mistral Vibe",
            AgentKind::Tmux => "tmux",
        }
    }
}

/// One discovered tmux pane on the remote host.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TmuxPane {
    pub session_id: String,
    pub session_name: String,
    pub window_index: u32,
    pub window_name: String,
    pub pane_id: String,
    pub pane_index: u32,
    pub pane_pid: u32,
    pub pane_title: String,
    pub current_command: String,
    pub cwd: String,
    pub width: u32,
    pub height: u32,
    pub active: bool,
    pub attached: bool,
    pub agent: AgentKind,
    pub agent_label: String,
    pub agent_command: String,
    #[serde(default)]
    pub state: AgentState,
    #[serde(default)]
    pub state_source: StateSource,
    #[serde(default)]
    pub state_reason: Option<String>,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub interactive_tui: Option<String>,
}

/// Parsed model context and rate-limit usage extracted from the agent's status bar (when exposed).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UsageMetrics {
    pub model: Option<String>,
    pub context_pct: Option<u8>,
    pub context_detail: Option<String>,
    pub limit_5h_pct: Option<u8>,
    pub limit_5h_detail: Option<String>,
    pub limit_weekly_pct: Option<u8>,
    pub limit_weekly_detail: Option<String>,
    /// When the windows start over (Unix seconds), where known: a kept value stays right by it.
    #[serde(default)]
    pub limit_5h_resets_at: Option<i64>,
    #[serde(default)]
    pub limit_weekly_resets_at: Option<i64>,
    /// How old the limits are (seconds) when they are not of this moment.
    #[serde(default)]
    pub limits_age: Option<i64>,
}

impl UsageMetrics {
    /// One limit from its used share: past its reset time the window has started over, and the
    /// whole of it is available again.
    fn set_limit(&mut self, weekly: bool, used_pct: f64, resets_at: Option<i64>, now: i64) {
        let left = (100.0 - used_pct).round().clamp(0.0, 100.0) as u8;
        let (remaining, reset) = match resets_at {
            Some(at) if at <= now => (100, None),
            at => (left, at),
        };
        let detail = match reset {
            Some(at) => format!("{remaining}% · ↻ {}", format_duration(at - now)),
            None => format!("{remaining}%"),
        };
        if weekly {
            self.limit_weekly_pct = Some(remaining);
            self.limit_weekly_detail = Some(detail);
            self.limit_weekly_resets_at = reset;
        } else {
            self.limit_5h_pct = Some(remaining);
            self.limit_5h_detail = Some(detail);
            self.limit_5h_resets_at = reset;
        }
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// ACP's quota (`quota/status`, `quota/status_update`): the 5-hour and the weekly window of the
/// plan. The first of each length: a model's own weekly window comes after the plan's.
pub fn parse_acp_quota(v: &serde_json::Value) -> Option<UsageMetrics> {
    parse_acp_quota_at(v, unix_now())
}

fn parse_acp_quota_at(v: &serde_json::Value, now: i64) -> Option<UsageMetrics> {
    let mut usage = UsageMetrics::default();
    let pools = v.get("pools").and_then(|p| p.as_array()).into_iter().flatten();
    for m in pools.filter_map(|p| p.get("meters").and_then(|m| m.as_array())).flatten() {
        let weekly = match m.get("window").and_then(|w| w.as_str()) {
            Some("PT5H") => false,
            Some("P7D" | "P1W") => true,
            _ => continue,
        };
        let Some(used) = m.get("usedPercent").and_then(|n| n.as_f64()) else { continue };
        if (if weekly { usage.limit_weekly_pct } else { usage.limit_5h_pct }).is_none() {
            usage.set_limit(weekly, used, m.get("resetsAt").and_then(|r| r.as_str()).and_then(rfc3339_epoch), now);
        }
    }
    (usage.limit_5h_pct.is_some() || usage.limit_weekly_pct.is_some()).then_some(usage)
}

/// One selectable model returned by a silent background CLI probe (e.g. `agy models`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
}

/// Result of a silent background agent telemetry probe (context tokens, 5h/weekly quota, live models).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentProbe {
    pub usage: UsageMetrics,
    pub models: Vec<ModelOption>,
}

/// Snapshot of a tmux pane captured for live chat streaming.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PaneCapture {
    pub pane_id: String,
    pub cwd: String,
    pub home: String,
    pub current_command: String,
    pub pane_title: String,
    pub content: String,
    pub hash: String,
    pub agent: AgentKind,
    pub agent_label: String,
    pub busy: bool,
    pub usage: Option<UsageMetrics>,
    #[serde(default)]
    pub state: AgentState,
    #[serde(default)]
    pub state_source: StateSource,
    #[serde(default)]
    pub state_reason: Option<String>,
    #[serde(default)]
    pub interactive_tui: Option<String>,
}

#[derive(Clone, Debug)]
struct ProcInfo {
    pid: u32,
    ppid: u32,
    comm: String,
    args: String,
}

const DISCOVERY_SCRIPT: &str = r#"command -v tmux >/dev/null 2>&1 || exit 0
PANES=$(tmux list-panes -a -F '#{session_id}	#{session_name}	#{window_index}	#{window_name}	#{pane_id}	#{pane_index}	#{pane_pid}	#{pane_title}	#{pane_current_command}	#{pane_current_path}	#{pane_width}	#{pane_height}	#{pane_active}	#{session_attached}	#{@omnimea_state}' 2>/dev/null) || exit 0
printf '%s\n' "$PANES"
printf '\n---OMNIMEA-%s---\n' PS
ps -eo pid=,ppid=,comm=,args= 2>/dev/null || ps -o pid=,ppid=,comm=,args= 2>/dev/null || true
printf '\n---OMNIMEA-%s---\n' TAILS
printf '%s\n' "$PANES" | awk -F '\t' '{print $5}' | head -n 20 | while IFS= read -r pid; do
  [ -n "$pid" ] || continue
  printf -- '---OMNIMEA-TAIL:%s---\n' "$pid"
  tmux capture-pane -p -t "$pid" -S -18 2>/dev/null || true
done"#;

/// Discover all tmux panes on the remote host and classify AI-agent processes in their process trees.
/// Returns an empty list if tmux is not installed or no tmux server is running.
pub async fn list_panes(session: &Session) -> Result<Vec<TmuxPane>, Error> {
    let mut out = Vec::new();
    session
        .exec(&sh(DISCOVERY_SCRIPT), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    let text = String::from_utf8_lossy(&out);
    Ok(parse_discovery(&text))
}

fn build_capture_script(quoted_target: &str, lines: u32) -> String {
    let tab = '\t';
    let fmt = format!(
        "#{{pane_id}}{tab}#{{pane_current_path}}{tab}#{{pane_current_command}}{tab}#{{pane_title}}{tab}#{{pane_pid}}{tab}#{{@omnimea_state}}"
    );
    format!(
        r#"printf '%s\t%s\n' "$(tmux display-message -p -t {quoted_target} '{fmt}')" "$HOME" && printf '\n---OMNIMEA-%s---\n' PS && (ps -eo pid=,ppid=,comm=,args= 2>/dev/null || ps -o pid=,ppid=,comm=,args= 2>/dev/null || true) && printf '\n---OMNIMEA-%s---\n' CAPTURE && tmux capture-pane -p -J -S -{lines} -t {quoted_target}"#
    )
}

/// Capture recent scrollback of a tmux pane (wrapped lines joined, ANSI stripped).
pub async fn capture_pane(session: &Session, pane_id: &str, lines: u32) -> Result<PaneCapture, Error> {
    validate_target(pane_id)?;
    let lines = lines.clamp(50, 2000);
    let target = quote(pane_id);
    let script = build_capture_script(&target, lines);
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
        return Err(Error::Config(if msg.is_empty() { format!("tmux capture failed for {pane_id}") } else { msg }));
    }
    let text = String::from_utf8_lossy(&out);
    parse_capture(pane_id, &text)
}

/// Send a (possibly multi-line) prompt to a tmux pane safely using `tmux load-buffer` + bracketed
/// `paste-buffer -p`, then optionally press `Enter` after a brief settle pause so TUI agents do not
/// submit the first line prematurely.
/// Normalize user text before pasting into a tmux pane (preserve LF, strip NUL / Unicode line breaks).
pub fn normalize_pane_input(text: &str, submit: bool) -> String {
    let mut normalized = text.replace("\r\n", "\n").replace(['\r', '\u{2028}', '\u{2029}'], "\n").replace('\0', "");
    if submit {
        while normalized.ends_with('\n') {
            normalized.pop();
        }
    }
    normalized
}

pub async fn send_to_pane(session: &Session, pane_id: &str, text: &str, submit: bool) -> Result<(), Error> {
    validate_target(pane_id)?;
    let target = quote(pane_id);
    let seq = BUF_SEQ.fetch_add(1, Relaxed);
    let buf = format!("omnimea_{seq}");
    let normalized = normalize_pane_input(text, submit);

    let mut script = String::new();
    if !normalized.is_empty() {
        // `-r` keeps LF as LF inside bracketed paste (`-p`) so tmux does not turn newlines into
        // premature CR submits inside TUI agents (Claude Code, Antigravity CLI, Codex, etc.).
        script.push_str(&format!(
            "tmux load-buffer -b {buf} - && (tmux paste-buffer -d -p -r -b {buf} -t {target} 2>/dev/null || tmux paste-buffer -d -r -b {buf} -t {target})"
        ));
    }
    if submit {
        let is_long = normalized.contains('\n') || normalized.len() > 200;
        if !script.is_empty() {
            // Longer settle pause for multi-line / long pastes lets TUI agents ingest bracketed
            // paste completely before receiving Enter.
            let pause = if is_long { "0.35" } else { "0.08" };
            script.push_str(&format!(" && sleep {pause} && "));
        }
        script.push_str(&format!("tmux send-keys -t {target} Enter"));
        if is_long {
            // If a heavy multi-line bracketed paste was still debouncing when the first Enter
            // arrived, the TUI composer box (between the last two horizontal rules) still holds
            // unsent text. Check safely and retry Enter once if needed.
            let awk = r#"awk '/^[[:space:]]*[─━═-]{10,}[[:space:]]*$/ { r[++n]=NR; next } { lines[NR]=$0 } END { if (n>=2) { s=""; for (i=r[n-1]+1; i<r[n]; i++) s=s lines[i]; gsub(/[[:space:]>❯›│]/, "", s); if (length(s)>=2) exit 0 } exit 1 }'"#;
            script.push_str(&format!(
                " && sleep 0.35 && if tmux capture-pane -p -t {target} -S -30 2>/dev/null | {awk}; then tmux send-keys -t {target} Enter; fi"
            ));
        }
    }
    if script.is_empty() {
        return Ok(());
    }

    let input = if normalized.is_empty() { None } else { Some(normalized.as_bytes()) };
    let mut err = Vec::new();
    let status = session
        .exec_input(&sh(&script), input, |stderr, data| {
            if stderr {
                err.extend_from_slice(data);
            }
        })
        .await?;
    if status != Some(0) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { format!("tmux send failed for {pane_id}") } else { msg }));
    }
    Ok(())
}

/// Switch any currently attached tmux client on this host to the requested session/window/pane
/// out-of-band over SSH `exec` (never writes into PTY stdin or an active TUI agent).
/// Returns `true` if an attached tmux client was switched, or `false` if no tmux client is attached.
pub async fn focus_client(
    session: &Session,
    session_name: &str,
    window_index: u32,
    pane_id: &str,
    cols: u16,
    rows: u16,
) -> Result<bool, Error> {
    validate_target(session_name)?;
    validate_target(pane_id)?;
    let qsess = quote(session_name);
    let qpane = quote(pane_id);
    let target_win = quote(&format!("{session_name}:{window_index}"));
    let script = format!(
        r#"command -v tmux >/dev/null 2>&1 || exit 0
CLIENTS=$(tmux list-clients -F '#{{client_tty}} #{{client_width}} #{{client_height}}' 2>/dev/null || true)
[ -n "$CLIENTS" ] || exit 0
MATCHED=$(printf '%s\n' "$CLIENTS" | awk -v w="{cols}" -v h="{rows}" '$2 == w && $3 == h {{ print $1 }}')
if [ -z "$MATCHED" ]; then
  CNT=$(printf '%s\n' "$CLIENTS" | awk 'NF {{ n++ }} END {{ print n+0 }}')
  if [ "$CNT" -eq 1 ]; then
    MATCHED=$(printf '%s\n' "$CLIENTS" | awk 'NF {{ print $1; exit }}')
  fi
fi
[ -n "$MATCHED" ] || exit 0
printf '%s\n' "$MATCHED" | while IFS= read -r tty; do
  [ -n "$tty" ] || continue
  tmux switch-client -c "$tty" -t {qsess} 2>/dev/null || true
done
tmux select-window -t {target_win} 2>/dev/null || true
tmux select-pane -t {qpane} 2>/dev/null || true
printf 'SWITCHED\n'"#
    );
    let mut out = Vec::new();
    let _ = session
        .exec(&sh(&script), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    Ok(String::from_utf8_lossy(&out).lines().any(|l| l.trim() == "SWITCHED"))
}

/// The script that scrolls a pane's history out-of-band, as a mouse wheel in tmux would, without
/// tmux's `mouse` option and without writing into the pane: `lines > 0` goes back (into copy mode,
/// which `-e` leaves again at the bottom), `lines < 0` forward (only while in copy mode), `0` leaves
/// copy mode. At most 200 lines a call. Old tmux without `send-keys -N` repeats the command.
pub fn scroll_script(pane_id: &str, lines: i32) -> Result<String, Error> {
    validate_target(pane_id)?;
    let target = quote(pane_id);
    let n = lines.unsigned_abs().min(200);
    let in_mode = format!("[ \"$(tmux display-message -p -t {target} '#{{pane_in_mode}}' 2>/dev/null)\" = 1 ]");
    let repeat = |cmd: &str| {
        format!(
            "{{ tmux send-keys -t {target} -X -N {n} {cmd} 2>/dev/null || {{ i=0; while [ $i -lt {n} ]; do tmux send-keys -t {target} -X {cmd}; i=$((i+1)); done; }}; }}"
        )
    };
    // When the size changes tmux keeps the line the copy cursor is on, not the one at the top: a
    // turn of the screen lost the place. So the cursor waits at the top, unless
    // text is being selected with it.
    let top = format!(
        "{{ case \"$(tmux display-message -p -t {target} '#{{pane_in_mode}}#{{selection_present}}' 2>/dev/null)\" in 1|10) tmux send-keys -t {target} -X top-line;; esac; true; }}"
    );
    Ok(match lines {
        0 => format!("{in_mode} && tmux send-keys -t {target} -X cancel; true"),
        l if l > 0 => format!("tmux copy-mode -e -t {target} && {} && {top}", repeat("scroll-up")),
        _ => format!("{in_mode} && {} && {top}; true", repeat("scroll-down")),
    })
}

/// Scroll a pane's history (see `scroll_script`).
pub async fn scroll_pane(session: &Session, pane_id: &str, lines: i32) -> Result<(), Error> {
    let script = scroll_script(pane_id, lines)?;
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
        return Err(Error::Config(if msg.is_empty() { format!("tmux scroll failed for {pane_id}") } else { msg }));
    }
    Ok(())
}

/// The whole tmux session that holds `pane_id` ends (its agent stops with it).
pub fn kill_session_script(pane_id: &str) -> Result<String, Error> {
    validate_target(pane_id)?;
    let target = quote(pane_id);
    Ok(format!(
        "S=$(tmux display-message -p -t {target} '#{{session_id}}') && [ -n \"$S\" ] && tmux kill-session -t \"$S\""
    ))
}

/// A session name tmux takes as it is: no `:` or `.` (target syntax), no control characters.
pub fn validate_session_name(name: &str) -> Result<&str, Error> {
    let name = name.trim();
    if name.is_empty()
        || name.chars().count() > 64
        || name.starts_with('-')
        || name.chars().any(|c| c.is_control() || c == ':' || c == '.')
    {
        return Err(Error::Config(format!("invalid tmux session name: {name}")));
    }
    Ok(name)
}

/// Rename the tmux session that holds `pane_id`.
pub fn rename_session_script(pane_id: &str, name: &str) -> Result<String, Error> {
    validate_target(pane_id)?;
    let target = quote(pane_id);
    let name = quote(validate_session_name(name)?);
    Ok(format!(
        "S=$(tmux display-message -p -t {target} '#{{session_id}}') && [ -n \"$S\" ] && tmux rename-session -t \"$S\" -- {name}"
    ))
}

/// Run a short tmux script; a failure carries tmux's own message.
pub async fn run_tmux(session: &Session, script: &str, what: &str) -> Result<(), Error> {
    let mut err = Vec::new();
    let status = session
        .exec(&sh(script), |stderr, data| {
            if stderr {
                err.extend_from_slice(data);
            }
        })
        .await?;
    if status != Some(0) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { format!("{what} failed") } else { msg }));
    }
    Ok(())
}

/// Send one whitelisted control key (`C-c`, `Escape`, `Enter`, arrows, etc.) to a tmux pane.
pub async fn send_key(session: &Session, pane_id: &str, key: &str) -> Result<(), Error> {
    validate_target(pane_id)?;
    let safe_key = validate_key(key)?;
    let target = quote(pane_id);
    let script = format!("tmux send-keys -t {target} {safe_key}");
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
        return Err(Error::Config(if msg.is_empty() { format!("tmux send-keys failed for {pane_id}") } else { msg }));
    }
    Ok(())
}

/// Send a short sequence of whitelisted keys (e.g. `["Down", "Down", "Enter"]`) atomically with a 50ms gap.
pub async fn send_keys_seq(session: &Session, pane_id: &str, keys: &[String]) -> Result<(), Error> {
    validate_target(pane_id)?;
    if keys.is_empty() {
        return Ok(());
    }
    if keys.len() > 24 {
        return Err(Error::Config("too many keys in sequence".into()));
    }
    let target = quote(pane_id);
    let mut parts = Vec::with_capacity(keys.len());
    for k in keys {
        let safe = validate_key(k)?;
        parts.push(format!("tmux send-keys -t {target} {safe}"));
    }
    let script = parts.join(" && sleep 0.05 && ");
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
        return Err(Error::Config(if msg.is_empty() { format!("tmux send-keys failed for {pane_id}") } else { msg }));
    }
    Ok(())
}

/// An answer about limits kept on the host for every device and chat there: `quota NAME SECONDS WORD`
/// runs `ask` when it was last run SECONDS ago or more, keeps what it says when WORD is in it, and
/// prints the kept answer after its age: each chat and device would ask anew otherwise.
const QUOTA_FN: &str = r#"quota() {
  U="$HOME/.cache/omnimea/usage"; f="$U/$1"; n=$(date +%s)
  (umask 077; mkdir -p "$U") 2>/dev/null
  [ -w "$U" ] || { ask; return; }
  l=$(cat "$f.try" 2>/dev/null); case "$l" in ''|*[!0-9]*) l=0 ;; esac
  if [ $((n - l)) -ge "$2" ] || [ "$l" -gt "$n" ]; then
    echo "$n" > "$f.try"
    (umask 077; ask > "$f.$$")
    if grep -q "$3" "$f.$$"; then mv -f "$f.$$" "$f"; else rm -f "$f.$$"; fi
  fi
  if [ -s "$f" ]; then
    m=$(stat -c %Y "$f" 2>/dev/null || stat -f %m "$f" 2>/dev/null || echo "$n")
    printf 'OMNIMEA-AGE %s\n' "$(( $(date +%s) - m ))"; cat "$f"; echo
  fi
}"#;

/// The limits Claude Code itself last read, which it keeps in `~/.claude.json`: only those two
/// windows and their time leave the host, nothing else of that file. Omnimea sends no request of
/// its own to Anthropic and does not read Claude Code's sign-in, so these may be a while old.
const CLAUDE_KEPT_CMD: &str = r#"J=$(tr -d '\n ' < "$HOME/.claude.json" 2>/dev/null | grep -o '"cachedUsageUtilization":.*')
if [ -n "$J" ]; then
  one() { printf '%s' "$J" | grep -oE "$1" | head -n 1; }
  a=$(one '"fetchedAtMs":[0-9]+'); h=$(one '"five_hour":[{][^{}]*[}]'); w=$(one '"seven_day":[{][^{}]*[}]')
  a=${a##*:}
  if [ -n "$a" ] && [ -n "$h" ]; then
    printf 'OMNIMEA-AGE %s\n{%s%s}\n' "$(( $(date +%s) - a / 1000 ))" "$h" "${w:+,$w}"
  fi
fi"#;

/// Silently probe agent context tokens, 5h/weekly quota limits, and live available models via SSH exec
/// without ever writing anything into the user's tmux pane. With no pane (an ACP session, which
/// tells its context and its models itself) only the limits are asked for.
pub async fn probe_agent(
    session: &Session,
    pane_id: &str,
    agent: AgentKind,
    _cwd: &str,
    model_hint: &str,
) -> Result<AgentProbe, Error> {
    let acp = pane_id.is_empty();
    if !acp {
        validate_target(pane_id)?;
    }
    let target = quote(pane_id);
    let ctx_cmd = match agent {
        // Codex's limits are in that section too.
        AgentKind::Antigravity | AgentKind::Claude if acp => String::new(),
        AgentKind::Antigravity => format!(
            r#"P=$(tmux display-message -p -t {target} '#{{pane_pid}}' 2>/dev/null || true)
CID=$(ps -eo pid=,ppid=,args= 2>/dev/null | awk -v root="$P" '
  {{ ppid[$1]=$2; args[$1]=$0 }}
  END {{
    for (p in args) {{
      cur = p; ok = 0
      for (d = 0; d < 8 && cur != "" && cur != "0"; d++) {{
        if (cur == root) {{ ok = 1; break }}
        cur = ppid[cur]
      }}
      if (ok && match(args[p], /(--resume|--conversation|-r)[[:space:]]+[0-9a-f-]{{16,}}/)) {{
        s = substr(args[p], RSTART, RLENGTH)
        sub(/^[^[:space:]]+[[:space:]]+/, "", s)
        print s; exit
      }}
    }}
  }}')
TF=""
if [ -n "$CID" ] && [ -f "$HOME/.gemini/antigravity-cli/brain/$CID/.system_generated/logs/transcript.jsonl" ]; then
  TF="$HOME/.gemini/antigravity-cli/brain/$CID/.system_generated/logs/transcript.jsonl"
else
  TF=$(ls -1t "$HOME"/.gemini/antigravity-cli/brain/*/.system_generated/logs/transcript.jsonl 2>/dev/null | head -n 1 || true)
fi
if [ -n "$TF" ] && [ -f "$TF" ]; then
  grep '"input_tokens"' "$TF" 2>/dev/null | tail -n 1 || true
fi"#
        ),
        AgentKind::Claude => r#"TF=$(ls -1t "$HOME"/.claude/projects/*/*.jsonl 2>/dev/null | head -n 1 || true)
if [ -n "$TF" ] && [ -f "$TF" ]; then
  grep '"input_tokens"' "$TF" 2>/dev/null | tail -n 1 || true
fi"#
        .to_string(),
        // The newest session may have said nothing yet: the one before it knows the limits.
        AgentKind::Codex => {
            r#"ls -1t "$HOME"/.codex/sessions/*/*/*/*.jsonl 2>/dev/null | head -n 8 | while IFS= read -r TF; do
  L=$(grep -E '"(token_count|total_token_usage|input_tokens)"' "$TF" 2>/dev/null | tail -n 1)
  if [ -n "$L" ]; then printf '%s\n' "$L"; break; fi
done"#
                .to_string()
        }
        _ => String::new(),
    };

    let (quota_cmd, models_cmd) = match agent {
        AgentKind::Antigravity => (
            format!(
                "{QUOTA_FN}\nask() {{ timeout 8 agy usage 2>&1; }}\nif command -v agy >/dev/null 2>&1; then quota antigravity 60 '[Ll]imit.*[0-9]'; fi"
            ),
            "if command -v agy >/dev/null 2>&1; then timeout 8 agy models 2>&1 || true; fi",
        ),
        AgentKind::Claude => (CLAUDE_KEPT_CMD.to_string(), ""),
        AgentKind::Opencode => (
            String::new(),
            r#"if command -v opencode >/dev/null 2>&1; then timeout 8 opencode models 2>&1 | awk '/\// { print $1 "  " $1 }' | head -n 40 || true; fi"#,
        ),
        _ => (String::new(), ""),
    };
    let models_cmd = if acp { "" } else { models_cmd };

    let script = format!(
        r#"export PATH="$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.cargo/bin:/usr/local/bin:$PATH"
printf -- '---OMNIMEA-%s---\n' CTX
{ctx_cmd}
printf -- '\n---OMNIMEA-%s---\n' QUOTA
{quota_cmd}
printf -- '\n---OMNIMEA-%s---\n' MODELS
{models_cmd}
"#,
    );
    let mut out = Vec::new();
    let _ = session
        .exec(&sh(&script), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    let text = String::from_utf8_lossy(&out);
    // Never inject `/usage` or `Escape` keystrokes into live tmux panes during background probes:
    // racing probes can corrupt the input box or cancel an active agent turn.
    Ok(parse_probe_output(&text, model_hint))
}

/// Validate a tmux target (`%0`, `$1`, `session:0.1`) against command injection.
pub fn validate_target(target: &str) -> Result<(), Error> {
    if target.is_empty()
        || target.len() > 128
        || target.starts_with('-')
        || !target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'%' | b'$' | b'@' | b':' | b'.' | b'-' | b'_'))
    {
        return Err(Error::Config(format!("invalid tmux target: {target}")));
    }
    Ok(())
}

/// Validate a key name sent to `tmux send-keys`.
pub fn validate_key(key: &str) -> Result<&'static str, Error> {
    match key {
        "C-c" => Ok("C-c"),
        "C-d" => Ok("C-d"),
        "C-l" => Ok("C-l"),
        "Escape" => Ok("Escape"),
        "Enter" => Ok("Enter"),
        "Tab" => Ok("Tab"),
        "BTab" => Ok("BTab"),
        "Up" => Ok("Up"),
        "Down" => Ok("Down"),
        "Left" => Ok("Left"),
        "Right" => Ok("Right"),
        "Space" => Ok("Space"),
        "BSpace" => Ok("BSpace"),
        "y" => Ok("y"),
        "n" => Ok("n"),
        "1" => Ok("1"),
        "2" => Ok("2"),
        "3" => Ok("3"),
        "4" => Ok("4"),
        "5" => Ok("5"),
        "6" => Ok("6"),
        "7" => Ok("7"),
        "8" => Ok("8"),
        "9" => Ok("9"),
        _ => Err(Error::Config(format!("unsupported tmux key: {key}"))),
    }
}

/// Candidate remote directories for uploaded chat attachments (pane cwd first, `/tmp` fallback).
pub fn upload_dirs(cwd: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    let trimmed = cwd.trim().trim_end_matches('/');
    if trimmed.starts_with('/') && !trimmed.is_empty() {
        dirs.push(format!("{trimmed}/.omnimea-uploads"));
    }
    dirs.push("/tmp/omnimea-uploads".to_string());
    dirs
}

/// Sanitize a file name for remote upload (no path traversal or shell-hostile characters).
pub fn safe_upload_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("file");
    let cleaned: String =
        base.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    let cleaned = cleaned.trim_matches('.');
    if cleaned.is_empty() {
        "attachment.bin".to_string()
    } else if cleaned.len() > 120 {
        cleaned[cleaned.len() - 120..].to_string()
    } else {
        cleaned.to_string()
    }
}

/// Parse combined `tmux list-panes` + `ps` output into classified `TmuxPane` entries.
pub fn parse_discovery(output: &str) -> Vec<TmuxPane> {
    let (panes_part, after_ps) = match output.split_once("---OMNIMEA-PS---") {
        Some((a, b)) => (a, b),
        None => (output, ""),
    };
    let (ps_part, tails_part) = match after_ps.split_once("---OMNIMEA-TAILS---") {
        Some((a, b)) => (a, b),
        None => (after_ps, ""),
    };
    let mut pane_tails: HashMap<String, String> = HashMap::new();
    let mut cur_tail_id: Option<String> = None;
    let mut cur_tail_buf = String::new();
    for tline in tails_part.lines() {
        if let Some(rest) = tline.strip_prefix("---OMNIMEA-TAIL:")
            && let Some(pid) = rest.strip_suffix("---")
        {
            if let Some(prev_id) = cur_tail_id.take() {
                pane_tails.insert(prev_id, std::mem::take(&mut cur_tail_buf));
            }
            cur_tail_id = Some(pid.trim().to_string());
        } else if cur_tail_id.is_some() {
            cur_tail_buf.push_str(tline);
            cur_tail_buf.push('\n');
        }
    }
    if let Some(prev_id) = cur_tail_id {
        pane_tails.insert(prev_id, cur_tail_buf);
    }
    let procs = parse_ps(ps_part);
    let children = build_children(&procs);

    let mut panes = Vec::new();
    for line in panes_part.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 14 {
            continue;
        }
        let pane_pid = cols[6].trim().parse::<u32>().unwrap_or(0);
        let pane_title = cols[7].trim().to_string();
        let current_command = cols[8].trim().to_string();
        let session_name = cols[1].trim().to_string();
        let window_name = cols[3].trim().to_string();

        let descendants = collect_descendants(pane_pid, &procs, &children);
        let (agent, agent_label, agent_command) =
            classify_pane(&descendants, &current_command, &pane_title, &window_name, &session_name);
        let pane_id = cols[4].trim().to_string();
        let tmux_opt = cols.get(14).map(|s| s.trim()).filter(|s| !s.is_empty());
        let tail_raw = pane_tails.get(&pane_id).map(String::as_str).unwrap_or("");
        let explained = detect::explain_buffer(agent, tail_raw, tmux_opt, &current_command);

        panes.push(TmuxPane {
            session_id: cols[0].trim().to_string(),
            session_name,
            window_index: cols[2].trim().parse().unwrap_or(0),
            window_name,
            pane_id,
            pane_index: cols[5].trim().parse().unwrap_or(0),
            pane_pid,
            pane_title,
            current_command,
            cwd: cols[9].trim().to_string(),
            width: cols[10].trim().parse().unwrap_or(80),
            height: cols[11].trim().parse().unwrap_or(24),
            active: cols[12].trim() == "1",
            attached: cols[13].trim().parse::<u32>().unwrap_or(0) > 0,
            agent,
            agent_label,
            agent_command,
            state: explained.state,
            state_source: explained.source,
            state_reason: explained.reason,
            preview: explained.preview,
            interactive_tui: explained.interactive_tui,
        });
    }

    sort_panes(&mut panes);
    panes
}

/// Order panes for the picker and Inbox: AI agents first, then attention urgency
/// (Blocked > Error > Done > Working > Idle), then attached/active, then by position.
pub fn sort_panes(panes: &mut [TmuxPane]) {
    panes.sort_by(|a, b| {
        b.agent
            .is_agent()
            .cmp(&a.agent.is_agent())
            .then_with(|| a.state.attention_rank().cmp(&b.state.attention_rank()))
            .then_with(|| b.attached.cmp(&a.attached))
            .then_with(|| b.active.cmp(&a.active))
            .then_with(|| a.session_name.cmp(&b.session_name))
            .then_with(|| a.window_index.cmp(&b.window_index))
            .then_with(|| a.pane_index.cmp(&b.pane_index))
    });
}

fn parse_capture(requested_pane: &str, output: &str) -> Result<PaneCapture, Error> {
    let (meta_and_ps, capture_raw) = output
        .split_once("\n---OMNIMEA-CAPTURE---\n")
        .or_else(|| output.split_once("---OMNIMEA-CAPTURE---"))
        .ok_or_else(|| Error::Config(format!("unexpected tmux capture output for {requested_pane}")))?;
    let (meta_part, ps_part) = meta_and_ps
        .split_once("\n---OMNIMEA-PS---\n")
        .or_else(|| meta_and_ps.split_once("---OMNIMEA-PS---"))
        .unwrap_or((meta_and_ps, ""));
    let meta_line = meta_part.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let cols: Vec<&str> = meta_line.split('\t').collect();
    let pane_id = cols.first().map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or(requested_pane).to_string();
    let cwd = cols.get(1).map(|s| s.trim()).unwrap_or("").to_string();
    let current_command = cols.get(2).map(|s| s.trim()).unwrap_or("").to_string();
    let pane_title = cols.get(3).map(|s| s.trim()).unwrap_or("").to_string();
    let pane_pid = cols.get(4).and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0);
    let tmux_opt = cols.get(5).map(|s| s.trim()).filter(|s| !s.is_empty());
    let home = cols.get(6).map(|s| s.trim()).unwrap_or("").to_string();

    let procs = parse_ps(ps_part);
    let children = build_children(&procs);
    let descendants = collect_descendants(pane_pid, &procs, &children);
    let (agent, agent_label, _) = classify_pane(&descendants, &current_command, &pane_title, "", "");

    let capture_raw =
        capture_raw.strip_prefix("\r\n").or_else(|| capture_raw.strip_prefix('\n')).unwrap_or(capture_raw);
    let explained = detect::explain_buffer(agent, capture_raw, tmux_opt, &current_command);
    let content = strip_ansi(capture_raw);
    let hash = hex_sha256(content.as_bytes());
    let busy = explained.state == AgentState::Working || detect_busy(&content);
    let usage = parse_usage(&content);

    Ok(PaneCapture {
        pane_id,
        cwd,
        home,
        current_command,
        pane_title,
        content,
        hash,
        agent,
        agent_label,
        busy,
        usage,
        state: explained.state,
        state_source: explained.source,
        state_reason: explained.reason,
        interactive_tui: explained.interactive_tui,
    })
}

pub(crate) fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn parse_ps(ps_part: &str) -> HashMap<u32, ProcInfo> {
    let mut map = HashMap::new();
    for line in ps_part.lines() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        let mut parts = s.split_whitespace();
        let Some(pid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else { continue };
        let Some(ppid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else { continue };
        let Some(comm) = parts.next() else { continue };
        // Reconstruct args slice preserving inner spacing after comm.
        let args =
            s.split_once(comm).map(|(_, rest)| rest.trim()).filter(|r| !r.is_empty()).unwrap_or(comm).to_string();
        map.insert(pid, ProcInfo { pid, ppid, comm: comm.to_string(), args });
    }
    map
}

fn build_children(procs: &HashMap<u32, ProcInfo>) -> HashMap<u32, Vec<u32>> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs.values() {
        if p.pid != p.ppid {
            children.entry(p.ppid).or_default().push(p.pid);
        }
    }
    children
}

fn collect_descendants<'a>(
    root_pid: u32,
    procs: &'a HashMap<u32, ProcInfo>,
    children: &HashMap<u32, Vec<u32>>,
) -> Vec<&'a ProcInfo> {
    let mut out = Vec::new();
    if root_pid == 0 {
        return out;
    }
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    queue.push_back((root_pid, 0u8));
    seen.insert(root_pid);
    while let Some((pid, depth)) = queue.pop_front() {
        if let Some(info) = procs.get(&pid) {
            out.push(info);
        }
        if depth >= 8 {
            continue;
        }
        if let Some(kids) = children.get(&pid) {
            for &kid in kids {
                if seen.insert(kid) {
                    queue.push_back((kid, depth + 1));
                }
            }
        }
    }
    out
}

fn classify_pane(
    descendants: &[&ProcInfo],
    current_command: &str,
    pane_title: &str,
    window_name: &str,
    session_name: &str,
) -> (AgentKind, String, String) {
    // 1. Check deepest/non-shell descendant processes first (e.g., node running claude/codex/gemini).
    let mut c_compiler_seen = false;
    for proc in descendants.iter().rev() {
        let low = proc.args.to_ascii_lowercase();
        let toks: Vec<&str> = low.split_whitespace().collect();
        if looks_like_c_compiler(&toks) {
            c_compiler_seen = true;
            continue;
        }
        if let Some((kind, label)) = match_command_signature(&proc.comm, &proc.args) {
            return (kind, label.to_string(), truncate_cmd(&proc.args, 120));
        }
    }
    // 2. Check tmux's reported current_command (unless a descendant was clearly a C compiler).
    if !(c_compiler_seen && current_command.eq_ignore_ascii_case("cc"))
        && let Some((kind, label)) = match_command_signature(current_command, current_command)
    {
        return (kind, label.to_string(), truncate_cmd(current_command, 120));
    }
    // 3. Check pane title, window name, session name (for wrapped/renamed agent sessions).
    for meta in [pane_title, window_name, session_name] {
        if let Some((kind, label)) = match_meta_signature(meta) {
            let cmd = if !current_command.is_empty() { current_command } else { meta };
            return (kind, label.to_string(), truncate_cmd(cmd, 120));
        }
    }
    (AgentKind::Tmux, AgentKind::Tmux.default_label().to_string(), truncate_cmd(current_command, 120))
}

/// Classify a process outside tmux (a herdr terminal) by its foreground command, then the command
/// it was launched with, then its title/name, the same way tmux panes are classified.
pub(crate) fn classify_process(comm: &str, args: &str, launch: &str, metas: &[&str]) -> (AgentKind, String, String) {
    if let Some((kind, label)) = match_command_signature(comm, args) {
        return (kind, label.to_string(), truncate_cmd(if args.is_empty() { comm } else { args }, 120));
    }
    let launch_bin = launch.split_whitespace().next().unwrap_or("");
    if let Some((kind, label)) = match_command_signature(launch_bin, launch) {
        return (kind, label.to_string(), truncate_cmd(launch, 120));
    }
    for meta in metas {
        if let Some((kind, label)) = match_meta_signature(meta) {
            return (kind, label.to_string(), truncate_cmd(if args.is_empty() { launch } else { args }, 120));
        }
    }
    let cmd = if args.is_empty() { launch } else { args };
    (AgentKind::Tmux, AgentKind::Tmux.default_label().to_string(), truncate_cmd(cmd, 120))
}

fn match_command_signature(comm: &str, args: &str) -> Option<(AgentKind, &'static str)> {
    let comm_base = comm.rsplit('/').next().unwrap_or(comm).to_ascii_lowercase();
    let args_low = args.to_ascii_lowercase();
    let tokens: Vec<&str> = args_low
        .split(|c: char| c.is_whitespace() || c == '=' || c == '"' || c == '\'')
        .filter(|t| !t.is_empty())
        .collect();
    let basenames: Vec<&str> = tokens.iter().map(|t| t.rsplit('/').next().unwrap_or(t)).collect();

    let has_bin = |names: &[&str]| names.iter().any(|n| comm_base == *n || basenames.contains(n));
    let has_substr = |pats: &[&str]| pats.iter().any(|p| args_low.contains(p));

    // Claude Code: claude, claude-code, @anthropic-ai/claude-code, or wrapper `cc` (not C compiler).
    if has_bin(&["claude", "claude-code"]) || has_substr(&["@anthropic-ai/claude-code", "/claude-code/"]) {
        return Some((AgentKind::Claude, "Claude Code"));
    }
    if (comm_base == "cc" || basenames.first().copied() == Some("cc")) && !looks_like_c_compiler(&tokens) {
        return Some((AgentKind::Claude, "Claude Code"));
    }

    // Codex CLI: codex, codex-cli, @openai/codex
    if has_bin(&["codex", "codex-cli"]) || has_substr(&["@openai/codex", "/codex-cli/"]) {
        return Some((AgentKind::Codex, "Codex CLI"));
    }

    // Antigravity CLI: agy, antigravity, antigravity-cli
    if has_bin(&["agy", "antigravity", "antigravity-cli"]) || has_substr(&["antigravity-cli"]) {
        return Some((AgentKind::Antigravity, "Antigravity CLI"));
    }

    // OpenCode: opencode, open-code
    if has_bin(&["opencode", "open-code"]) || has_substr(&["/opencode/"]) {
        return Some((AgentKind::Opencode, "OpenCode"));
    }

    // Aider: aider, aider-chat
    if has_bin(&["aider", "aider-chat"]) || has_substr(&["-m aider", "aider_chat"]) {
        return Some((AgentKind::Aider, "Aider"));
    }

    // Gemini CLI: gemini, gemini-cli, @google/gemini-cli
    if has_bin(&["gemini", "gemini-cli"]) || has_substr(&["@google/gemini-cli", "/gemini-cli/"]) {
        return Some((AgentKind::Gemini, "Gemini CLI"));
    }

    // Goose / Cline
    if has_bin(&["cline", "cline-cli"]) || has_substr(&["/cline-cli/"]) {
        return Some((AgentKind::Goose, "Cline"));
    }
    if has_bin(&["goose", "goose-cli"]) || has_substr(&["/goose-cli/"]) {
        return Some((AgentKind::Goose, "Goose"));
    }

    None
}

fn looks_like_c_compiler(tokens: &[&str]) -> bool {
    tokens.iter().any(|t| {
        matches!(*t, "-c" | "-o" | "-e" | "-s" | "-shared" | "-fpic" | "-wall" | "-o0" | "-o1" | "-o2" | "-o3")
            || t.starts_with("-i/")
            || t.starts_with("-l")
            || t.ends_with(".c")
            || t.ends_with(".cc")
            || t.ends_with(".cpp")
            || t.ends_with(".o")
            || t.ends_with(".s")
    })
}

fn match_meta_signature(meta: &str) -> Option<(AgentKind, &'static str)> {
    let low = meta.to_ascii_lowercase();
    let words: Vec<&str> =
        low.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_').filter(|w| !w.is_empty()).collect();
    let has = |w: &str| words.contains(&w);
    if has("claude") || has("claude-code") || low.contains("claude code") {
        return Some((AgentKind::Claude, "Claude Code"));
    }
    if has("codex") || has("codex-cli") {
        return Some((AgentKind::Codex, "Codex CLI"));
    }
    if has("agy") || has("antigravity") {
        return Some((AgentKind::Antigravity, "Antigravity CLI"));
    }
    if has("opencode") || has("open-code") {
        return Some((AgentKind::Opencode, "OpenCode"));
    }
    if has("aider") {
        return Some((AgentKind::Aider, "Aider"));
    }
    if has("gemini") || has("gemini-cli") {
        return Some((AgentKind::Gemini, "Gemini CLI"));
    }
    if has("cline") {
        return Some((AgentKind::Goose, "Cline"));
    }
    if has("goose") {
        return Some((AgentKind::Goose, "Goose"));
    }
    None
}

fn truncate_cmd(s: &str, max: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Strip ANSI CSI, OSC, DCS and 2-byte ESC escape sequences cleanly.
pub fn strip_ansi(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            0x1b => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                match bytes[i] {
                    // CSI: ESC [ ... (0x40..=0x7e)
                    b'[' => {
                        i += 1;
                        while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                            i += 1;
                        }
                        if i < bytes.len() {
                            i += 1;
                        }
                    }
                    // OSC / DCS / APC / PM: terminated by BEL (0x07) or ST (ESC \)
                    b']' | b'P' | b'^' | b'_' => {
                        i += 1;
                        while i < bytes.len() {
                            if bytes[i] == 0x07 {
                                i += 1;
                                break;
                            }
                            if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                                i += 2;
                                break;
                            }
                            i += 1;
                        }
                    }
                    // Charset designation ESC ( X, ESC ) X
                    b'(' | b')' | b'*' | b'+' => {
                        i = (i + 2).min(bytes.len());
                    }
                    // Other 2-byte escape sequence
                    _ => {
                        i += 1;
                    }
                }
            }
            b'\r' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    i += 1;
                } else {
                    // Bare carriage return (progress bar overwrite): drop text since last newline.
                    while let Some(&last) = out.last() {
                        if last == b'\n' {
                            break;
                        }
                        out.pop();
                    }
                    i += 1;
                }
            }
            // Keep printable UTF-8, newline and tab; drop other C0 control bytes.
            b'\n' | b'\t' | 0x20..=0xff => {
                out.push(bytes[i]);
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Detect whether the captured pane appears to be actively streaming/working.
pub fn detect_busy(content: &str) -> bool {
    const SPINNERS: &[char] =
        &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏', '◐', '◓', '◑', '◒', '⣾', '⣽', '⣻', '⢿', '⡿', '⣟', '⣯', '⣷'];
    let tail: Vec<&str> = content.lines().rev().filter(|l| !l.trim().is_empty()).take(8).collect();
    tail.iter().any(|line| {
        if line.chars().any(|c| SPINNERS.contains(&c)) {
            return true;
        }
        let low = line.to_ascii_lowercase();
        low.contains("esc to interrupt")
            || low.contains("ctrl+c to interrupt")
            || low.contains("thinking…")
            || low.contains("thinking...")
            || low.contains("working…")
            || low.contains("working...")
            || low.contains("generating…")
            || low.contains("generating...")
    })
}

/// Parse optional model name, context window %, 5-hour quota %, and weekly quota % from status lines.
pub fn parse_usage(content: &str) -> Option<UsageMetrics> {
    let mut u = UsageMetrics::default();
    let tail: Vec<&str> = content.lines().rev().filter(|l| !l.trim().is_empty()).take(18).collect();

    for line in &tail {
        let low = line.to_ascii_lowercase();

        // Model name heuristic (Antigravity, Claude, Codex, Gemini, OpenCode).
        if u.model.is_none() {
            for marker in ["gemini ", "claude ", "gpt-", "o3", "o4", "codex ", "sonnet", "opus", "haiku", "deepseek"] {
                if let Some(pos) = model_marker_at(&low, marker) {
                    let candidate = line[pos..].trim();
                    let cleaned: String = candidate
                        .split(['│', '|', '•', '\t'])
                        .next()
                        .unwrap_or(candidate)
                        .trim()
                        .chars()
                        .take(42)
                        .collect();
                    if cleaned.len() >= 3 {
                        u.model = Some(cleaned);
                        break;
                    }
                }
            }
        }

        // Context percentage: e.g. "42% context", "context: 64%", "ctx 38%", "62% context left"
        if u.context_pct.is_none()
            && (low.contains("context") || low.contains("ctx"))
            && let Some((pct, left)) = extract_pct_near(&low, &["context", "ctx"])
        {
            u.context_pct = Some(if left { 100u8.saturating_sub(pct) } else { pct });
            u.context_detail = Some(if left { format!("{pct}% left") } else { format!("{pct}% used") });
        }

        // 5-hour limit (remaining %): e.g. "5h: 35% used" -> 65% remaining; "5h limit 60% left" -> 60%
        if u.limit_5h_pct.is_none()
            && (low.contains("5h") || low.contains("5-h") || low.contains("5 hour") || low.contains("session limit"))
            && let Some((pct, left)) = extract_pct_near(&low, &["5h", "5-h", "5 hour", "session"])
        {
            let rem = if left { pct } else { 100u8.saturating_sub(pct) };
            u.limit_5h_pct = Some(rem);
            u.limit_5h_detail = Some(format!("{rem}%"));
        }

        // Weekly limit (remaining %): e.g. "7d: 18% used" -> 82% remaining; "weekly 70% left" -> 70%
        if u.limit_weekly_pct.is_none()
            && (low.contains("7d") || low.contains("week"))
            && let Some((pct, left)) = extract_pct_near(&low, &["7d", "weekly", "week"])
        {
            let rem = if left { pct } else { 100u8.saturating_sub(pct) };
            u.limit_weekly_pct = Some(rem);
            u.limit_weekly_detail = Some(format!("{rem}%"));
        }
    }

    if u.model.is_some() || u.context_pct.is_some() || u.limit_5h_pct.is_some() || u.limit_weekly_pct.is_some() {
        Some(u)
    } else {
        None
    }
}

/// Where `marker` starts a model name in `low` (a lowercased status line), not just a word in prose:
/// at a word start, `o3`/`o4` as a whole token, and `claude `/`gemini `/`codex ` followed by a
/// version or a family name ("Claude Opus 5.5", "Gemini 4 Neon"), never by an ordinary word
/// ("Claude organizes it…", "Claude Code v2.1").
fn model_marker_at(low: &str, marker: &str) -> Option<usize> {
    const FAMILIES: [&str; 8] = ["opus", "sonnet", "haiku", "pro", "flash", "neon", "carbon", "ultra"];
    let bytes = low.as_bytes();
    let mut from = 0;
    while let Some(rel) = low[from..].find(marker) {
        let pos = from + rel;
        from = pos + marker.len();
        if pos > 0 && bytes[pos - 1].is_ascii_alphanumeric() {
            continue;
        }
        let rest = &low[pos + marker.len()..];
        let ok = match marker {
            "claude " | "gemini " | "codex " => {
                let next = rest.split_whitespace().next().unwrap_or("");
                next.starts_with(|c: char| c.is_ascii_digit())
                    || FAMILIES.iter().any(|f| next.trim_end_matches([',', '.', ')']) == *f)
            }
            "o3" | "o4" => !rest.starts_with(|c: char| c.is_ascii_alphanumeric()),
            _ => true,
        };
        if ok {
            return Some(pos);
        }
    }
    None
}

fn extract_pct_near(line: &str, keys: &[&str]) -> Option<(u8, bool)> {
    for seg in line.split(['│', '|', '•', '\t']) {
        if keys.iter().any(|k| seg.contains(k))
            && let Some(pct) = find_percent(seg)
        {
            let is_left = seg.contains("left") || seg.contains("remain");
            return Some((pct, is_left));
        }
    }
    None
}

fn find_percent(s: &str) -> Option<u8> {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'%' && i > 0 {
            let mut j = i;
            while j > 0 && (bytes[j - 1].is_ascii_digit() || bytes[j - 1] == b'.') {
                j -= 1;
            }
            if j < i
                && let Ok(v) = s[j..i].parse::<f32>()
                && (0.0..=100.0).contains(&v)
            {
                return Some(v.round() as u8);
            }
        }
    }
    None
}

/// Parse combined silent probe output (`---OMNIMEA-CTX---`, `---OMNIMEA-QUOTA---`, `---OMNIMEA-MODELS---`).
pub fn parse_probe_output(raw: &str, model_hint: &str) -> AgentProbe {
    parse_probe_output_at(raw, model_hint, unix_now())
}

fn parse_probe_output_at(raw: &str, model_hint: &str, now: i64) -> AgentProbe {
    let mut probe = AgentProbe::default();
    let after_ctx = raw.split_once("---OMNIMEA-CTX---").map(|(_, r)| r).unwrap_or("");
    let (ctx_part, after_quota) = after_ctx.split_once("---OMNIMEA-QUOTA---").unwrap_or((after_ctx, ""));
    let (quota_part, models_part) = after_quota.split_once("---OMNIMEA-MODELS---").unwrap_or((after_quota, ""));

    if !parse_codex_token_count(ctx_part, now, &mut probe.usage) {
        parse_context_json_line(ctx_part, &mut probe.usage);
    }
    let active_model = probe.usage.model.as_deref().unwrap_or(model_hint).to_string();
    for (age, answer) in quota_answers(quota_part) {
        let read = parse_claude_usage(&answer, now, &mut probe.usage)
            || parse_agy_usage(&answer, &active_model, now - age.unwrap_or(0), &mut probe.usage);
        if read {
            probe.usage.limits_age = age;
            break;
        }
    }
    probe.models = parse_agy_models(models_part);
    probe
}

/// The quota section's answers, the newest first: each after its `OMNIMEA-AGE <seconds>` line
/// (`QUOTA_FN`), or the section whole when it has none.
fn quota_answers(quota_part: &str) -> Vec<(Option<i64>, String)> {
    let mut out: Vec<(Option<i64>, String)> = vec![(None, String::new())];
    for line in quota_part.lines() {
        match line.trim().strip_prefix("OMNIMEA-AGE ") {
            Some(age) => out.push((Some(age.trim().parse().map_or(0, |a: i64| a.max(0))), String::new())),
            None => {
                let text = &mut out.last_mut().expect("never empty").1;
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    out.retain(|(_, text)| !text.trim().is_empty());
    out.sort_by_key(|(age, _)| age.unwrap_or(0));
    out
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        let m = n as f64 / 1_000_000.0;
        if (m - m.round()).abs() < 0.05 { format!("{}M", m.round() as u64) } else { format!("{m:.1}M") }
    } else if n >= 1_000 {
        format!("{}k", (n + 500) / 1_000)
    } else {
        n.to_string()
    }
}

fn extract_json_u64(line: &str, key: &str) -> Option<u64> {
    let needle = format!("\"{key}\"");
    let pos = line.find(&needle)?;
    let rest = &line[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() { None } else { digits.parse().ok() }
}

fn extract_json_str(line: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = line.find(&needle)?;
    let rest = &line[pos + needle.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let inner = after.strip_prefix('"')?;
    let end = inner.find('"')?;
    let val = inner[..end].trim();
    if val.is_empty() { None } else { Some(val.to_string()) }
}

fn parse_context_json_line(ctx_part: &str, usage: &mut UsageMetrics) {
    let Some(line) = ctx_part.lines().rev().find(|l| l.contains("\"input_tokens\"")) else {
        return;
    };
    let input = extract_json_u64(line, "input_tokens").unwrap_or(0);
    let cache_read = extract_json_u64(line, "cache_read_tokens")
        .or_else(|| extract_json_u64(line, "cache_read_input_tokens"))
        .unwrap_or(0);
    let cache_create = extract_json_u64(line, "cache_creation_input_tokens").unwrap_or(0);
    let total = input + cache_read + cache_create;
    if total == 0 {
        return;
    }
    if usage.model.is_none() {
        usage.model = extract_json_str(line, "model");
    }
    let model_low = usage.model.as_deref().unwrap_or("").to_ascii_lowercase();
    let window: u64 = if model_low.contains("gemini") || model_low.contains("[1m]") || model_low.contains("1m") {
        1_000_000
    } else if model_low.contains("gpt-5") || model_low.contains("codex") {
        400_000
    } else {
        200_000
    };
    let pct = ((total as f64 / window as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
    usage.context_pct = Some(pct);
    usage.context_detail = Some(format!("{} / {}", format_tokens(total), format_tokens(window)));
}

/// Codex CLI `token_count` event (session JSONL): context from the LAST turn against
/// `model_context_window` (the cumulative `total_token_usage` overstates it many times over), and the
/// account's 5-hour / weekly `rate_limits` with their reset time. Returns false when the line is not
/// such an event, so older formats fall back to the generic parser.
fn parse_codex_token_count(ctx_part: &str, now: i64, usage: &mut UsageMetrics) -> bool {
    let Some(line) = ctx_part.lines().rev().find(|l| l.contains("\"token_count\"")) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        return false;
    };
    let payload = v.get("payload").unwrap_or(&v);
    if payload.get("type").and_then(|t| t.as_str()) != Some("token_count") {
        return false;
    }
    let info = payload.get("info");
    let last = info.and_then(|i| i.get("last_token_usage"));
    let used = last.and_then(|l| l.get("total_tokens").or_else(|| l.get("input_tokens"))).and_then(|n| n.as_u64());
    let window = info.and_then(|i| i.get("model_context_window")).and_then(|n| n.as_u64()).filter(|w| *w > 0);
    if let (Some(used), Some(window)) = (used, window) {
        usage.context_pct = Some(((used as f64 / window as f64) * 100.0).round().clamp(0.0, 100.0) as u8);
        usage.context_detail = Some(format!("{} / {}", format_tokens(used), format_tokens(window)));
    }
    if let Some(limits) = payload.get("rate_limits").filter(|l| l.is_object()) {
        for key in ["primary", "secondary"] {
            let Some(w) = limits.get(key).filter(|w| w.is_object()) else { continue };
            let Some(used_pct) = w.get("used_percent").and_then(|n| n.as_f64()) else { continue };
            let minutes = w.get("window_minutes").and_then(|n| n.as_u64()).unwrap_or(0);
            let resets_at = w.get("resets_at").and_then(|n| n.as_i64());
            // 300 min = the 5-hour window, 10080 min = the week; otherwise primary/secondary order.
            let weekly = if minutes > 0 { minutes >= 24 * 60 } else { key == "secondary" };
            usage.set_limit(weekly, used_pct, resets_at, now);
            // As old as the turn that told them.
            let said = v.get("timestamp").and_then(|t| t.as_str()).and_then(rfc3339_epoch);
            usage.limits_age = said.map(|at| (now - at).max(0));
        }
    }
    true
}

/// Seconds since the epoch of an RFC 3339 time (`2026-12-11T17:40:00.269038+00:00`, `...Z`).
fn rfc3339_epoch(s: &str) -> Option<i64> {
    let s = s.trim();
    let num = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    if s.len() < 20 || s.as_bytes().get(4) != Some(&b'-') || !matches!(s.as_bytes().get(10), Some(b'T' | b't' | b' ')) {
        return None;
    }
    let (y, mo, d, h, mi, se) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let rest = &s[19..];
    let rest = rest.strip_prefix('.').map_or(rest, |r| r.trim_start_matches(|c: char| c.is_ascii_digit()));
    let offset = match rest {
        "Z" | "z" => 0,
        o if o.len() == 6 && (o.starts_with('+') || o.starts_with('-')) && o.as_bytes()[3] == b':' => {
            let v = o[1..3].parse::<i64>().ok()? * 3600 + o[4..6].parse::<i64>().ok()? * 60;
            if o.starts_with('-') { -v } else { v }
        }
        _ => return None,
    };
    // Days from the civil date (H. Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se - offset)
}

/// The limits Claude Code keeps: `five_hour` / `seven_day` with `utilization` (% used) and
/// `resets_at`. False when the section holds no such answer (no sign-in, no network, not Claude).
fn parse_claude_usage(quota_part: &str, now: i64, usage: &mut UsageMetrics) -> bool {
    let Some(json) = quota_part.lines().map(str::trim).find(|l| l.starts_with('{') && l.contains("\"five_hour\""))
    else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return false };
    let mut any = false;
    for (key, weekly) in [("five_hour", false), ("seven_day", true)] {
        let Some(w) = v.get(key).filter(|w| w.is_object()) else { continue };
        let Some(used) = w.get("utilization").and_then(serde_json::Value::as_f64) else { continue };
        let reset = w.get("resets_at").and_then(serde_json::Value::as_str).and_then(rfc3339_epoch);
        usage.set_limit(weekly, used, reset, now);
        any = true;
    }
    any
}

/// `2d 4h`, `3h 12m`, `7m` (a started minute counts as one).
fn format_duration(secs: i64) -> String {
    let mins = (secs.max(0) + 59) / 60;
    let (d, h, m) = (mins / 1440, mins % 1440 / 60, mins % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

fn clean_cli_lines(raw: &str) -> Vec<String> {
    let stripped = strip_ansi(raw);
    stripped
        .split('\n')
        .map(|l| l.rsplit('\r').next().unwrap_or(l).trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with("Fetching "))
        .collect()
}

/// Find a percentage (`82%`) or trailing decimal quota value (`53.86`, `100.0`) on a quota row.
fn find_quota_value(line: &str) -> Option<u8> {
    if let Some(p) = find_percent(line) {
        return Some(p);
    }
    // Antigravity TUI `/usage` modal prints `Weekly Limit Remaining  ████  53.86` (no `%` sign).
    for tok in line.split_whitespace().rev() {
        let cleaned = tok.trim_matches(|c: char| !c.is_ascii_digit() && c != '.');
        if cleaned.is_empty() || !cleaned.contains('.') {
            continue;
        }
        if let Ok(v) = cleaned.parse::<f64>()
            && (0.0..=100.0).contains(&v)
        {
            return Some(v.round().clamp(0.0, 100.0) as u8);
        }
    }
    None
}

fn extract_refresh_hint(line: &str) -> Option<String> {
    let low = line.to_ascii_lowercase();
    for prefix in ["refreshes in ", "resets in ", "reset in "] {
        if let Some(pos) = low.find(prefix) {
            let val = line[pos + prefix.len()..].trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

/// Seconds of a CLI's `3d 4h`, `1h 33m`, `45m`; None for anything else (a date).
fn parse_duration(s: &str) -> Option<i64> {
    let mut secs = 0;
    for tok in s.split_whitespace() {
        let unit = match tok.chars().last()? {
            'd' => 86_400,
            'h' => 3600,
            'm' => 60,
            's' => 1,
            _ => return None,
        };
        secs += tok[..tok.len() - 1].parse::<i64>().ok()? * unit;
    }
    (secs > 0).then_some(secs)
}

/// `agy usage` as it was at `said` (Unix seconds). False when it holds no limits (not signed in).
fn parse_agy_usage(quota_part: &str, model_hint: &str, said: i64, usage: &mut UsageMetrics) -> bool {
    let want_claude = {
        let m = model_hint.to_ascii_lowercase();
        m.contains("claude") || m.contains("sonnet") || m.contains("opus") || m.contains("haiku") || m.contains("gpt")
    };
    let mut best_5h: Option<(bool, u8, String, Option<i64>)> = None;
    let mut best_w: Option<(bool, u8, String, Option<i64>)> = None;
    // Track section headers in TUI `/usage` modal (`GEMINI MODELS` vs `CLAUDE AND GPT MODELS`).
    let mut section_claude: Option<bool> = None;

    let lines = clean_cli_lines(quota_part);
    for (idx, line) in lines.iter().enumerate() {
        let low = line.to_ascii_lowercase();
        if (low.contains("claude") || low.contains("gpt")) && low.contains("model") && find_quota_value(line).is_none()
        {
            section_claude = Some(true);
            continue;
        }
        if low.contains("gemini") && low.contains("model") && find_quota_value(line).is_none() {
            section_claude = Some(false);
            continue;
        }

        let is_5h = low.contains("five hour")
            || low.contains("5-hour")
            || low.contains("5 hour")
            || low.contains("5h")
            || low.contains("current session");
        let is_week =
            low.contains("weekly") || low.contains("current week") || low.contains("week") || low.contains("7d");
        if !is_5h && !is_week {
            continue;
        }
        let Some(rem) = find_quota_value(line) else { continue };

        let is_claude_row = low.contains("claude") || low.contains("gpt") || section_claude == Some(true);
        let is_gemini_row = low.contains("gemini") || section_claude == Some(false);
        let matches = if want_claude { is_claude_row } else { is_gemini_row || !is_claude_row };

        // Optional reset time: inline after '%' OR on the following line ("Refreshes in 1h 33m").
        let inline_reset = line
            .split_once('%')
            .map(|(_, tail)| tail.trim())
            .filter(|t| !t.is_empty() && !t.starts_with("1970-"))
            .map(|t| {
                let parts: Vec<&str> = t.split_whitespace().collect();
                if parts.len() >= 2 && parts[0].len() == 10 {
                    format!("{} {}", &parts[0][5..], parts[1])
                } else {
                    t.to_string()
                }
            })
            .or_else(|| extract_refresh_hint(line));
        let next_reset = lines.get(idx + 1).and_then(|l| extract_refresh_hint(l));
        let reset = inline_reset.or(next_reset);
        let resets_at = reset.as_deref().and_then(parse_duration).map(|left| said + left);

        let detail = match reset {
            Some(r) => format!("{rem}% · ↻ {r}"),
            None => format!("{rem}%"),
        };

        if is_5h {
            if best_5h.as_ref().is_none_or(|(m, ..)| !*m && matches) {
                best_5h = Some((matches, rem, detail, resets_at));
            }
        } else if is_week && best_w.as_ref().is_none_or(|(m, ..)| !*m && matches) {
            best_w = Some((matches, rem, detail, resets_at));
        }
    }

    let any = best_5h.is_some() || best_w.is_some();
    if let Some((_, rem, detail, resets_at)) = best_5h {
        usage.limit_5h_pct = Some(rem);
        usage.limit_5h_detail = Some(detail);
        usage.limit_5h_resets_at = resets_at;
    }
    if let Some((_, rem, detail, resets_at)) = best_w {
        usage.limit_weekly_pct = Some(rem);
        usage.limit_weekly_detail = Some(detail);
        usage.limit_weekly_resets_at = resets_at;
    }
    any
}

fn parse_agy_models(models_part: &str) -> Vec<ModelOption> {
    let mut out = Vec::new();
    for line in clean_cli_lines(models_part) {
        if line.starts_with("Error:") || line.starts_with("Usage:") || line.starts_with("Quota:") {
            continue;
        }
        // Format: "gemini-4-neon-high             Gemini 4 Neon (High)"
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(id) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        let Some(label) = parts.next().map(str::trim).filter(|s| !s.is_empty()) else { continue };
        if !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/')) {
            continue;
        }
        if !id.contains('-') && !id.contains('.') {
            continue;
        }
        out.push(ModelOption { id: id.to_string(), label: label.to_string() });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn capture_script_uses_real_tabs_for_tmux_format() {
        let s = super::build_capture_script("'%0'", 200);
        assert!(s.contains("#{pane_id}\t#{pane_current_path}\t#{pane_current_command}"));
        assert!(!s.contains("#{pane_id}\\t"));
    }

    use super::*;

    #[test]
    fn acp_quota_gives_both_windows() {
        // claude-agent-acp 0.117.1 and codex-acp, `quota/status` (2026-12-22).
        let now = rfc3339_epoch("2026-12-22T10:20:00Z").unwrap();
        let claude = serde_json::json!({ "pools": [
            { "poolId": "plan", "state": "available", "meters": [
                { "meterId": "five_hour", "usedPercent": 57.5, "window": "PT5H", "resetsAt": "2026-12-22T12:20:00.000Z" },
                { "meterId": "seven_day", "usedPercent": 11.6, "window": "P7D", "resetsAt": "2026-12-28T17:00:00.000Z" } ] },
            { "poolId": "seven_day_opus", "meters": [{ "meterId": "seven_day", "usedPercent": 90, "window": "P7D" }] },
            { "poolId": "extra_usage", "state": "unavailable", "meters": [] } ] });
        let u = parse_acp_quota_at(&claude, now).unwrap();
        assert_eq!((u.limit_5h_pct, u.limit_5h_detail.as_deref()), (Some(43), Some("43% · ↻ 2h 0m")));
        assert_eq!((u.limit_weekly_pct, u.limit_5h_resets_at), (Some(88), Some(now + 7200)));
        let credits = serde_json::json!({ "pools": [{ "poolId": "credits", "meters": [{ "meterId": "balance", "remaining": 0 }] }] });
        assert_eq!(parse_acp_quota_at(&credits, now), None);
    }

    #[test]
    fn the_newest_kept_limits_are_taken_with_their_age() {
        let now = 1_797_934_000;
        let raw = "---OMNIMEA-CTX---\n\n---OMNIMEA-QUOTA---\nOMNIMEA-AGE 7000\n{\"five_hour\":{\"utilization\":10.0}}\n\nOMNIMEA-AGE 300\n{\"five_hour\":{\"utilization\":58},\"seven_day\":{\"utilization\":12}}\n---OMNIMEA-MODELS---\n";
        let u = parse_probe_output_at(raw, "", now).usage;
        assert_eq!((u.limit_5h_pct, u.limit_weekly_pct, u.limits_age), (Some(42), Some(88), Some(300)));
        // Antigravity's own words, kept ten minutes: its reset counts from then.
        let raw = "---OMNIMEA-CTX---\n---OMNIMEA-QUOTA---\nOMNIMEA-AGE 600\nGemini models  Five Hour Limit Remaining  16%\nRefreshes in 1h 33m\n---OMNIMEA-MODELS---\n";
        let u = parse_probe_output_at(raw, "gemini", now).usage;
        assert_eq!((u.limit_5h_pct, u.limit_5h_resets_at), (Some(16), Some(now - 600 + 5580)));
        assert_eq!((parse_duration("3d 4h"), parse_duration("12-09 13:59")), (Some(273_600), None));
    }

    /// The host side of it: one request in a while, the last good answer kept when it is refused,
    /// and Claude Code's own copy read without the rest of its file.
    #[cfg(unix)]
    #[test]
    fn kept_limits_outlive_a_refused_request() {
        let home = std::env::temp_dir().join(format!("sb-quota-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join(".claude.json"),
            "{\n  \"oauthAccount\": { \"emailAddress\": \"who@example.com\" },\n  \"cachedUsageUtilization\": {\n    \"fetchedAtMs\": 1797930731131,\n    \"utilization\": {\n      \"five_hour\": { \"utilization\": 58, \"resets_at\": \"2026-12-22T12:20:00+00:00\" },\n      \"seven_day\": { \"utilization\": 12 }\n    }\n  }\n}\n",
        )
        .unwrap();
        let run = |ask: &str, every: u32, more: &str| {
            let script = format!("{QUOTA_FN}\nask() {{ {ask}; }}\nquota agent {every} five_hour\n{more}");
            let out = std::process::Command::new("sh").args(["-c", &script]).env("HOME", &home).output().unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        assert!(run("echo '{\"five_hour\":1}'", 180, "").contains("{\"five_hour\":1}"));
        // Asked again at once: the kept answer, no request.
        assert!(run("echo '{\"five_hour\":2}'", 180, "").contains("{\"five_hour\":1}"));
        // Refused: the kept answer still.
        assert!(run("echo '429'", 0, "").contains("{\"five_hour\":1}"));
        let kept = run("true", 180, CLAUDE_KEPT_CMD);
        assert!(
            kept.contains("{\"five_hour\":{\"utilization\":58,")
                && kept.contains(",\"seven_day\":{\"utilization\":12}}"),
            "{kept}"
        );
        assert!(!kept.contains("example.com"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn detects_all_seven_ai_agents_and_fallback() {
        let sample = "\
$0\tdev\t0\tclaude\t%0\t0\t100\tClaude Code\tnode\t/home/alice/proj\t120\t40\t1\t1
$1\tcodex-work\t0\tmain\t%1\t0\t200\tbash\tnode\t/home/alice/api\t120\t40\t1\t0
$2\tagents\t0\tagy\t%2\t0\t300\tagy\tagy\t/home/alice/ops\t120\t40\t1\t0
$2\tagents\t1\topencode\t%3\t0\t400\tOpenCode\topencode\t/home/alice/web\t120\t40\t0\t0
$2\tagents\t2\taider\t%4\t0\t500\taider\tpython3\t/home/alice/ml\t120\t40\t0\t0
$2\tagents\t3\tgem\t%5\t0\t600\tgemini\tnode\t/home/alice/doc\t120\t40\t0\t0
$2\tagents\t4\tgoose\t%6\t0\t700\tgoose\tgoose\t/home/alice/go\t120\t40\t0\t0
$2\tagents\t5\tcline\t%7\t0\t800\tcline\tnode\t/home/alice/cl\t120\t40\t0\t0
$3\tshell\t0\tbash\t%8\t0\t900\talice@box\tbash\t/home/alice\t120\t40\t1\t0
$4\tbuild\t0\tcompile\t%9\t0\t1000\tcc\tcc\t/home/alice/c\t120\t40\t1\t0
---OMNIMEA-PS---
100 1 bash -bash
101 100 node /usr/local/bin/claude --model sonnet
200 1 zsh -zsh
201 200 node /home/alice/.npm/bin/codex --full-auto
300 1 bash -bash
301 300 agy chat
400 1 bash -bash
401 400 opencode
500 1 bash -bash
501 500 python3 -m aider --model sonnet
600 1 bash -bash
601 600 node /usr/lib/node_modules/@google/gemini-cli/dist/index.js
700 1 bash -bash
701 700 goose session start
800 1 bash -bash
801 800 node /usr/local/bin/cline
900 1 bash -bash
1000 1 bash -bash
1001 1000 cc -O2 -o main main.c
";
        let panes = parse_discovery(sample);
        assert_eq!(panes.len(), 10);
        let by_id: HashMap<&str, &TmuxPane> = panes.iter().map(|p| (p.pane_id.as_str(), p)).collect();
        assert_eq!(by_id["%0"].agent, AgentKind::Claude);
        assert_eq!(by_id["%1"].agent, AgentKind::Codex);
        assert_eq!(by_id["%2"].agent, AgentKind::Antigravity);
        assert_eq!(by_id["%3"].agent, AgentKind::Opencode);
        assert_eq!(by_id["%4"].agent, AgentKind::Aider);
        assert_eq!(by_id["%5"].agent, AgentKind::Gemini);
        assert_eq!(by_id["%6"].agent, AgentKind::Goose);
        assert_eq!(by_id["%6"].agent_label, "Goose");
        assert_eq!(by_id["%7"].agent, AgentKind::Goose);
        assert_eq!(by_id["%7"].agent_label, "Cline");
        assert_eq!(by_id["%8"].agent, AgentKind::Tmux);
        // C compiler `cc -O2 -o main main.c` must NOT be misclassified as Claude Code!
        assert_eq!(by_id["%9"].agent, AgentKind::Tmux);
        // AI agents must sort ahead of plain tmux panes.
        assert!(panes[..8].iter().all(|p| p.agent.is_agent()));
        assert!(panes[8..].iter().all(|p| !p.agent.is_agent()));
    }

    #[test]
    fn cc_wrapper_without_compiler_flags_detects_claude() {
        let (kind, label) = match_command_signature("cc", "cc --resume").unwrap();
        assert_eq!(kind, AgentKind::Claude);
        assert_eq!(label, "Claude Code");
        assert!(match_command_signature("cc", "cc -c foo.c -o foo.o").is_none());
        assert!(match_command_signature("gcc", "gcc main.c").is_none());
    }

    #[test]
    fn strips_ansi_csi_osc_and_cr_progress() {
        let raw =
            "\x1b]0;Claude Code\x07\x1b[1;32mHello\x1b[0m \x1b[38;5;208mworld\x1b[0m\r\nloading 10%\rloading 100%\n";
        assert_eq!(strip_ansi(raw), "Hello world\nloading 100%\n");
    }

    #[test]
    fn validates_targets_and_keys_strictly() {
        assert!(validate_target("%0").is_ok());
        assert!(validate_target("work:1.0").is_ok());
        assert!(validate_target("").is_err());
        assert!(validate_target("-t").is_err());
        assert!(validate_target("%0; rm -rf /").is_err());
        assert!(validate_key("C-c").is_ok());
        assert!(validate_key("Escape").is_ok());
        assert!(validate_key("C-c; id").is_err());
    }

    #[test]
    fn detects_busy_indicators() {
        assert!(detect_busy("Working on files\n⠋ Reading crates/sb-core/src/tmux.rs\n"));
        assert!(detect_busy("Response...\n(esc to interrupt)\n"));
        assert!(!detect_busy("Done! All tests passed.\n❯ \n"));
    }

    #[test]
    fn normalizes_multiline_paste_safely() {
        let raw = "line 1\r\nline 2\u{2028}line 3\0\n\n";
        assert_eq!(normalize_pane_input(raw, true), "line 1\nline 2\nline 3");
        assert_eq!(normalize_pane_input("keep\n", false), "keep\n");
    }

    #[test]
    fn parses_silent_agent_probe_context_quota_and_models() {
        let raw = "\
---OMNIMEA-CTX---
{\"step_index\":545,\"model\":\"gemini-4-neon-high\",\"input_tokens\":2372,\"cache_read_tokens\":177050,\"output_tokens\":3378}
---OMNIMEA-QUOTA---
\r⠋ Fetching usage...\rQuota:
Gemini Models          Weekly Limit Remaining     69%   2026-12-14 16:45 +03
Gemini Models          Five Hour Limit Remaining  73%   2026-12-09 13:59 +03
Claude and GPT models  Weekly Limit Remaining     50%   2026-12-14 19:19 +03
Claude and GPT models  Five Hour Limit Remaining  100%  1970-01-01 02:00 EET
---OMNIMEA-MODELS---
\r⠋ Fetching available models...\rgemini-4-neon-high             Gemini 4 Neon (High)
claude-opus-5-5-high           Claude Opus 5.5 (High)
";
        let p = parse_probe_output(raw, "Gemini 4 Neon · high");
        assert_eq!(p.usage.model.as_deref(), Some("gemini-4-neon-high"));
        assert_eq!(p.usage.context_pct, Some(18));
        assert_eq!(p.usage.context_detail.as_deref(), Some("179k / 1M"));
        assert_eq!(p.usage.limit_5h_pct, Some(73));
        assert_eq!(p.usage.limit_5h_detail.as_deref(), Some("73% · ↻ 12-09 13:59"));
        assert_eq!(p.usage.limit_weekly_pct, Some(69));
        assert_eq!(p.usage.limit_weekly_detail.as_deref(), Some("69% · ↻ 12-14 16:45"));
        assert_eq!(p.models.len(), 2);
        assert_eq!(p.models[0].id, "gemini-4-neon-high");
        assert_eq!(p.models[1].label, "Claude Opus 5.5 (High)");
    }

    #[test]
    fn claude_limits_are_read_with_their_reset_times() {
        assert_eq!(rfc3339_epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(rfc3339_epoch("2026-12-11T17:40:00.269038+00:00"), Some(1_797_010_800));
        assert_eq!(rfc3339_epoch("2026-12-11T20:40:00+03:00"), Some(1_797_010_800));
        assert_eq!(rfc3339_epoch("yesterday"), None);
        // Real answer shape (2026-12-11), trimmed.
        let raw = "---OMNIMEA-CTX---\n---OMNIMEA-QUOTA---\n{\"five_hour\":{\"utilization\":22.0,\"resets_at\":\"2026-12-11T17:40:00.269038+00:00\"},\"seven_day\":{\"utilization\":19.0,\"resets_at\":\"2026-12-14T17:00:00.269060+00:00\"},\"seven_day_opus\":null}\n---OMNIMEA-MODELS---\n";
        let now = 1_797_010_800 - 3 * 3600 - 12 * 60;
        let p = parse_probe_output_at(raw, "claude-opus-5-5", now);
        assert_eq!(p.usage.limit_5h_pct, Some(78));
        assert_eq!(p.usage.limit_5h_detail.as_deref(), Some("78% · ↻ 3h 12m"));
        assert_eq!(p.usage.limit_weekly_pct, Some(81));
        assert!(p.usage.limit_weekly_detail.as_deref().unwrap().starts_with("81% · ↻ 3d"));
        // No sign-in or no network: nothing is made up.
        let p =
            parse_probe_output_at("---OMNIMEA-CTX---\n---OMNIMEA-QUOTA---\n\n---OMNIMEA-MODELS---\n", "claude", now);
        assert_eq!(p.usage.limit_5h_pct, None);
    }

    #[test]
    fn kill_and_rename_touch_only_the_panes_session() {
        let k = kill_session_script("%3").unwrap();
        assert!(
            k.contains("display-message -p -t '%3' '#{session_id}'") && k.ends_with("tmux kill-session -t \"$S\""),
            "{k}"
        );
        assert!(kill_session_script("%3; rm -rf ~").is_err());
        assert!(kill_session_script("-t x").is_err());
        let r = rename_session_script("%3", " ops main ").unwrap();
        assert!(r.ends_with("rename-session -t \"$S\" -- 'ops main'"), "{r}");
        let q = rename_session_script("%3", "it's $(id)").unwrap();
        assert!(q.ends_with("-- 'it'\\''s $(id)'"), "a name is quoted, never run: {q}");
        for bad in ["", "  ", "a:b", "a.b", "-x", "a\nb"] {
            assert!(rename_session_script("%3", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn scroll_script_targets_one_pane_only() {
        let up = scroll_script("%3", 5).unwrap();
        assert!(up.starts_with("tmux copy-mode -e -t '%3' && "), "{up}");
        assert!(up.contains("send-keys -t '%3' -X -N 5 scroll-up"), "{up}");
        let down = scroll_script("%3", -500).unwrap();
        assert!(down.contains("#{pane_in_mode}") && down.contains("-N 200 scroll-down"), "{down}");
        assert!(!down.contains("copy-mode -e"), "scrolling forward never enters copy mode: {down}");
        assert!(up.contains("-X top-line") && down.contains("-X top-line"), "the place stays at a turn: {up}");
        let leave = scroll_script("%3", 0).unwrap();
        assert!(leave.contains("-X cancel") && leave.ends_with("; true"), "{leave}");
        // Only a pane id or a plain target: nothing the shell would run.
        assert!(scroll_script("%3; rm -rf ~", 1).is_err());
        assert!(scroll_script("$(id)", 1).is_err());
    }

    #[test]
    fn model_name_is_not_taken_from_prose() {
        // Claude Code's background sessions screen: prose and the app's own name are no model.
        let screen = "  A different way to work with Claude: hand off a bigger task than you would chat through, and Claude organizes it in the sections\n  above so you know when it needs you.\n ▐▛███▜▌   Claude Code v2.1.341\n────────\n❯ describe a task for a new session\n────────\n  ⏸ auto mode · enter to return · space to reply · ctrl+x to remove · ? for shortcuts";
        assert_eq!(parse_usage(screen).and_then(|u| u.model), None);
        let banner = "▝▜█████▛▘  New sessions: Opus 5.5 · high effort";
        assert_eq!(parse_usage(banner).and_then(|u| u.model).as_deref(), Some("Opus 5.5 · high effort"));
        assert_eq!(
            parse_usage("  Claude Opus 5.5 │ ctx 42%").and_then(|u| u.model).as_deref(),
            Some("Claude Opus 5.5")
        );
        assert_eq!(
            parse_usage("  gemini 4 neon · high").and_then(|u| u.model).as_deref(),
            Some("gemini 4 neon · high")
        );
        // "o3" inside a word or a hash is not the o3 model.
        assert_eq!(parse_usage("commit 9fo3a2 pushed, 2o4x").and_then(|u| u.model), None);
    }

    #[test]
    fn parses_model_and_quota_usage_metrics() {
        let screen = "Done.
Gemini 4 Neon · high │ 42% context │ 5h: 35% │ 7d: 18%
❯ 
";
        let u = parse_usage(screen).unwrap();
        assert_eq!(u.model.as_deref(), Some("Gemini 4 Neon · high"));
        assert_eq!(u.context_pct, Some(42));
        assert_eq!(u.limit_5h_pct, Some(65));
        assert_eq!(u.limit_weekly_pct, Some(82));

        let left_screen = "Claude Sonnet | 70% context left | 5h limit 60% remaining | week 85% left
";
        let u2 = parse_usage(left_screen).unwrap();
        assert_eq!(u2.context_pct, Some(30));
        assert_eq!(u2.limit_5h_pct, Some(60));
        assert_eq!(u2.limit_weekly_pct, Some(85));
    }

    #[test]
    fn parses_agy_tui_models_and_quota_modal() {
        let modal = r#"
Models & Quota

GEMINI MODELS
  Weekly Limit Remaining   ████████████────────  53.86
  Refreshes in 5d 4h 20m
  Five Hour Limit Remaining ███─────────────────  15.75
  Refreshes in 1h 33m

CLAUDE AND GPT MODELS
  Weekly Limit Remaining   ██████████──────────  50.00
  Refreshes in 5d 6h 54m
  Five Hour Limit Remaining ████████████████████ 100.0
  Quota available

Press Esc to close
"#;
        let mut gem = UsageMetrics::default();
        parse_agy_usage(modal, "gemini-4-neon-high", 0, &mut gem);
        assert_eq!(gem.limit_weekly_pct, Some(54));
        assert_eq!(gem.limit_weekly_detail.as_deref(), Some("54% · ↻ 5d 4h 20m"));
        assert_eq!(gem.limit_5h_pct, Some(16));
        assert_eq!(gem.limit_5h_detail.as_deref(), Some("16% · ↻ 1h 33m"));

        let mut claude = UsageMetrics::default();
        parse_agy_usage(modal, "claude-sonnet-5-5-medium", 0, &mut claude);
        assert_eq!(claude.limit_weekly_pct, Some(50));
        assert_eq!(claude.limit_weekly_detail.as_deref(), Some("50% · ↻ 5d 6h 54m"));
        assert_eq!(claude.limit_5h_pct, Some(100));
        assert_eq!(claude.limit_5h_detail.as_deref(), Some("100%"));
    }

    #[test]
    fn upload_dirs_and_safe_names() {
        assert_eq!(upload_dirs("/home/alice/app/"), vec!["/home/alice/app/.omnimea-uploads", "/tmp/omnimea-uploads"]);
        assert_eq!(upload_dirs(""), vec!["/tmp/omnimea-uploads"]);
        assert_eq!(safe_upload_name("../../evil photo (1).png"), "evil_photo__1_.png");
        assert_eq!(safe_upload_name("..."), "attachment.bin");
    }

    #[test]
    fn codex_token_count_gives_last_turn_context_and_rate_limits() {
        // Shape of a real Codex CLI 0.167 `token_count` event (numbers from a live session file).
        let line = r#"{"timestamp":"2026-12-10T10:30:27.701Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":3006916,"cached_input_tokens":2876672,"output_tokens":14680,"total_tokens":3021596},"last_token_usage":{"input_tokens":136941,"cached_input_tokens":135808,"output_tokens":4227,"total_tokens":141168},"model_context_window":475000},"rate_limits":{"limit_id":"codex","primary":{"used_percent":22.0,"window_minutes":300,"resets_at":1796916214},"secondary":{"used_percent":40.0,"window_minutes":10080,"resets_at":1797407519},"plan_type":"plus"}}}"#;
        let raw = format!("---OMNIMEA-CTX---\n{line}\n\n---OMNIMEA-QUOTA---\n\n---OMNIMEA-MODELS---\n");
        let now = 1796916214 - (3 * 3600 + 11 * 60 + 30);
        let u = parse_probe_output_at(&raw, "gpt-6.1-sol", now).usage;
        // Last turn, not the 3M cumulative total that used to pin the ring at 100%.
        assert_eq!(u.context_pct, Some(30));
        assert_eq!(u.context_detail.as_deref(), Some("141k / 475k"));
        assert_eq!(u.limit_5h_pct, Some(78));
        assert_eq!(u.limit_5h_detail.as_deref(), Some("78% · ↻ 3h 12m"));
        assert_eq!(u.limit_weekly_pct, Some(60));
        assert_eq!(u.limit_weekly_detail.as_deref(), Some("60% · ↻ 5d 19h"));

        // After the reset time the window is whole again (stale file).
        let u = parse_probe_output_at(&raw, "gpt-6.1-sol", 1796916214 + 5).usage;
        assert_eq!((u.limit_5h_pct, u.limit_5h_detail.as_deref()), (Some(100), Some("100%")));

        // No rate_limits (API key login): context only, quotas stay unknown.
        let no_limits = line.replace(r#""rate_limits":{"#, r#""x":{"#);
        let raw = format!("---OMNIMEA-CTX---\n{no_limits}\n---OMNIMEA-QUOTA---\n---OMNIMEA-MODELS---\n");
        let u = parse_probe_output_at(&raw, "", now).usage;
        assert_eq!((u.context_pct, u.limit_5h_pct, u.limit_weekly_pct), (Some(30), None, None));

        assert_eq!(format_duration(0), "0m");
        assert_eq!(format_duration(61), "2m");
        assert_eq!(format_duration(26 * 3600), "1d 2h");
    }
}
