//! Agent Client Protocol (ACP) JSON-RPC 2.0 transport over SSH stdio (Layer 1).
//! Zero remote HTTP servers or open ports: runs an ACP-capable agent over `russh::Channel::exec`
//! and streams structured chunks, reasoning, tool calls, interactive questions, usage metrics,
//! and permission requests directly to the UI.

use crate::git::validate_dir;
use crate::ssh::{Error, Session, quote, sh};
use crate::tmux::{AgentKind, ModelOption, UsageMetrics, parse_acp_quota};
use russh::{ChannelMsg, client};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, oneshot};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpAgentInfo {
    pub agent: AgentKind,
    pub label: String,
    pub command: String,
    pub available: bool,
    /// An npm package while the host has no Node.js 22+ to run it (none, or Debian's 18).
    #[serde(default)]
    pub needs_node: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpPermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpSavedSession {
    pub session_id: String,
    pub cwd: String,
    pub title: String,
    pub updated_at: String,
    pub agent: AgentKind,
    pub label: String,
    /// Its other folders, when the agent tells them.
    #[serde(default)]
    pub dirs: Vec<String>,
    /// The agent can rename and delete it (`change_acp_session`).
    #[serde(default)]
    pub can_rename: bool,
    #[serde(default)]
    pub can_delete: bool,
}

/// How a session is opened (`AcpHandle::start`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AcpOpen {
    /// Go on with this session.
    pub resume: Option<String>,
    /// Start from a copy of this session, which stays as it is.
    pub fork: Option<String>,
    /// The copy ends at this place (`AcpEvent::Cursor`), else it is whole.
    pub cursor: Option<String>,
    /// Folders the agent works in beside its own.
    pub dirs: Vec<String>,
    /// Antigravity: its terminal commands run in its sandbox.
    pub sandbox: bool,
    /// Antigravity: it asks for no permission at all.
    pub skip_permissions: bool,
}

/// What the agent (its version, `initialize`) can do beside a plain chat.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AcpFeatures {
    /// The agent's own version: its CLI's for Claude and Codex, not their adapters'.
    pub version: String,
    pub fork: bool,
    /// Pictures inside a message.
    pub image: bool,
    pub title: bool,
    /// Folders the session was opened with beside its own.
    pub dirs: Vec<String>,
    pub sandbox: bool,
    pub skip_permissions: bool,
}

/// A picture sent inside a message.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpImage {
    pub mime: String,
    /// Base64.
    pub data: String,
}

/// The goal the agent keeps working towards by itself (`/goal`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpGoal {
    pub objective: String,
    /// active, paused, blocked, limited, complete.
    pub status: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlanEntry {
    pub content: String,
    /// pending, in_progress, completed.
    pub status: String,
    pub priority: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpQuestionItem {
    pub question: String,
    pub options: Vec<String>,
    pub is_multi_select: bool,
}

/// How hard the model thinks: the agent's config option of category `thought_level` (Claude's
/// "effort": low … max), its levels and the one in use. Empty when the agent has none.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpEffort {
    /// The option's id, to set it with (`session/set_config_option`).
    #[serde(default)]
    pub config: String,
    #[serde(default)]
    pub levels: Vec<ModelOption>,
    #[serde(default)]
    pub current: Option<String>,
}

/// A choice the agent offers beside its model and effort: its permission mode, Codex's fast mode
/// and plan mode. `id` is empty for the modes of an agent without config options (they are set with
/// `session/set_mode`).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpOption {
    pub id: String,
    pub name: String,
    /// ACP's category; `mode` is the permission mode.
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub current: Option<String>,
    pub values: Vec<AcpOptionValue>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpOptionValue {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
}

/// A slash command (or skill) of the agent: sent as a prompt, `/name words`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AcpCommand {
    pub name: String,
    pub description: String,
    /// What may follow it; empty when it takes nothing.
    #[serde(default)]
    pub hint: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AcpEvent {
    Ready {
        acp_id: u64,
        session_id: String,
        agent: AgentKind,
        label: String,
        cwd: String,
        models: Vec<ModelOption>,
        current_model: Option<String>,
        #[serde(default)]
        effort: AcpEffort,
    },
    SessionTitle {
        acp_id: u64,
        title: String,
    },
    UsageUpdate {
        acp_id: u64,
        used: u64,
        size: u64,
    },
    /// The account's 5-hour and weekly limits, as the agent tells them after a turn
    /// (`quota/status_update`: claude-agent-acp, codex-acp).
    Quota {
        acp_id: u64,
        usage: UsageMetrics,
    },
    UserMessageChunk {
        acp_id: u64,
        text: String,
    },
    MessageChunk {
        acp_id: u64,
        text: String,
    },
    ThoughtChunk {
        acp_id: u64,
        text: String,
    },
    /// A tool call or an update of one: fields an update leaves out are None (keep what was had).
    ToolCall {
        acp_id: u64,
        tool_call_id: String,
        title: Option<String>,
        /// ACP tool kind: read, edit, delete, move, search, execute, think, fetch, other.
        kind: Option<String>,
        /// pending, in_progress, completed, failed.
        status: Option<String>,
        output: String,
        /// Files it works on (`locations`), with `:line` when given.
        locations: Vec<String>,
    },
    /// The agent's plan (its to-do list), whole each time.
    Plan {
        acp_id: u64,
        entries: Vec<PlanEntry>,
    },
    Question {
        acp_id: u64,
        request_id: String,
        questions: Vec<AcpQuestionItem>,
    },
    PermissionRequest {
        acp_id: u64,
        request_id: String,
        title: String,
        description: String,
        options: Vec<AcpPermissionOption>,
    },
    TurnDone {
        acp_id: u64,
        stop_reason: String,
    },
    Error {
        acp_id: u64,
        message: String,
    },
    /// The agent is gone (it ended, or was stopped): the session cannot go on.
    Closed {
        acp_id: u64,
        reason: String,
    },
    /// The connection went but the agent goes on on the host: `AcpHandle::reattach` over a new one.
    Detached {
        acp_id: u64,
    },
    /// Back on a connection (after `Detached`): what the agent said meanwhile follows.
    Attached {
        acp_id: u64,
    },
    /// Another device sent a prompt (its text came as `UserMessageChunk`): the agent works on it,
    /// until `OtherTurnDone`.
    TurnStarted {
        acp_id: u64,
    },
    /// The end of a turn another device asked for (`TurnDone` is this device's own).
    OtherTurnDone {
        acp_id: u64,
        stop_reason: String,
    },
    /// Another device chose the agent's model.
    ModelChanged {
        acp_id: u64,
        model: String,
    },
    /// The effort in use changed (another device chose it, or the agent's levels changed with its
    /// model): `levels` empty when only the level is known; no `current` either: the model in use
    /// has no levels.
    EffortChanged {
        acp_id: u64,
        levels: Vec<ModelOption>,
        current: Option<String>,
    },
    /// The agent's options beside the model and the effort, whole each time.
    Options {
        acp_id: u64,
        options: Vec<AcpOption>,
    },
    /// One of them changed; `id` empty: the permission mode.
    OptionChanged {
        acp_id: u64,
        id: String,
        value: String,
    },
    /// The agent's slash commands, whole each time.
    Commands {
        acp_id: u64,
        commands: Vec<AcpCommand>,
    },
    /// The agent takes messages into its running turn (`AcpHandle::steer`).
    CanSteer {
        acp_id: u64,
    },
    Features {
        acp_id: u64,
        features: AcpFeatures,
    },
    /// A place a copy of the conversation can end at (`AcpOpen::cursor`): `before:…` the user's
    /// last message, `after:…` the agent's last answer.
    Cursor {
        acp_id: u64,
        cursor: String,
    },
    /// The agent's goal as it is now; None: it has none.
    Goal {
        acp_id: u64,
        goal: Option<AcpGoal>,
    },
    /// A command the agent left running in the background, or a new state of it (`name` empty).
    Task {
        acp_id: u64,
        id: String,
        name: String,
        /// running, stopping, completed, failed, stopped…
        state: String,
    },
    /// Another device answered the agent's request (a permission): it is no longer asked here.
    Answered {
        acp_id: u64,
        request_id: String,
    },
    /// No turn is open and all the agent said up to byte `offset` of its output has been told: a
    /// device that keeps the conversation so far can join again from there (`AcpHandle::join`)
    /// instead of reading it all once more.
    Checkpoint {
        acp_id: u64,
        offset: u64,
    },
}

/// What a device that starts an agent writes beside it (`meta` in its folder), for another device
/// to join it (`list_running`, `AcpHandle::join`): no secrets, the session's own ids and names.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeepMeta {
    pub agent: AgentKind,
    pub label: String,
    pub cwd: String,
    pub session_id: String,
    #[serde(default)]
    pub models: Vec<ModelOption>,
    #[serde(default)]
    pub current_model: Option<String>,
    /// The config option the model is chosen with, when the agent has no model list of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_config: Option<String>,
    /// The build of Omnimea that started it (`CLIENT_VERSION`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    #[serde(default)]
    pub effort: AcpEffort,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<AcpOption>,
    #[serde(default)]
    pub steer: bool,
    #[serde(default)]
    pub features: AcpFeatures,
}

/// An agent running on the host apart from any connection: its folder and what it is.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunningAcp {
    pub keep: String,
    pub meta: KeepMeta,
}

/// The agent's sign-in methods (`initialize` → `authMethods`), in the order to try them: those that
/// reuse a sign-in the agent already keeps on the host (`oauth-personal`, a CLI login) before API
/// keys and cloud credentials, which need setting up.
pub fn auth_method_ids(init_res: &Value) -> Vec<String> {
    let mut ids: Vec<String> = init_res
        .get("authMethods")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|m| m.get("id").and_then(Value::as_str)).map(str::to_string).collect())
        .unwrap_or_default();
    let rank = |id: &str| {
        let l = id.to_ascii_lowercase();
        if l.contains("oauth") || l.contains("login") || l.contains("chatgpt") || l.contains("personal") {
            0
        } else if l.contains("key") {
            2
        } else {
            1
        }
    };
    ids.sort_by_key(|id| rank(id));
    ids
}

/// What the app shows when an agent needs signing in on the host: `ACP_LOGIN|<command>`, the
/// command to run in the host's terminal (the UI offers to paste it there).
pub fn login_needed(agent: AgentKind) -> String {
    let cmd = match agent {
        AgentKind::Codex => "codex login --device-auth",
        AgentKind::Claude => "claude auth login",
        AgentKind::Opencode => "opencode auth login",
        // Its own ACP sign-in (agy 1.5): the plain `agy` screen signs in its TUI with a link it
        // breaks over rows itself; this prints one line and takes the code.
        AgentKind::Antigravity => "agy acp --login",
        _ => acp_command_for(agent).map_or("", |(_, cmd)| cmd.split(' ').next().unwrap_or("")),
    };
    format!("ACP_LOGIN|{cmd}")
}

/// The agent turned the request down for want of a sign-in.
fn is_auth_error(e: &Error) -> bool {
    let m = e.to_string().to_ascii_lowercase();
    m.contains("auth")
        && (m.contains("required")
            || m.contains("needed")
            || m.contains("unauthenticated")
            || m.contains("not authenticated"))
}

/// An agent the app can start over ACP: how it is found on the host and started.
struct AcpSpec {
    /// Key in the discovery output.
    key: &'static str,
    kind: AgentKind,
    label: &'static str,
    /// The whitelisted command line that starts its ACP server on stdio.
    cmd: &'static str,
    /// Any of these on the PATH means it is installed.
    bins: &'static str,
    /// Runs on Node.js (an npm package): Node 22 or newer, as the adapters ask (`engines`).
    node: bool,
}

/// From the ACP agent registry (agentclientprotocol.com, 2026-12-12): the agents in wide use that
/// install with one command. Gemini CLI is gone (no longer available).
const ACP_AGENTS: &[AcpSpec] = &[
    AcpSpec {
        key: "antigravity",
        kind: AgentKind::Antigravity,
        label: "Antigravity CLI",
        cmd: "agy acp",
        bins: "agy",
        node: false,
    },
    AcpSpec {
        key: "claude",
        kind: AgentKind::Claude,
        label: "Claude Code",
        cmd: "claude-agent-acp",
        bins: "claude-agent-acp claude-code-acp",
        node: true,
    },
    AcpSpec {
        key: "codex",
        kind: AgentKind::Codex,
        label: "Codex CLI",
        cmd: "codex-acp",
        bins: "codex-acp",
        node: true,
    },
    AcpSpec {
        key: "opencode",
        kind: AgentKind::Opencode,
        label: "OpenCode",
        cmd: "opencode acp",
        bins: "opencode",
        node: false,
    },
    AcpSpec {
        key: "copilot",
        kind: AgentKind::Copilot,
        label: "GitHub Copilot CLI",
        cmd: "copilot --acp",
        bins: "copilot",
        node: true,
    },
    AcpSpec { key: "qwen", kind: AgentKind::Qwen, label: "Qwen Code", cmd: "qwen --acp", bins: "qwen", node: true },
    AcpSpec { key: "kimi", kind: AgentKind::Kimi, label: "Kimi Code", cmd: "kimi acp", bins: "kimi", node: true },
    AcpSpec { key: "cline", kind: AgentKind::Cline, label: "Cline", cmd: "cline --acp", bins: "cline", node: true },
    AcpSpec {
        key: "auggie",
        kind: AgentKind::Auggie,
        label: "Auggie (Augment)",
        cmd: "auggie --acp",
        bins: "auggie",
        node: true,
    },
    AcpSpec {
        key: "grok",
        kind: AgentKind::Grok,
        label: "Grok Build",
        cmd: "grok agent stdio",
        bins: "grok",
        node: true,
    },
    AcpSpec { key: "kilo", kind: AgentKind::Kilo, label: "Kilo Code", cmd: "kilo acp", bins: "kilo", node: true },
    AcpSpec { key: "goose", kind: AgentKind::Goose, label: "Goose", cmd: "goose acp", bins: "goose", node: false },
    AcpSpec {
        key: "vibe",
        kind: AgentKind::Vibe,
        label: "Mistral Vibe",
        cmd: "vibe-acp",
        bins: "vibe-acp",
        node: false,
    },
];

/// The oldest Node.js the npm-packaged agents run on.
const MIN_NODE: u32 = 22;

/// Whitelisted ACP launch command per supported agent kind.
pub fn acp_command_for(agent: AgentKind) -> Option<(&'static str, &'static str)> {
    ACP_AGENTS.iter().find(|a| a.kind == agent).map(|a| (a.label, a.cmd))
}

/// A JSON-RPC error as text: the message and, when the agent gives them, the details
/// (codex-acp answers «Internal error» with the reason in `data.details`). Kept short.
fn rpc_error_text(err: &Value) -> String {
    let message = err.get("message").and_then(Value::as_str).unwrap_or("ACP error");
    let data = err.get("data");
    let details = data
        .and_then(Value::as_str)
        .or_else(|| data.and_then(|d| d.get("details")).and_then(Value::as_str))
        .or_else(|| data.and_then(|d| d.get("message")).and_then(Value::as_str))
        .map(str::trim)
        .filter(|d| !d.is_empty() && *d != message);
    match details {
        Some(d) => {
            let d: String = d.chars().take(500).collect();
            format!("{message}: {d}")
        }
        None => message.to_string(),
    }
}

/// The shell line that starts an agent's ACP server. Claude's adapter was renamed
/// (`@zed-industries/claude-code-acp` → `@agentclientprotocol/claude-agent-acp`): the new name
/// first, the old one for hosts that still have it.
/// Claude's and Codex's lines note the version they run in the agent's folder (`$1/ver`), when
/// there is one: their adapters tell only their own.
fn exec_line(agent: AgentKind, cmd: &str, open: &AcpOpen) -> String {
    match agent {
        AgentKind::Antigravity => format!(
            "exec {cmd}{}{}",
            if open.sandbox { " --sandbox" } else { "" },
            if open.skip_permissions { " --dangerously-skip-permissions" } else { "" }
        ),
        // As Codex below: claude-agent-acp runs the Claude Code bundled with it (2.1.341 in adapter
        // 0.117) unless CLAUDE_CODE_EXECUTABLE names another, and Claude Code lists the models it
        // knows: Opus 5.6 was missing while the host's own `claude` (2.1.355) had it. The host's is taken when it is not older than the bundled one.
        AgentKind::Claude => CLAUDE_EXEC.into(),
        // codex-acp runs the Codex bundled with it unless CODEX_PATH names another. The bundled one
        // can be older than the user's `codex`, and the service lists models by the client's
        // version: a model the CLI has (gpt-6.3-astra, 2026-12-13) was missing over ACP. The
        // user's Codex is taken when it is not older than the bundled one.
        AgentKind::Codex => CODEX_EXEC.into(),
        _ => format!("exec {cmd}"),
    }
}

const CLAUDE_EXEC: &str = r#"c=$(command -v claude 2>/dev/null)
a=$(readlink -f "$(command -v claude-agent-acp)" 2>/dev/null)
if [ -n "$c" ] && [ -n "$a" ] && [ -z "$CLAUDE_CODE_EXECUTABLE" ]; then
  bv=$(sed -n 's/^ *"claudeCodeVersion": *"\([^"]*\)".*/\1/p' "${a%/dist/*}/node_modules/@anthropic-ai/claude-agent-sdk/package.json" "${a%/@agentclientprotocol/*}/@anthropic-ai/claude-agent-sdk/package.json" 2>/dev/null | head -n 1)
  sv=$("$c" --version 2>/dev/null | awk '{print $1}')
  case "$sv" in [0-9]*) if [ -n "$bv" ] && [ "$(printf '%s\n%s\n' "$bv" "$sv" | sort -V | tail -n 1)" = "$sv" ]; then export CLAUDE_CODE_EXECUTABLE="$c"; bv="$sv"; fi ;; esac
  [ -n "$1" ] && echo "$bv" >"$1/ver"
fi
command -v claude-agent-acp >/dev/null 2>&1 && exec claude-agent-acp
exec claude-code-acp"#;

const CODEX_EXEC: &str = r#"c=$(command -v codex 2>/dev/null)
if [ -n "$c" ] && [ -z "$CODEX_PATH" ]; then
  a=$(readlink -f "$(command -v codex-acp)" 2>/dev/null)
  pkg="${a%/dist/*}/node_modules/@openai/codex/package.json"
  bv=$(sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p' "$pkg" 2>/dev/null | head -n 1)
  sv=$("$c" --version 2>/dev/null | awk '{print $NF}')
  case "$sv" in [0-9]*) if [ -z "$bv" ] || [ "$(printf '%s\n%s\n' "$bv" "$sv" | sort -V | tail -n 1)" = "$sv" ]; then export CODEX_PATH="$c"; bv="$sv"; fi ;; esac
  [ -n "$1" ] && echo "$bv" >"$1/ver"
fi
exec codex-acp"#;

/// Probe which ACP-capable agent binaries exist on the remote host in one SSH `exec`, and the
/// major version of the Node.js found there (the npm-packaged agents need a recent one).
pub async fn discover_acp_agents(session: &Session) -> Result<Vec<AcpAgentInfo>, Error> {
    let entries = ACP_AGENTS.iter().map(|a| format!("\"{}:{}\"", a.key, a.bins)).collect::<Vec<_>>().join(" ");
    let script = format!(
        r#"export PATH="$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin:$HOME/.volta/bin:$HOME/.local/share/fnm/aliases/default/bin:/usr/local/bin:$PATH"
for d in "$HOME"/.nvm/versions/node/*/bin; do [ -d "$d" ] && PATH="$d:$PATH"; done
for entry in {entries}; do
  k="${{entry%%:*}}"
  ok=0
  for b in ${{entry#*:}}; do
    if command -v "$b" >/dev/null 2>&1; then ok=1; break; fi
  done
  printf '%s\t%s\n' "$k" "$ok"
done
v=$(node -v 2>/dev/null | sed 's/^v//; s/\..*//')
printf 'node\t%s\n' "${{v:-0}}""#
    );
    let mut out = Vec::new();
    let _ = session
        .exec(&sh(&script), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    Ok(parse_acp_discovery(&String::from_utf8_lossy(&out)))
}

pub fn parse_acp_discovery(raw: &str) -> Vec<AcpAgentInfo> {
    let mut found = HashMap::new();
    for line in raw.lines() {
        let mut cols = line.split('\t');
        if let (Some(k), Some(v)) = (cols.next(), cols.next()) {
            found.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let node: u32 = found.get("node").and_then(|v| v.parse().ok()).unwrap_or(0);
    ACP_AGENTS
        .iter()
        .map(|a| {
            let installed = found.get(a.key).is_some_and(|v| v == "1");
            // An npm-packaged agent on too old a Node.js fails at its first line (Node 18 from
            // Debian/Ubuntu): not offered, and the Node that is needed is said instead.
            let old_node = a.node && node < MIN_NODE;
            AcpAgentInfo {
                agent: a.kind,
                label: a.label.to_string(),
                command: a.cmd.to_string(),
                available: installed && !old_node,
                needs_node: old_node,
            }
        })
        .collect()
}

/// The session's models and the current one: the `model` select among its config options (Claude,
/// OpenCode, Codex and Antigravity all send it, 2026-12-22), else ACP's older `models` list. The
/// third value is that option's id: the model is then switched with `session/set_config_option`.
/// Codex and Antigravity send both, and their `models` names every model once per effort
/// (`gpt-6.3-astra[xhigh]`, `gemini-4-neon-high`) while the effort is an option of its own beside.
fn extract_models_from_session_result(res: &Value) -> (Vec<ModelOption>, Option<String>, Option<String>) {
    if let Some((id, models, current)) = model_config_option(res.get("configOptions")) {
        return (models, current, Some(id));
    }
    let (models, current) = listed_models(res);
    (models, current, None)
}

/// The select config option of category `model` (by id `model` when an agent leaves the
/// category out): its id, its values as models (groups flattened), and its current value.
fn model_config_option(opts: Option<&Value>) -> Option<(String, Vec<ModelOption>, Option<String>)> {
    let opt = opts?.as_array()?.iter().find(|o| {
        o.get("category").and_then(Value::as_str) == Some("model")
            || (o.get("category").is_none() && o.get("id").and_then(Value::as_str) == Some("model"))
    })?;
    let id = opt.get("id").and_then(Value::as_str).filter(|i| !i.is_empty())?.to_string();
    let mut models = Vec::new();
    let mut add = |o: &Value| {
        let Some(v) = o.get("value").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()) else { return };
        let label = o.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).unwrap_or(v);
        models.push(ModelOption { id: v.to_string(), label: label.to_string() });
    };
    for o in opt.get("options").and_then(Value::as_array).into_iter().flatten() {
        match o.get("options").and_then(Value::as_array) {
            Some(group) => group.iter().for_each(&mut add),
            None => add(o),
        }
    }
    let current = opt.get("currentValue").and_then(Value::as_str).map(String::from);
    (!models.is_empty()).then_some((id, models, current))
}

/// The select config option of category `thought_level` (Claude's `effort`; by id when an agent
/// leaves the category out). None when the agent, or the model in use, has none.
fn effort_config_option(opts: Option<&Value>) -> Option<AcpEffort> {
    let opt = opts?.as_array()?.iter().find(|o| {
        o.get("category").and_then(Value::as_str) == Some("thought_level")
            || (o.get("category").is_none()
                && matches!(o.get("id").and_then(Value::as_str), Some("effort" | "thought_level" | "reasoning_effort")))
    })?;
    let config = opt.get("id").and_then(Value::as_str).filter(|i| !i.is_empty())?.to_string();
    let mut levels = Vec::new();
    for o in opt.get("options").and_then(Value::as_array).into_iter().flatten() {
        let group = o.get("options").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![o.clone()]);
        for o in &group {
            let Some(v) = o.get("value").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()) else {
                continue;
            };
            let label = o.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).unwrap_or(v);
            levels.push(ModelOption { id: v.to_string(), label: label.to_string() });
        }
    }
    let current = opt.get("currentValue").and_then(Value::as_str).map(String::from);
    (!levels.is_empty()).then_some(AcpEffort { config, levels, current })
}

/// The agent's other select options, and its `modes` when they are not among them. None when the
/// answer has neither (an update that leaves them out).
fn other_options(res: &Value) -> Option<Vec<AcpOption>> {
    let text = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let value = |o: &Value, id: String| {
        let label = Some(text(o, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone());
        AcpOptionValue { id, label, description: short(&text(o, "description"), 300) }
    };
    let opts = res.get("configOptions").and_then(Value::as_array);
    let modes = res.get("modes").filter(|m| m.is_object());
    if opts.is_none() && modes.is_none() {
        return None;
    }
    let model = model_config_option(res.get("configOptions")).map(|(id, _, _)| id);
    let effort = effort_config_option(res.get("configOptions")).map(|e| e.config);
    let mut out = Vec::new();
    for o in opts.into_iter().flatten() {
        let id = text(o, "id");
        if id.is_empty() || Some(&id) == model.as_ref() || Some(&id) == effort.as_ref() {
            continue;
        }
        let mut values = Vec::new();
        for v in o.get("options").and_then(Value::as_array).into_iter().flatten() {
            let group = v.get("options").and_then(Value::as_array).cloned().unwrap_or_else(|| vec![v.clone()]);
            values.extend(
                group.iter().filter_map(|v| Some(text(v, "value")).filter(|i| !i.is_empty()).map(|i| value(v, i))),
            );
        }
        if values.is_empty() {
            continue;
        }
        let mut category = text(o, "category");
        if category.is_empty() && id == "mode" {
            category = "mode".into();
        }
        let current = o.get("currentValue").and_then(Value::as_str).map(String::from);
        out.push(AcpOption {
            name: Some(text(o, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
            id,
            category,
            current,
            values,
        });
    }
    if let Some(m) = modes
        && !out.iter().any(|o| o.category == "mode")
    {
        let values: Vec<_> = m
            .get("availableModes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| Some(text(v, "id")).filter(|i| !i.is_empty()).map(|i| value(v, i)))
            .collect();
        if !values.is_empty() {
            let current = m.get("currentModeId").and_then(Value::as_str).map(String::from);
            out.push(AcpOption { id: String::new(), name: "Mode".into(), category: "mode".into(), current, values });
        }
    }
    // The permission mode first: it is what is looked for.
    out.sort_by_key(|o| o.category != "mode");
    Some(out)
}

/// The start of a text, cut at a character.
fn short(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s.to_string(),
    }
}

fn parse_commands(update: &Value) -> Vec<AcpCommand> {
    let list = update.get("availableCommands").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|c| {
            let name = c.get("name").and_then(Value::as_str)?.trim().trim_start_matches('/').to_string();
            if name.is_empty() || name.contains(char::is_whitespace) {
                return None;
            }
            let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").trim().to_string();
            let hint = short(&text(c.pointer("/input/hint")), 160);
            // The skills' descriptions run to a page each.
            Some(AcpCommand { name, description: short(&text(c.get("description")), 200), hint })
        })
        .take(500)
        .collect()
}

fn listed_models(res: &Value) -> (Vec<ModelOption>, Option<String>) {
    let mut models = Vec::new();
    let mobj = res.get("models").unwrap_or(&Value::Null);
    if let Some(arr) = mobj.get("availableModels").and_then(Value::as_array) {
        for item in arr {
            let id =
                item.get("modelId").or_else(|| item.get("id")).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let label = item
                .get("name")
                .or_else(|| item.get("label"))
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .trim()
                .to_string();
            if !id.is_empty() {
                models.push(ModelOption { id, label });
            }
        }
    }
    let current = mobj
        .get("currentModelId")
        .and_then(Value::as_str)
        .map(String::from)
        .or_else(|| models.first().map(|m| m.label.clone()));
    (models, current)
}

fn extract_ask_questions(update: &Value) -> Vec<AcpQuestionItem> {
    let name = update.get("name").and_then(Value::as_str).unwrap_or("");
    let title = update.get("title").and_then(Value::as_str).unwrap_or("");
    let is_q = name.eq_ignore_ascii_case("ask_question")
        || name.eq_ignore_ascii_case("AskUserQuestion")
        || title.to_ascii_lowercase().contains("ask_question")
        || title.to_ascii_lowercase().contains("askuserquestion");
    if !is_q {
        return Vec::new();
    }
    let container = update.get("args").or_else(|| update.get("rawInput")).unwrap_or(&Value::Null);
    let mut out = Vec::new();
    if let Some(arr) = container.get("questions").and_then(Value::as_array) {
        for q in arr {
            let question = q.get("question").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let multi_select =
                q.get("is_multi_select").or_else(|| q.get("multiSelect")).and_then(Value::as_bool).unwrap_or(false);
            let mut options = Vec::new();
            if let Some(opts) = q.get("options").and_then(Value::as_array) {
                for o in opts {
                    if let Some(s) = o.as_str() {
                        options.push(s.to_string());
                    } else if let Some(s) = o.get("label").and_then(Value::as_str) {
                        options.push(s.to_string());
                    }
                }
            }
            if !question.is_empty() && !options.is_empty() {
                out.push(AcpQuestionItem { question, options, is_multi_select: multi_select });
            }
        }
    }
    out
}

/// Parse a single NDJSON ACP notification/request into zero or more UI-facing `AcpEvent`s.
pub fn parse_acp_incoming(acp_id: u64, msg: &Value) -> Vec<AcpEvent> {
    let method = match msg.get("method").and_then(Value::as_str) {
        Some(m) => m,
        None => return Vec::new(),
    };
    let params = msg.get("params").unwrap_or(&Value::Null);

    match method {
        "quota/status_update" => {
            parse_acp_quota(params).map(|usage| AcpEvent::Quota { acp_id, usage }).into_iter().collect()
        }
        "session/update" => {
            let update = params.get("update").unwrap_or(params);
            let kind = update.get("sessionUpdate").or_else(|| update.get("type")).and_then(Value::as_str).unwrap_or("");
            match kind {
                "session_info_update" => {
                    let mut out = Vec::new();
                    if let Some(title) = update.get("title").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                        out.push(AcpEvent::SessionTitle { acp_id, title: title.trim().to_string() });
                    }
                    if let Some(g) = update.pointer("/_meta/jetbrains/air/goal") {
                        let text = |k: &str| g.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
                        let objective = short(&text("objective"), 1000);
                        let goal = (!objective.is_empty()).then(|| AcpGoal { objective, status: text("status") });
                        out.push(AcpEvent::Goal { acp_id, goal });
                    }
                    out
                }
                "cursor_update" => {
                    let id = update.get("cursorId").and_then(Value::as_str).filter(|c| !c.is_empty());
                    // One the conversation cannot be copied at is of no use here.
                    let forks = update.get("capabilities").is_none_or(|c| c.get("fork").is_some());
                    id.filter(|_| forks)
                        .map(|c| AcpEvent::Cursor { acp_id, cursor: c.to_string() })
                        .into_iter()
                        .collect()
                }
                "async_task_spawned" | "async_task_state_update" => {
                    let text = |k: &str| update.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
                    let id = text("asyncTaskId");
                    if id.is_empty() {
                        return Vec::new();
                    }
                    let state = Some(text("state")).filter(|s| !s.is_empty()).unwrap_or_else(|| "running".into());
                    vec![AcpEvent::Task { acp_id, id, name: short(&text("name"), 300), state }]
                }
                "usage_update" => {
                    let used = update.get("used").and_then(Value::as_u64).unwrap_or(0);
                    let size = update.get("size").and_then(Value::as_u64).unwrap_or(0);
                    if size > 0 { vec![AcpEvent::UsageUpdate { acp_id, used, size }] } else { Vec::new() }
                }
                // The agent's own word on its options (after a choice, or a change of its own).
                "config_option_update" => {
                    let opts = update.get("configOptions");
                    let mut out: Vec<AcpEvent> = model_config_option(opts)
                        .and_then(|(_, _, current)| current)
                        .map(|model| AcpEvent::ModelChanged { acp_id, model })
                        .into_iter()
                        .collect();
                    // The options come whole: a model without an effort beside it has no levels.
                    if let Some(e) = effort_config_option(opts).or_else(|| (!out.is_empty()).then(AcpEffort::default)) {
                        out.push(AcpEvent::EffortChanged { acp_id, levels: e.levels, current: e.current });
                    }
                    // Without the mode among them (an agent with `modes` apart) the ones had stay.
                    if let Some(options) = other_options(update).filter(|o| !o.is_empty()) {
                        out.push(AcpEvent::Options { acp_id, options });
                    }
                    out
                }
                "current_mode_update" => {
                    let mode = update.get("currentModeId").or_else(|| update.get("modeId")).and_then(Value::as_str);
                    mode.map(|m| AcpEvent::OptionChanged { acp_id, id: String::new(), value: m.to_string() })
                        .into_iter()
                        .collect()
                }
                "available_commands_update" => vec![AcpEvent::Commands { acp_id, commands: parse_commands(update) }],
                "user_message_chunk" => {
                    let text = extract_text_content(update);
                    if text.is_empty() { Vec::new() } else { vec![AcpEvent::UserMessageChunk { acp_id, text }] }
                }
                "agent_message_chunk" | "message_chunk" => {
                    let text = extract_text_content(update);
                    if text.is_empty() { Vec::new() } else { vec![AcpEvent::MessageChunk { acp_id, text }] }
                }
                "agent_thought_chunk" | "thought_chunk" => {
                    let text = extract_text_content(update);
                    if text.is_empty() { Vec::new() } else { vec![AcpEvent::ThoughtChunk { acp_id, text }] }
                }
                "tool_call" | "tool_call_update" => {
                    let mut events = Vec::new();
                    let raw_status = update.get("status").and_then(Value::as_str).unwrap_or("");
                    let tc_id = update
                        .get("toolCallId")
                        .or_else(|| update.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("q")
                        .to_string();
                    let is_terminal_status = matches!(raw_status, "completed" | "failed" | "cancelled" | "canceled");
                    if !is_terminal_status {
                        let questions = extract_ask_questions(update);
                        if !questions.is_empty() {
                            events.push(AcpEvent::Question { acp_id, request_id: tc_id.clone(), questions });
                        }
                    }
                    let tool_call_id = update
                        .get("toolCallId")
                        .or_else(|| update.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_string();
                    let text =
                        |k: &str| update.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_string);
                    let title = text("title").or_else(|| text("name"));
                    let kind_of = text("kind");
                    let status = text("status");
                    let output = extract_tool_output(update);
                    let locations = update
                        .get("locations")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|l| {
                                    let path = l.get("path")?.as_str()?;
                                    Some(match l.get("line").and_then(Value::as_u64) {
                                        Some(n) => format!("{path}:{n}"),
                                        None => path.to_string(),
                                    })
                                })
                                .take(20)
                                .collect()
                        })
                        .unwrap_or_default();
                    events.push(AcpEvent::ToolCall {
                        acp_id,
                        tool_call_id,
                        title,
                        kind: kind_of,
                        status,
                        output,
                        locations,
                    });
                    events
                }
                "plan" => {
                    let entries = update
                        .get("entries")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|e| {
                                    let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                                    let content = s("content");
                                    (!content.is_empty()).then(|| PlanEntry {
                                        content,
                                        status: s("status"),
                                        priority: s("priority"),
                                    })
                                })
                                .take(100)
                                .collect()
                        })
                        .unwrap_or_default();
                    vec![AcpEvent::Plan { acp_id, entries }]
                }
                _ => Vec::new(),
            }
        }
        "session/request_permission" => {
            let req_id = json_id_to_string(msg.get("id"));
            let tool = params.get("toolCall").unwrap_or(&Value::Null);
            let title = tool
                .get("title")
                .or_else(|| params.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("Permission requested")
                .to_string();
            let description = tool
                .get("rawInput")
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .or_else(|| params.get("description").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            let mut options = Vec::new();
            if let Some(arr) = params.get("options").and_then(Value::as_array) {
                for opt in arr {
                    let option_id =
                        opt.get("optionId").or_else(|| opt.get("id")).and_then(Value::as_str).unwrap_or("").to_string();
                    let name = opt
                        .get("name")
                        .or_else(|| opt.get("label"))
                        .and_then(Value::as_str)
                        .unwrap_or(&option_id)
                        .to_string();
                    let kind = opt.get("kind").and_then(Value::as_str).unwrap_or("allow_once").to_string();
                    if !option_id.is_empty() {
                        options.push(AcpPermissionOption { option_id, name, kind });
                    }
                }
            }
            if options.is_empty() {
                options.push(AcpPermissionOption {
                    option_id: "allow_once".into(),
                    name: "Allow".into(),
                    kind: "allow_once".into(),
                });
                options.push(AcpPermissionOption {
                    option_id: "reject_once".into(),
                    name: "Deny".into(),
                    kind: "reject_once".into(),
                });
            }
            vec![AcpEvent::PermissionRequest { acp_id, request_id: req_id, title, description, options }]
        }
        _ => Vec::new(),
    }
}

fn json_id_to_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => "0".to_string(),
    }
}

fn parse_request_id(raw: &str) -> Value {
    if let Ok(n) = raw.parse::<i64>() { Value::Number(n.into()) } else { Value::String(raw.to_string()) }
}

/// A file or page the agent gives as a link of its own (`resource_link`), as Markdown.
fn resource_link(block: &Value) -> Option<String> {
    let uri = block.get("uri").and_then(Value::as_str)?;
    if block.get("type").and_then(Value::as_str) != Some("resource_link") || uri.contains(['<', '>', '\n']) {
        return None;
    }
    let name = block.get("title").or_else(|| block.get("name")).and_then(Value::as_str).unwrap_or(uri);
    Some(format!("[{}](<{uri}>)", name.replace(['[', ']', '\n'], " ")))
}

fn extract_text_content(update: &Value) -> String {
    if let Some(s) = update.get("text").and_then(Value::as_str) {
        return s.to_string();
    }
    if let Some(c) = update.get("content") {
        if let Some(s) = c.get("text").and_then(Value::as_str) {
            return s.to_string();
        }
        if let Some(link) = resource_link(c) {
            return link;
        }
        if let Some(arr) = c.as_array() {
            let mut out = String::new();
            for item in arr {
                if let Some(s) = item.get("text").and_then(Value::as_str) {
                    out.push_str(s);
                } else if let Some(s) = item.get("content").and_then(|x| x.get("text")).and_then(Value::as_str) {
                    out.push_str(s);
                } else if let Some(link) = item.get("content").and_then(resource_link).or_else(|| resource_link(item)) {
                    out.push_str(&link);
                }
            }
            return out;
        }
    }
    String::new()
}

/// A tool call's output for the chat: its text, the edits it made as short diffs, else `rawOutput`.
fn extract_tool_output(update: &Value) -> String {
    let mut txt = extract_text_content(update);
    for d in update.get("content").and_then(Value::as_array).into_iter().flatten() {
        if d.get("type").and_then(Value::as_str) == Some("diff") {
            let path = d.get("path").and_then(Value::as_str).unwrap_or("");
            let old = d.get("oldText").and_then(Value::as_str).unwrap_or("");
            let new = d.get("newText").and_then(Value::as_str).unwrap_or("");
            if !txt.is_empty() {
                txt.push('\n');
            }
            txt.push_str(&short_diff(path, old, new));
        }
    }
    if !txt.is_empty() {
        return txt;
    }
    if let Some(raw) = update.get("rawOutput") {
        return match raw {
            Value::String(s) => s.clone(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
    }
    String::new()
}

/// The changed middle of a file as `-`/`+` lines (the same start and end left out), at most 400 lines.
fn short_diff(path: &str, old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let mut out = format!("--- {path}\n+++ {path}\n@@ line {} @@", head + 1);
    let lines = a[head..a.len() - tail]
        .iter()
        .map(|l| format!("-{l}"))
        .chain(b[head..b.len() - tail].iter().map(|l| format!("+{l}")));
    for (i, l) in lines.enumerate() {
        if i == 400 {
            out.push_str("\n…");
            break;
        }
        out.push('\n');
        out.push_str(&l);
    }
    out
}

type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// Live bidirectional ACP session running over an SSH `exec` stdio channel.
/// Agents run apart from the connection (2026-12-13): a dropped connection (a network change, a
/// phone asleep) used to end the agent with it and cut its turn short («Request interrupted by
/// user»). Each agent has a private folder on the host: `in` (a pipe the agent reads), `out` (all
/// it writes, kept), `err`, `pid`, and `seen` (touched while a client is attached).
pub(crate) const KEEP_ROOT: &str = "$HOME/.cache/omnimea/acp";
/// An agent stops when for this long no client was attached and it wrote nothing (minutes): one
/// left by a closed or crashed app does not run on for ever, one at work is not cut short.
const IDLE_MINUTES: u32 = 60;
/// Exit status of the relay when the agent is gone (ended, stopped, or never started).
const GONE: u32 = 3;
/// Told on the relay's stderr once it is joined to the agent.
const ATTACHED: &str = "omnimea-acp-attached";

/// The detached agent (`$1` is its folder): records its pid, starts its watchdog, then becomes
/// `prelude`'s agent, reading the pipe and writing the files. Holding the pipe open for writing
/// itself, it never sees an end of input when a client goes.
fn agent_script(prelude: &str) -> String {
    format!(
        r#"d="$1"
p=$$
echo $p > "$d/pid"
# `omnimea-acp` (other agents read and write the conversations) and which one is this agent's.
export PATH="$HOME/.cache/omnimea/bin:$PATH" OMNIMEA_ACP_SELF="${{d##*/}}"
(while sleep 60; do
  kill -0 $p 2>/dev/null || break
  [ -n "$(find "$d/seen" "$d/out" -mmin -{IDLE_MINUTES} 2>/dev/null)" ] || {{ kill $p 2>/dev/null; break; }}
done
sleep 600
rm -rf "$d") </dev/null >/dev/null 2>&1 &
exec 3<>"$d/in"
exec <&3 3<&- >>"$d/out" 2>>"$d/err"
{prelude}"#
    )
}

/// `omnimea-acp` (`omnimea-acp.py`): the host's agents read and write these conversations with it.
const OMNIMEA_ACP_TOOL: &str = include_str!("omnimea-acp.py");

/// Make the agent's folder, start the agent in a session of its own (it outlives this
/// connection), then join this connection to it.
fn start_script(keep: &str, agent: &str, token: &str) -> String {
    format!(
        r#"umask 077
d="{KEEP_ROOT}/{keep}"
mkdir -p "{KEEP_ROOT}" && mkdir "$d" && mkfifo "$d/in" && : > "$d/out" && : > "$d/seen" || {{ echo "cannot make $d" >&2; exit {GONE}; }}
b="$HOME/.cache/omnimea/bin"
mkdir -p "$b" && printf '%s' {tool} > "$b/.omnimea-acp.$$" && chmod 755 "$b/.omnimea-acp.$$" && mv -f "$b/.omnimea-acp.$$" "$b/omnimea-acp"
if command -v setsid >/dev/null 2>&1; then s=setsid; else s=nohup; fi
$s sh -c {agent} omnimea-acp "$d" </dev/null >/dev/null 2>&1 &
i=0
while [ ! -s "$d/pid" ] && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done
{relay}"#,
        agent = quote(agent),
        tool = quote(OMNIMEA_ACP_TOOL),
        relay = relay_script(keep, 0, token)
    )
}

/// Join this connection to the agent: its output from byte `offset` on (what was read before is
/// not sent again) to stdout, stdin to its pipe (through fd 4: a command started with `&` has its
/// stdin replaced by /dev/null before its own redirections). Ends when either side goes; exits `GONE`, with
/// the agent's last words on stderr, when the agent did.
/// Any number of devices are joined at once, each with its own relay. A relay
/// is noted in `c/<token>` (its pid): a newer one of the same token (back after a lost connection)
/// replaces it, and it ends. Lines go into the pipe one whole line at a time (a lock: two devices'
/// long lines would mix). Prompts, model choices and answers to the agent's requests are noted in
/// `out` too (`{"by":token,"said":line}`), before the agent reads them: the other devices, and one
/// that joins later, see both sides of the conversation.
fn relay_script(keep: &str, offset: u64, token: &str) -> String {
    format!(
        r#"d="{KEEP_ROOT}/{keep}"
[ -p "$d/in" ] && [ -s "$d/pid" ] || {{ echo "the agent is no longer running" >&2; exit {GONE}; }}
p=$(cat "$d/pid")
mkdir -p "$d/c" && echo $$ > "$d/c/{token}" || exit {GONE}
touch "$d/seen"
echo {ATTACHED} >&2
if command -v flock >/dev/null 2>&1; then k=1; else k=; fi
exec 4<&0
tail -c +{from} -f "$d/out" </dev/null & t=$!
while IFS= read -r l; do
  if [ -n "$k" ]; then flock 5; else n=0; until mkdir "$d/w" 2>/dev/null || [ $n -ge 50 ]; do n=$((n+1)); sleep 0.1; done; fi
  case "$l" in
    *'"method":"session/prompt"'*|*'"method":"session/set_model"'*|*'"method":"session/set_config_option"'*|*'"method":"session/set_mode"'*|*'"method":"_session/steering"'*) printf '{{"by":"%s","said":%s}}\n' {token} "$l" >>"$d/out";;
    *'"method":'*) ;;
    *'"result":'*) printf '{{"by":"%s","said":%s}}\n' {token} "$l" >>"$d/out";;
  esac
  printf '%s\n' "$l"
  if [ -n "$k" ]; then flock -u 5; else rmdir "$d/w" 2>/dev/null; fi
done <&4 >"$d/in" 5>>"$d/lock" 4<&- & c=$!
exec 4<&-
i=0
while kill -0 $p 2>/dev/null && kill -0 $t 2>/dev/null && kill -0 $c 2>/dev/null; do
  [ "$(cat "$d/c/{token}" 2>/dev/null)" = $$ ] || {{ kill $t $c 2>/dev/null; exit 0; }}
  i=$((i+1)); [ $((i % 30)) -eq 0 ] && touch "$d/seen"
  sleep 1
done
[ "$(cat "$d/c/{token}" 2>/dev/null)" = $$ ] && rm -f "$d/c/{token}"
if kill -0 $p 2>/dev/null; then kill $t $c 2>/dev/null; exit 0; fi
sleep 1
kill $t $c 2>/dev/null
tail -n 3 "$d/err" >&2
exit {GONE}"#,
        from = offset + 1
    )
}

/// This device leaves the agent (its relay ends); the agent is ended too when no other device is
/// joined to it.
fn leave_script(keep: &str, token: &str) -> String {
    format!(
        r#"d="{KEEP_ROOT}/{keep}"
rm -f "$d/c/{token}"
for f in "$d"/c/*; do [ -f "$f" ] && kill -0 "$(cat "$f")" 2>/dev/null && exit 0; done
{stop}"#,
        stop = stop_script(keep)
    )
}

/// End the agent (its process group when it has one) and remove its folder.
fn stop_script(keep: &str) -> String {
    format!(
        r#"d="{KEEP_ROOT}/{keep}"
if [ -s "$d/pid" ]; then p=$(cat "$d/pid"); kill -- -$p 2>/dev/null || kill $p 2>/dev/null; fi
rm -rf "$d""#
    )
}

/// A random folder name for a new agent (also a relay's token).
fn new_keep() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("OS random generator unavailable");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A folder name as `new_keep` makes them: nothing else reaches a script.
pub(crate) fn is_keep(keep: &str) -> bool {
    keep.len() == 32 && keep.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The first request id of a handle: each device's ids apart, so that an answer to another
/// device's request (all clients read the same output) is never taken for one's own. Below 2^53:
/// the agents are JavaScript.
fn first_id() -> u64 {
    let mut b = [0u8; 4];
    getrandom::fill(&mut b).expect("OS random generator unavailable");
    1 + u64::from(u32::from_le_bytes(b)) * 1_000_000
}

/// Write what another device needs to join the agent (`KeepMeta`) beside it.
fn meta_script(keep: &str, meta: &KeepMeta) -> String {
    let json = serde_json::to_string(meta).unwrap_or_default();
    format!("umask 077; printf '%s\\n' {} > \"{KEEP_ROOT}/{keep}/meta\"", quote(&json))
}

/// The pictures of one message together, in base64: the line goes through the host's shell and
/// stays in the agent's output.
const MAX_IMAGES_BASE64: usize = 12 << 20;

/// This build, as agents and other devices see it: the version and the build's commit and date.
pub const CLIENT_VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+", env!("OMNIMEA_BUILD"));

/// A Claude agent resuming `session_id` that an older Omnimea (before 2026-12-13) started straight
/// on its connection, not under `KEEP_ROOT`: this one can neither see nor join it, and a second
/// agent on the conversation would work beside it (seen 2026-12-16/17). Its pid and the address
/// it was started from (`SSH_CLIENT`), to tell which device it is.
pub async fn direct_agents(session: &Session, session_id: &str) -> Result<Vec<(u32, String)>, Error> {
    if session_id.is_empty() || !session_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Ok(Vec::new());
    }
    // The CLI is the adapter's child; an adapter run under KEEP_ROOT reads its folder's pipe.
    let script = format!(
        r#"r=--resume= i={session_id}
ps -eo pid=,ppid=,args= 2>/dev/null | while read -r p pp a; do
  case "$a" in *"$r$i"*) ;; *) continue;; esac
  case "$(readlink "/proc/$pp/fd/0" 2>/dev/null)" in */in) continue;; esac
  ip=$(tr '\0' '\n' < "/proc/$pp/environ" 2>/dev/null | sed -n 's/^SSH_CLIENT=\([^ ]*\).*/\1/p')
  echo "$p ${{ip:-?}}"
done"#
    );
    let mut out = Vec::new();
    session
        .exec(&sh(&script), |stderr, d| {
            if !stderr && out.len() < 1 << 14 {
                out.extend_from_slice(d)
            }
        })
        .await?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|l| {
            let (p, ip) = l.trim().split_once(' ')?;
            Some((p.parse().ok()?, ip.to_string()))
        })
        .collect())
}

/// The agents running on the host apart from a connection, with what their starters wrote.
pub async fn list_running(session: &Session) -> Result<Vec<RunningAcp>, Error> {
    let script = format!(
        r#"for d in "{KEEP_ROOT}"/*/; do
  [ -s "$d/pid" ] && [ -s "$d/meta" ] || continue
  kill -0 "$(cat "$d/pid")" 2>/dev/null || continue
  printf '%s\t' "$(basename "$d")"
  head -c 65536 "$d/meta" | tr -d '\n'
  echo
done"#
    );
    let mut out = Vec::new();
    session
        .exec(&sh(&script), |stderr, data| {
            if !stderr && out.len() < 1 << 20 {
                out.extend_from_slice(data);
            }
        })
        .await?;
    Ok(parse_running(&String::from_utf8_lossy(&out)))
}

fn parse_running(text: &str) -> Vec<RunningAcp> {
    text.lines()
        .filter_map(|line| {
            let (keep, meta) = line.split_once('\t')?;
            let keep = keep.trim();
            let meta = serde_json::from_str::<KeepMeta>(meta).ok()?;
            is_keep(keep).then(|| RunningAcp { keep: keep.into(), meta })
        })
        .collect()
}

/// The end of the agent's stderr, as the reason it ended.
fn last_words(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.trim().lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return "ACP process exited".into();
    }
    lines[lines.len().saturating_sub(3)..].join(" | ")
}

type Attach = (Arc<Session>, oneshot::Sender<Result<(), String>>);

pub struct AcpHandle {
    pub acp_id: u64,
    pub session_id: String,
    pub agent: AgentKind,
    pub label: String,
    pub cwd: String,
    pub models: Vec<ModelOption>,
    pub current_model: Option<String>,
    /// The config option the model is chosen with (`extract_models_from_session_result`).
    model_config: Option<String>,
    /// The effort levels as the session opened (`effort_config_option`).
    pub effort: AcpEffort,
    /// The effort option's id, as the agent last told it: the model the session opened on may
    /// have had no levels (OpenCode's default one).
    effort_config: std::sync::Mutex<String>,
    /// The options beside them as the session opened (`other_options`).
    pub options: Vec<AcpOption>,
    pub features: AcpFeatures,
    /// The agent takes messages into its running turn (`steer`).
    can_steer: bool,
    /// The agent does not know `quota/status`: not asked again.
    no_quota: AtomicBool,
    write_tx: mpsc::UnboundedSender<String>,
    pending: PendingMap,
    next_id: AtomicU64,
    task: tokio::task::JoinHandle<()>,
    /// The agent's folder under `KEEP_ROOT` on the host.
    keep: String,
    /// This handle's relay token (`relay_script`).
    token: String,
    attach_tx: mpsc::UnboundedSender<Attach>,
}

enum Step {
    /// The connection went (or another took its place); the agent goes on.
    Lost,
    /// The agent is gone, for this reason.
    Gone(String),
    /// The handle was closed.
    Done,
}

/// Reads the agent's output on whichever connection it is joined to, and writes to it.
struct Pump {
    acp_id: u64,
    pending: PendingMap,
    on_event: Arc<dyn Fn(AcpEvent) + Send + Sync>,
    keep: String,
    /// This handle's token (see `relay_script`): its own notes are not news to it.
    token: String,
    /// Bytes of the agent's output read as whole lines: a new connection resumes there.
    offset: u64,
    /// A line the lost connection did not take: sent first on the next one.
    unsent: Option<Vec<u8>>,
    /// A joined agent (`AcpHandle::join`): its `Ready`, told once its output so far is read
    /// (the history comes first, as with `session/load`).
    ready_at: Option<(u64, AcpEvent)>,
    /// While a joined agent's past output is read: its last request to the client (a permission)
    /// with nothing said after it — the one it may still wait on; older ones were answered.
    held: Option<Vec<u8>>,
    /// Prompts (any device's) with no end of their turn yet, by request id: the agent is at work
    /// while there is one (told after a join; a checkpoint only when there is none).
    open_turns: Vec<String>,
}

impl Pump {
    async fn run(
        mut self,
        first: russh::Channel<client::Msg>,
        mut write_rx: mpsc::UnboundedReceiver<String>,
        mut attach_rx: mpsc::UnboundedReceiver<Attach>,
    ) {
        let mut ch = Some(first);
        self.ready_if_read().await;
        loop {
            let step = match ch.take() {
                Some(c) => self.link(c, &mut write_rx, &mut attach_rx, &mut ch).await,
                None => {
                    // Requests already sent stay pending: their answers are in the agent's output.
                    (self.on_event)(AcpEvent::Detached { acp_id: self.acp_id });
                    match attach_rx.recv().await {
                        Some(a) => {
                            ch = self.open(a).await;
                            continue;
                        }
                        None => Step::Done,
                    }
                }
            };
            match step {
                Step::Lost => {}
                Step::Gone(reason) => {
                    for (_, tx) in self.pending.lock().await.drain() {
                        let _ = tx.send(Err(reason.clone()));
                    }
                    (self.on_event)(AcpEvent::Closed { acp_id: self.acp_id, reason });
                    return;
                }
                Step::Done => return,
            }
        }
    }

    /// A relay over the given connection from where reading stopped; the caller learns whether
    /// it started.
    async fn open(&self, (session, done): Attach) -> Option<russh::Channel<client::Msg>> {
        match session.exec_channel(&sh(&relay_script(&self.keep, self.offset, &self.token))).await {
            Ok(c) => {
                let _ = done.send(Ok(()));
                Some(c)
            }
            Err(e) => {
                let _ = done.send(Err(e.to_string()));
                None
            }
        }
    }

    async fn link(
        &mut self,
        c: russh::Channel<client::Msg>,
        write_rx: &mut mpsc::UnboundedReceiver<String>,
        attach_rx: &mut mpsc::UnboundedReceiver<Attach>,
        next: &mut Option<russh::Channel<client::Msg>>,
    ) -> Step {
        let (mut rd, wr) = c.split();
        let mut line_buf = Vec::<u8>::new();
        let mut stderr_buf = String::new();
        let mut status = None;
        if let Some(b) = self.unsent.take()
            && wr.data(&b[..]).await.is_err()
        {
            self.unsent = Some(b);
            return Step::Lost;
        }
        loop {
            tokio::select! {
                line = write_rx.recv() => {
                    let Some(line) = line else {
                        let _ = wr.eof().await;
                        return Step::Done;
                    };
                    let mut b = line.into_bytes();
                    if !b.ends_with(b"\n") {
                        b.push(b'\n');
                    }
                    if wr.data(&b[..]).await.is_err() {
                        self.unsent = Some(b);
                        return Step::Lost;
                    }
                }
                a = attach_rx.recv() => {
                    let Some(a) = a else { return Step::Done };
                    // A new connection while this one still looks alive: it is the one that hangs.
                    if let Some(c) = self.open(a).await {
                        *next = Some(c);
                        return Step::Lost;
                    }
                }
                msg = rd.wait() => match msg {
                    Some(ChannelMsg::Data { data }) => {
                        line_buf.extend_from_slice(&data);
                        while let Some(pos) = line_buf.iter().position(|&b| b == b'\n') {
                            let raw: Vec<u8> = line_buf.drain(..=pos).collect();
                            self.offset += raw.len() as u64;
                            if self.ready_at.is_some() {
                                self.replayed(raw).await;
                            } else {
                                self.dispatch(&raw).await;
                            }
                            self.ready_if_read().await;
                        }
                    }
                    Some(ChannelMsg::ExtendedData { data, ext: 1 }) => {
                        let text = String::from_utf8_lossy(&data);
                        if text.contains(ATTACHED) {
                            (self.on_event)(AcpEvent::Attached { acp_id: self.acp_id });
                        }
                        if stderr_buf.len() < 4096 {
                            stderr_buf.push_str(&text.replace(ATTACHED, ""));
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => status = Some(exit_status),
                    Some(ChannelMsg::Close) | None => {
                        return match status {
                            Some(GONE) => Step::Gone(last_words(&stderr_buf)),
                            _ => Step::Lost,
                        };
                    }
                    Some(_) => {}
                }
            }
        }
    }

    /// A joined agent's `Ready` once its output up to the join is read, then the turn it is at
    /// work on and the request it may still wait on.
    async fn ready_if_read(&mut self) {
        if self.ready_at.as_ref().is_some_and(|(n, _)| self.offset >= *n)
            && let Some((_, ev)) = self.ready_at.take()
        {
            (self.on_event)(ev);
            if self.open_turns.is_empty() {
                (self.on_event)(AcpEvent::Checkpoint { acp_id: self.acp_id, offset: self.offset });
            } else {
                (self.on_event)(AcpEvent::TurnStarted { acp_id: self.acp_id });
            }
            if let Some(raw) = self.held.take() {
                self.dispatch(&raw).await;
            }
        }
    }

    /// A turn ended (its prompt's answer): with none left open, a checkpoint (not while a joined
    /// agent's past is read: `ready_if_read` tells it at the end).
    fn turn_closed(&mut self, id: &Value) {
        let id = json_id_to_string(Some(id));
        self.open_turns.retain(|t| *t != id);
        if self.open_turns.is_empty() && self.ready_at.is_none() {
            (self.on_event)(AcpEvent::Checkpoint { acp_id: self.acp_id, offset: self.offset });
        }
    }

    /// A line of a joined agent's past output: requests to the client wait (`held`).
    async fn replayed(&mut self, raw: Vec<u8>) {
        let request = serde_json::from_slice::<Value>(&raw)
            .ok()
            .is_some_and(|v| v.get("method").is_some() && v.get("id").is_some());
        if request {
            self.held = Some(raw);
        } else {
            if raw.iter().any(|b| !b.is_ascii_whitespace()) {
                self.held = None;
            }
            self.dispatch(&raw).await;
        }
    }

    /// One line of the agent's output: an answer to a request, a device's note, or events.
    async fn dispatch(&mut self, raw: &[u8]) {
        let line = String::from_utf8_lossy(raw);
        let line = line.trim();
        if !line.starts_with('{') {
            return;
        }
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if val.get("method").is_none()
            && let Some(id) = val.get("id").and_then(Value::as_u64)
        {
            let ends_turn = self.open_turns.contains(&id.to_string());
            if let Some(tx) = self.pending.lock().await.remove(&id) {
                let _ = tx.send(match val.get("error") {
                    Some(err) => Err(rpc_error_text(err)),
                    None => Ok(val.get("result").cloned().unwrap_or(Value::Null)),
                });
            } else if let Some(reason) = val.pointer("/result/stopReason").and_then(Value::as_str) {
                // The end of a turn another device (a wake-up, `omnimea-acp`) asked for.
                (self.on_event)(AcpEvent::OtherTurnDone { acp_id: self.acp_id, stop_reason: reason.to_string() });
            } else if ends_turn && let Some(err) = val.get("error") {
                // Such a turn that failed (a usage limit): it ended too, with its reason.
                (self.on_event)(AcpEvent::Error { acp_id: self.acp_id, message: rpc_error_text(err) });
                (self.on_event)(AcpEvent::OtherTurnDone { acp_id: self.acp_id, stop_reason: "error".into() });
            }
            if ends_turn {
                self.turn_closed(&val["id"]);
            }
            return;
        }
        if let Some(said) = val.get("said") {
            if said.get("method").and_then(Value::as_str) == Some("session/prompt")
                && let Some(id) = said.get("id")
            {
                self.open_turns.push(json_id_to_string(Some(id)));
            }
            // Noted by a relay (see `relay_script`): this device's own are known here already.
            if val.get("by").and_then(Value::as_str) != Some(self.token.as_str()) {
                for ev in self.noted(said) {
                    (self.on_event)(ev);
                }
            }
            return;
        }
        for ev in parse_acp_incoming(self.acp_id, &val) {
            (self.on_event)(ev);
        }
    }

    /// What another device sent the agent (a relay's note): its prompt, its model choice, its
    /// answer to a request.
    fn noted(&mut self, said: &Value) -> Vec<AcpEvent> {
        let acp_id = self.acp_id;
        let replaying = self.ready_at.is_some();
        match said.get("method").and_then(Value::as_str) {
            Some("session/prompt") => {
                let text = prompt_text(said);
                let mut out = Vec::new();
                if !text.is_empty() {
                    out.push(AcpEvent::UserMessageChunk { acp_id, text });
                }
                // While the past is read, the turn is told once it is known to be still at work.
                if !replaying {
                    out.push(AcpEvent::TurnStarted { acp_id });
                }
                out
            }
            // The effort option's ids (`effort_config_option`): the relay does not know which one
            // the agent has, and no agent names another option so.
            Some("session/set_config_option")
                if matches!(
                    said.pointer("/params/configId").and_then(Value::as_str),
                    Some("effort" | "thought_level" | "reasoning_effort")
                ) =>
            {
                let Some(level) = said.pointer("/params/value").and_then(Value::as_str) else { return Vec::new() };
                if let Some((_, AcpEvent::Ready { effort, .. })) = &mut self.ready_at {
                    effort.current = Some(level.to_string());
                }
                vec![AcpEvent::EffortChanged { acp_id, levels: Vec::new(), current: Some(level.to_string()) }]
            }
            // Taken into the turn under way: no turn of its own.
            Some("_session/steering") => {
                let text = prompt_text(said);
                (!text.is_empty()).then_some(AcpEvent::UserMessageChunk { acp_id, text }).into_iter().collect()
            }
            Some("session/set_mode" | "session/set_config_option") if noted_option(acp_id, said).is_some() => {
                noted_option(acp_id, said).into_iter().collect()
            }
            Some(m @ ("session/set_model" | "session/set_config_option")) => {
                let model = if m == "session/set_model" {
                    said.pointer("/params/modelId")
                } else if said.pointer("/params/configId").and_then(Value::as_str) == Some("model") {
                    said.pointer("/params/value")
                } else {
                    None
                };
                let Some(model) = model.and_then(Value::as_str) else { return Vec::new() };
                // A joining device's `Ready` has the model the agent was started with.
                if let Some((_, AcpEvent::Ready { current_model, .. })) = &mut self.ready_at {
                    *current_model = Some(model.to_string());
                }
                vec![AcpEvent::ModelChanged { acp_id, model: model.to_string() }]
            }
            Some(_) => Vec::new(),
            None if said.get("result").is_some() => {
                vec![AcpEvent::Answered { acp_id, request_id: json_id_to_string(said.get("id")) }]
            }
            None => Vec::new(),
        }
    }
}

fn prompt_text(said: &Value) -> String {
    let blocks = said.pointer("/params/prompt").and_then(Value::as_array).into_iter().flatten();
    blocks.filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n")
}

/// A device's choice of an option (a relay's note), where the agent itself does not tell of it.
fn noted_option(acp_id: u64, said: &Value) -> Option<AcpEvent> {
    let text = |k: &str| said.pointer(k).and_then(Value::as_str).map(str::to_string);
    let (id, value) = match said.get("method").and_then(Value::as_str)? {
        "session/set_mode" => (String::new(), text("/params/modeId")?),
        "session/set_config_option" => (text("/params/configId")?, text("/params/value")?),
        _ => return None,
    };
    let other = matches!(id.as_str(), "model" | "effort" | "thought_level" | "reasoning_effort");
    (!other).then_some(AcpEvent::OptionChanged { acp_id, id, value })
}

/// The agent's last word on its commands, options, goal and background tasks in its output (`$d/out`), and the choices
/// made after it: a device that reads on from its checkpoint is past them. Inside a message the
/// quotes are escaped, so a talk about these updates is not taken for one.
const LAST_STATE: &str = r#"grep -aE '"sessionUpdate": ?"available_commands_update"' "$d/out" | tail -n 1 | head -c 600000; grep -aE '"sessionUpdate": ?"(config_option_update|current_mode_update)"|"method":"session/set_(config_option|mode)"' "$d/out" | tail -n 12 | head -c 600000; grep -aE '"sessionUpdate": ?"session_info_update".*"goal":' "$d/out" | tail -n 1 | head -c 20000; grep -aE '"sessionUpdate": ?"async_task_(spawned|state_update)"' "$d/out" | tail -n 60 | head -c 200000"#;

/// A folder as the user writes it (`~`, `~/x`), quoted for the shell.
fn shell_dir(dir: &str) -> String {
    match dir.trim() {
        "~" => "\"$HOME\"".to_string(),
        d => match d.strip_prefix("~/") {
            Some(rest) => format!("\"$HOME/\"{}", quote(rest)),
            None => quote(d),
        },
    }
}

/// `cd {qdir} && pwd` on the host: the folder as an absolute path (`cwd` names it in errors).
async fn absolute_dir(session: &Session, qdir: &str, cwd: &str) -> Result<String, Error> {
    let mut out = Vec::new();
    let status = session
        .exec(&sh(&format!("cd {qdir} && pwd")), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data);
            }
        })
        .await?;
    let dir = String::from_utf8_lossy(&out).trim().to_string();
    if status != Some(0) || !dir.starts_with('/') || dir.contains('\n') {
        return Err(Error::Config(format!("no folder {} on the host", cwd.trim())));
    }
    Ok(dir)
}

impl AcpHandle {
    /// Start an ACP agent on the host (apart from this connection, see `KEEP_ROOT`), run
    /// `initialize`, and open or resume a session.
    pub async fn start(
        session: &Session,
        acp_id: u64,
        agent: AgentKind,
        cwd: &str,
        open: &AcpOpen,
        on_event: Arc<dyn Fn(AcpEvent) + Send + Sync>,
    ) -> Result<Self, Error> {
        validate_dir(cwd)?;
        let (label, agent_cmd) =
            acp_command_for(agent).ok_or_else(|| Error::Config(format!("ACP is not supported for {agent:?}")))?;
        // ACP wants an absolute folder (Codex refuses `~`): asked of the host's shell first.
        let cwd = absolute_dir(session, &shell_dir(cwd), cwd).await?;
        let mut dirs = Vec::new();
        for d in open.dirs.iter().map(|d| d.trim()).filter(|d| !d.is_empty()).take(20) {
            validate_dir(d)?;
            let d = absolute_dir(session, &shell_dir(d), d).await?;
            if d != cwd && !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        let qdir = quote(&cwd);
        let prelude = format!(
            r#"export PATH="$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin:$HOME/.volta/bin:$HOME/.local/share/fnm/aliases/default/bin:/usr/local/bin:$PATH"
for d in "$HOME"/.nvm/versions/node/*/bin; do [ -d "$d" ] && PATH="$d:$PATH"; done
cd {qdir}
{launch}"#,
            launch = exec_line(agent, agent_cmd, open)
        );

        let keep = new_keep();
        let token = new_keep();
        let ch = session.exec_channel(&sh(&start_script(&keep, &agent_script(&prelude), &token))).await?;
        let mut handle = Self::pumped(ch, acp_id, keep, token, 0, None, on_event.clone());
        handle.agent = agent;
        handle.label = label.to_string();
        handle.cwd = cwd.trim().to_string();
        handle.features.dirs = dirs;
        handle.features.sandbox = open.sandbox && agent == AgentKind::Antigravity;
        handle.features.skip_permissions = open.skip_permissions && agent == AgentKind::Antigravity;
        match handle.init(open, &on_event).await {
            Ok(()) => {
                if matches!(agent, AgentKind::Claude | AgentKind::Codex) {
                    let mut out = Vec::new();
                    let ver = format!("head -c 100 \"{KEEP_ROOT}/{}/ver\" 2>/dev/null", handle.keep);
                    let _ = session
                        .exec(&sh(&ver), |e, d| {
                            if !e {
                                out.extend_from_slice(d)
                            }
                        })
                        .await;
                    handle.features.version = String::from_utf8_lossy(&out).trim().to_string();
                }
                on_event(AcpEvent::Features { acp_id, features: handle.features.clone() });
                // For another device to join it (`join`).
                let meta = handle.meta();
                let _ = session.exec(&sh(&meta_script(&handle.keep, &meta)), |_, _| {}).await;
                Ok(handle)
            }
            Err(e) => {
                // Not left running on the host for nobody.
                let _ = tokio::time::timeout(Duration::from_secs(5), handle.stop(session)).await;
                handle.close();
                Err(e)
            }
        }
    }

    /// A handle reading and writing the agent over `ch` (its relay), from the start of its output.
    fn pumped(
        ch: russh::Channel<client::Msg>,
        acp_id: u64,
        keep: String,
        token: String,
        offset: u64,
        ready_at: Option<(u64, AcpEvent)>,
        on_event: Arc<dyn Fn(AcpEvent) + Send + Sync>,
    ) -> Self {
        let (write_tx, write_rx) = mpsc::unbounded_channel::<String>();
        let (attach_tx, attach_rx) = mpsc::unbounded_channel::<Attach>();
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let pump = Pump {
            acp_id,
            pending: pending.clone(),
            on_event,
            keep: keep.clone(),
            token: token.clone(),
            offset,
            unsent: None,
            ready_at,
            held: None,
            open_turns: Vec::new(),
        };
        let task = tokio::spawn(pump.run(ch, write_rx, attach_rx));
        Self {
            acp_id,
            session_id: String::new(),
            agent: AgentKind::Tmux,
            label: String::new(),
            cwd: String::new(),
            models: Vec::new(),
            current_model: None,
            model_config: None,
            effort: AcpEffort::default(),
            effort_config: std::sync::Mutex::default(),
            options: Vec::new(),
            features: AcpFeatures::default(),
            can_steer: false,
            no_quota: AtomicBool::new(false),
            write_tx,
            pending,
            next_id: AtomicU64::new(first_id()),
            task,
            keep,
            token,
            attach_tx,
        }
    }

    /// Join an agent another device started (`list_running`), beside the devices joined to it
    /// already: this one reads what it said from byte `from` of its output — the history first,
    /// then `Ready` — and goes on with it. `from` is 0, or a `Checkpoint` this device kept the
    /// conversation at (beyond the output's end: from the start). No `initialize`: the agent has
    /// its session open.
    pub async fn join(
        session: &Session,
        acp_id: u64,
        keep: &str,
        from: u64,
        on_event: Arc<dyn Fn(AcpEvent) + Send + Sync>,
    ) -> Result<Self, Error> {
        if !is_keep(keep) {
            return Err(Error::Config("not an agent of this host".into()));
        }
        let mut out = Vec::new();
        let status = session
            .exec(
                &sh(&format!(r#"d="{KEEP_ROOT}/{keep}"; [ -s "$d/meta" ] && [ -s "$d/pid" ] && kill -0 "$(cat "$d/pid")" 2>/dev/null && head -c 65536 "$d/meta" | tr -d '\n' && echo && wc -c < "$d/out" && {{ tail -c 4000000 "$d/out" | grep -a '"usage_update"' | tail -n 1 | head -c 4000; }}; {LAST_STATE}"#)),
                |stderr, data| {
                    if !stderr && out.len() < 1 << 21 {
                        out.extend_from_slice(data);
                    }
                },
            )
            .await?;
        let text = String::from_utf8_lossy(&out);
        let mut lines = text.lines();
        let meta =
            (status == Some(0)).then(|| lines.next()).flatten().and_then(|l| serde_json::from_str::<KeepMeta>(l).ok());
        let size = lines.next().and_then(|l| l.trim().parse::<u64>().ok());
        let (Some(meta), Some(size)) = (meta, size) else {
            return Err(Error::Config("the agent is no longer running".into()));
        };
        // The context in use as the agent last told it: a device that reads on from its checkpoint,
        // past that line, had none to show until the next turn.
        // Its options and commands likewise: as it opened, then as it last told them.
        if !meta.options.is_empty() {
            on_event(AcpEvent::Options { acp_id, options: meta.options.clone() });
        }
        if meta.steer {
            on_event(AcpEvent::CanSteer { acp_id });
        }
        on_event(AcpEvent::Features { acp_id, features: meta.features.clone() });
        for line in lines {
            let Ok(l) = serde_json::from_str::<Value>(line) else { continue };
            let evs = match l.get("said") {
                Some(said) => noted_option(acp_id, said).into_iter().collect(),
                None => parse_acp_incoming(acp_id, &l),
            };
            for ev in evs {
                if matches!(
                    ev,
                    AcpEvent::UsageUpdate { .. }
                        | AcpEvent::Options { .. }
                        | AcpEvent::OptionChanged { .. }
                        | AcpEvent::Commands { .. }
                        | AcpEvent::Goal { .. }
                        | AcpEvent::Task { .. }
                ) {
                    on_event(ev);
                }
            }
        }
        let ready = AcpEvent::Ready {
            acp_id,
            session_id: meta.session_id.clone(),
            agent: meta.agent,
            label: meta.label.clone(),
            cwd: meta.cwd.clone(),
            models: meta.models.clone(),
            current_model: meta.current_model.clone(),
            effort: meta.effort.clone(),
        };
        let from = if from > size { 0 } else { from };
        let token = new_keep();
        let ch = session.exec_channel(&sh(&relay_script(keep, from, &token))).await?;
        let mut handle = Self::pumped(ch, acp_id, keep.to_string(), token, from, Some((size, ready)), on_event);
        handle.session_id = meta.session_id;
        handle.agent = meta.agent;
        handle.label = meta.label;
        handle.cwd = meta.cwd;
        handle.models = meta.models;
        handle.current_model = meta.current_model;
        handle.model_config = meta.model_config;
        handle.effort = meta.effort;
        handle.options = meta.options;
        handle.can_steer = meta.steer;
        handle.features = meta.features;
        Ok(handle)
    }

    /// The agent's folder on the host (`RunningAcp::keep`).
    pub fn keep(&self) -> &str {
        &self.keep
    }

    fn meta(&self) -> KeepMeta {
        KeepMeta {
            agent: self.agent,
            label: self.label.clone(),
            cwd: self.cwd.clone(),
            session_id: self.session_id.clone(),
            models: self.models.clone(),
            current_model: self.current_model.clone(),
            model_config: self.model_config.clone(),
            client: Some(CLIENT_VERSION.to_string()),
            effort: self.effort.clone(),
            options: self.options.clone(),
            steer: self.can_steer,
            features: self.features.clone(),
        }
    }

    /// `initialize`, sign-in when needed, and the session (resumed when it can be).
    async fn init(&mut self, how: &AcpOpen, on_event: &Arc<dyn Fn(AcpEvent) + Send + Sync>) -> Result<(), Error> {
        let agent = self.agent;
        let acp_id = self.acp_id;
        let init_res = self
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientInfo": { "name": "omnimea", "version": CLIENT_VERSION },
                    "clientCapabilities": {
                        "fs": { "readTextFile": false, "writeTextFile": false },
                        // The places a conversation can be copied at (`AcpEvent::Cursor`).
                        "session": { "cursors": {} },
                        // Claude's and Codex's adapters tell of background tasks and of the goal
                        // only to a client with this extension of theirs (docs/air-extensions.md).
                        "_meta": { "jetbrains": { "air": { "version": 1, "capabilities": ["asyncTasks"] } } }
                    }
                }),
                15,
            )
            .await?;

        let supports_load = init_res
            .get("agentCapabilities")
            .and_then(|c| c.get("loadSession").or_else(|| c.get("load_session")))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        self.can_steer = ["/_meta/steering/supported", "/agentCapabilities/_meta/steering/supported"]
            .iter()
            .any(|p| init_res.pointer(p).and_then(Value::as_bool) == Some(true));
        let caps = init_res.get("agentCapabilities").unwrap_or(&Value::Null);
        let can = |k: &str| caps.pointer(&format!("/sessionCapabilities/{k}")).is_some_and(|v| !v.is_null());
        self.features.version =
            init_res.pointer("/agentInfo/version").and_then(Value::as_str).unwrap_or("").to_string();
        self.features.fork = can("fork");
        self.features.title = can("title");
        self.features.image = caps.pointer("/promptCapabilities/image").and_then(Value::as_bool) == Some(true);
        if !self.features.dirs.is_empty() && !can("additionalDirectories") {
            return Err(Error::Config(format!("{} works in one folder only: leave the others out", self.label)));
        }
        let auth_methods = auth_method_ids(&init_res);
        let open = || async {
            if let Some(source) = how.fork.as_deref().filter(|s| !s.trim().is_empty()) {
                // OpenCode tells the conversation as it copies it: loaded too, it would come twice.
                let load = supports_load && agent != AgentKind::Opencode;
                self.fork_session(source, how.cursor.as_deref(), load).await
            } else if let Some(prev_id) = how.resume.as_deref().filter(|s| !s.trim().is_empty())
                && supports_load
            {
                let mut params = self.session_params();
                params["sessionId"] = json!(prev_id);
                match self.rpc("session/load", params, 15).await {
                    Ok(r) => Ok((prev_id.to_string(), r)),
                    Err(e) if is_auth_error(&e) => Err(e),
                    Err(_) => self.create_new_session().await,
                }
            } else {
                self.create_new_session().await
            }
        };
        // Antigravity wants `authenticate` even when signed in on the host ("Authentication
        // required"): it gets the sign-in it keeps there, then one more try. Others' methods start
        // a browser login (Codex's `chat-gpt`), which has nowhere to go on a server: the user is
        // told how to sign in on the host instead.
        let (sess_id, sess_res) = match open().await {
            Err(e) if is_auth_error(&e) && agent == AgentKind::Antigravity && !auth_methods.is_empty() => {
                // Not signed in on the host at all: its methods want a browser here or a key set
                // up there, so the user is told how to sign in rather than shown their errors.
                if self.authenticate(&auth_methods).await.is_err() {
                    return Err(Error::Config(login_needed(agent)));
                }
                open().await?
            }
            Err(e) if is_auth_error(&e) => return Err(Error::Config(login_needed(agent))),
            r => r?,
        };
        let (models, current_model, model_config) = extract_models_from_session_result(&sess_res);
        self.session_id = sess_id.clone();
        self.models = models.clone();
        self.current_model = current_model.clone();
        self.model_config = model_config;
        self.effort = effort_config_option(sess_res.get("configOptions")).unwrap_or_default();
        self.options = other_options(&sess_res).unwrap_or_default();
        if !self.options.is_empty() {
            on_event(AcpEvent::Options { acp_id, options: self.options.clone() });
        }
        if self.can_steer {
            on_event(AcpEvent::CanSteer { acp_id });
        }

        on_event(AcpEvent::Ready {
            acp_id,
            session_id: sess_id,
            agent,
            label: self.label.clone(),
            cwd: self.cwd.clone(),
            models,
            current_model,
            effort: self.effort.clone(),
        });

        Ok(())
    }

    /// Join the agent to `session` after its connection went (`Detached`): its output resumes
    /// after the last whole line read, so what it said meanwhile arrives, once.
    pub async fn reattach(&self, session: Arc<Session>) -> Result<(), Error> {
        let (tx, rx) = oneshot::channel();
        self.attach_tx.send((session, tx)).map_err(|_| Error::Config("ACP session closed".into()))?;
        match rx.await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => Err(Error::Config(e)),
            Err(_) => Err(Error::Config("ACP session closed".into())),
        }
    }

    /// End the agent on the host: it would otherwise wait for a client.
    pub async fn stop(&self, session: &Session) {
        let _ = session.exec(&sh(&stop_script(&self.keep)), |_, _| {}).await;
    }

    /// This device's chat is closed: the agent ends too, unless another device is joined to it.
    pub async fn leave(&self, session: &Session) {
        let _ = session.exec(&sh(&leave_script(&self.keep, &self.token)), |_, _| {}).await;
    }

    /// Sign in with the first method that works, those reusing a sign-in kept on the host first.
    async fn authenticate(&self, methods: &[String]) -> Result<(), Error> {
        let mut last = None;
        for id in methods.iter().take(3) {
            match self.rpc("authenticate", json!({ "methodId": id }), 20).await {
                Ok(_) => return Ok(()),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| Error::Config("ACP agent needs a sign-in".into())))
    }

    /// The folders a session is opened with.
    fn session_params(&self) -> Value {
        let mut p = json!({ "cwd": self.cwd, "mcpServers": [] });
        if !self.features.dirs.is_empty() {
            p["additionalDirectories"] = json!(self.features.dirs);
        }
        p
    }

    /// A copy of the session `source` (up to `cursor`) as this agent's session. It is then loaded:
    /// its conversation comes as events, for this device and those that join later, with the copy's
    /// own cursors.
    async fn fork_session(&self, source: &str, cursor: Option<&str>, load: bool) -> Result<(String, Value), Error> {
        if !self.features.fork {
            return Err(Error::Config(format!("{} cannot copy a conversation", self.label)));
        }
        let mut params = self.session_params();
        params["sessionId"] = json!(source);
        if let Some(c) = cursor.filter(|c| !c.is_empty()) {
            params["cursorId"] = json!(c);
        }
        let res = self.rpc("session/fork", params, 60).await?;
        let id = res
            .get("sessionId")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| Error::Config("ACP session/fork returned no sessionId".into()))?;
        if load {
            let mut params = self.session_params();
            params["sessionId"] = json!(id);
            if let Ok(r) = self.rpc("session/load", params, 30).await
                && (r.get("configOptions").is_some() || r.get("modes").is_some())
            {
                return Ok((id, r));
            }
        }
        Ok((id, res))
    }

    async fn create_new_session(&self) -> Result<(String, Value), Error> {
        let res = self.rpc("session/new", self.session_params(), 15).await?;
        let sid = res
            .get("sessionId")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| Error::Config("ACP session/new returned no sessionId".into()))?;
        Ok((sid, res))
    }

    async fn rpc(&self, method: &str, params: Value, timeout_secs: u64) -> Result<Value, Error> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let line = serde_json::to_string(&payload).map_err(|e| Error::Config(e.to_string()))?;
        if self.write_tx.send(line).is_err() {
            self.pending.lock().await.remove(&id);
            return Err(Error::Config("ACP channel closed".into()));
        }
        match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), rx).await {
            Ok(Ok(Ok(val))) => Ok(val),
            Ok(Ok(Err(msg))) => Err(Error::Config(msg)),
            Ok(Err(_)) => Err(Error::Config("ACP channel dropped".into())),
            Err(_) => {
                self.pending.lock().await.remove(&id);
                Err(Error::Config(format!("ACP {method} timed out")))
            }
        }
    }

    /// Switch the model of the session: `session/set_model`, or its config option when the
    /// agent lists models only there (`model_config`).
    /// The effort levels after it, when the agent answers with its options (they are the model's).
    pub async fn set_model(&self, model_id: &str) -> Result<Option<AcpEffort>, Error> {
        let model = model_id.trim();
        let res = match &self.model_config {
            Some(config) => {
                self.rpc(
                    "session/set_config_option",
                    json!({ "sessionId": self.session_id, "configId": config, "value": model }),
                    10,
                )
                .await?
            }
            None => {
                self.rpc("session/set_model", json!({ "sessionId": self.session_id, "modelId": model }), 10).await?
            }
        };
        // Options given without an effort: the new model has no levels (Haiku).
        Ok(res.get("configOptions").map(|o| self.keep_effort_config(effort_config_option(Some(o)).unwrap_or_default())))
    }

    /// Set how hard the model thinks (a level of `effort`): the levels after it, as the agent
    /// answers them.
    pub async fn set_effort(&self, level: &str) -> Result<Option<AcpEffort>, Error> {
        let told = self.effort_config.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let config = [told.as_str(), self.effort.config.as_str()].into_iter().find(|c| !c.is_empty()).unwrap_or(
            // Levels known only from the agent's own update: the ids these agents use.
            match self.agent {
                AgentKind::Codex => "reasoning_effort",
                AgentKind::Antigravity => "thought_level",
                _ => "effort",
            },
        );
        let res = self
            .rpc(
                "session/set_config_option",
                json!({ "sessionId": self.session_id, "configId": config, "value": level.trim() }),
                10,
            )
            .await?;
        Ok(effort_config_option(res.get("configOptions")).map(|e| self.keep_effort_config(e)))
    }

    /// Choose a value of one of the agent's `options` (`id` empty: a mode of `modes`). The options
    /// after it when the agent answers with them (OpenCode tells of the change nowhere else).
    pub async fn set_option(&self, id: &str, value: &str) -> Result<Option<Vec<AcpOption>>, Error> {
        let sid = &self.session_id;
        let res = if id.is_empty() {
            self.rpc("session/set_mode", json!({ "sessionId": sid, "modeId": value }), 15).await?
        } else {
            let params = json!({ "sessionId": sid, "configId": id, "value": value });
            self.rpc("session/set_config_option", params, 15).await?
        };
        Ok(other_options(&res).filter(|o| !o.is_empty()))
    }

    /// Give the agent a message inside its running turn, without stopping it (`_session/steering`:
    /// Claude and Codex adapters). False: it was not taken (no turn runs, or the agent cannot).
    pub async fn steer(&self, text: &str, images: &[AcpImage]) -> Result<bool, Error> {
        if !self.can_steer {
            return Ok(false);
        }
        let params = json!({
            "sessionId": self.session_id,
            "prompt": self.blocks(text, images),
            "_meta": { "steering": { "idleBehavior": "promptRequired" } },
        });
        let res = self.rpc("_session/steering", params, 30).await?;
        Ok(res.get("outcome").and_then(Value::as_str) == Some("injected"))
    }

    /// A message's content: its text, and its pictures when the agent takes them (their paths are in
    /// the text as well).
    fn blocks(&self, text: &str, images: &[AcpImage]) -> Value {
        let mut out = vec![json!({ "type": "text", "text": text })];
        if self.features.image {
            let mut left = MAX_IMAGES_BASE64;
            for i in images {
                let known = matches!(i.mime.as_str(), "image/png" | "image/jpeg" | "image/webp" | "image/gif");
                if known && !i.data.is_empty() && i.data.len() <= left {
                    left -= i.data.len();
                    out.push(json!({ "type": "image", "mimeType": i.mime, "data": i.data }));
                }
            }
        }
        Value::Array(out)
    }

    /// Rename the session.
    pub async fn set_title(&self, title: &str) -> Result<(), Error> {
        let params = json!({ "sessionId": self.session_id, "title": title.trim() });
        self.rpc("session/set_title", params, 15).await.map(|_| ())
    }

    /// Pause or drop the agent's goal, in the middle of its turn too (`action`: pause, clear). It
    /// is set and resumed with the agent's `/goal` command: that starts a turn.
    pub async fn goal(&self, action: &str) -> Result<(), Error> {
        if !matches!(action, "pause" | "clear") {
            return Err(Error::Config("unknown goal action".into()));
        }
        let params = json!({ "sessionId": self.session_id, "action": action });
        self.rpc("_session/goal", params, 20).await.map(|_| ())
    }

    /// Stop a command the agent left in the background (`AcpEvent::Task`).
    pub async fn stop_task(&self, id: &str) -> Result<(), Error> {
        let params = json!({ "sessionId": self.session_id, "asyncTaskId": id });
        self.rpc("_session/async_task/stop", params, 20).await.map(|_| ())
    }

    fn keep_effort_config(&self, e: AcpEffort) -> AcpEffort {
        if !e.config.is_empty() {
            *self.effort_config.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = e.config.clone();
        }
        e
    }

    /// The account's 5-hour and weekly limits as the agent itself knows them (`quota/status`). None
    /// when it does not tell: an agent without the method, or an older adapter.
    pub async fn quota(&self) -> Option<UsageMetrics> {
        if self.no_quota.load(Ordering::Relaxed) {
            return None;
        }
        match self.rpc("quota/status", json!({}), 8).await {
            Ok(v) => parse_acp_quota(&v),
            Err(e) => {
                if e.to_string().to_ascii_lowercase().contains("method not found") {
                    self.no_quota.store(true, Ordering::Relaxed);
                }
                None
            }
        }
    }

    /// Send a user prompt turn (streams chunks via `on_event`, then emits `TurnDone` or `Error`).
    pub async fn send_prompt(
        &self,
        text: &str,
        images: &[AcpImage],
        on_event: Arc<dyn Fn(AcpEvent) + Send + Sync>,
    ) -> Result<(), Error> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "session/prompt",
            "params": {
                "sessionId": self.session_id,
                "prompt": self.blocks(text, images),
            }
        });
        let line = serde_json::to_string(&payload).map_err(|e| Error::Config(e.to_string()))?;
        self.write_tx.send(line).map_err(|_| Error::Config("ACP channel closed".into()))?;
        let acp_id = self.acp_id;
        tokio::spawn(async move {
            match rx.await {
                Ok(Ok(val)) => {
                    let stop_reason = val.get("stopReason").and_then(Value::as_str).unwrap_or("end_turn").to_string();
                    on_event(AcpEvent::TurnDone { acp_id, stop_reason });
                }
                Ok(Err(message)) => on_event(AcpEvent::Error { acp_id, message }),
                Err(_) => on_event(AcpEvent::Error { acp_id, message: "ACP turn interrupted".into() }),
            }
        });
        Ok(())
    }

    /// Cancel an active prompt turn (`session/cancel`).
    pub fn cancel(&self) -> Result<(), Error> {
        let payload = json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": { "sessionId": self.session_id }
        });
        let line = serde_json::to_string(&payload).map_err(|e| Error::Config(e.to_string()))?;
        self.write_tx.send(line).map_err(|_| Error::Config("ACP channel closed".into()))
    }

    /// Reply to an agent-initiated `session/request_permission` request.
    pub fn respond_permission(&self, request_id: &str, option_id: Option<&str>) -> Result<(), Error> {
        let outcome = match option_id {
            Some(opt) if !opt.is_empty() => json!({ "outcome": "selected", "optionId": opt }),
            _ => json!({ "outcome": "cancelled" }),
        };
        let payload = json!({
            "jsonrpc": "2.0",
            "id": parse_request_id(request_id),
            "result": { "outcome": outcome }
        });
        let line = serde_json::to_string(&payload).map_err(|e| Error::Config(e.to_string()))?;
        self.write_tx.send(line).map_err(|_| Error::Config("ACP channel closed".into()))
    }

    pub fn close(self) {
        drop(self.write_tx);
        self.task.abort();
    }
}

pub fn parse_acp_sessions_list(val: &Value, agent: AgentKind, label: &str) -> Vec<AcpSavedSession> {
    let Some(arr) = val.get("sessions").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let session_id =
            item.get("sessionId").or_else(|| item.get("id")).and_then(Value::as_str).unwrap_or("").trim().to_string();
        if session_id.is_empty() {
            continue;
        }
        let cwd = item.get("cwd").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let title = item.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let updated_at = item
            .get("updatedAt")
            .or_else(|| item.get("updated_at"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let dirs = item
            .get("additionalDirectories")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        out.push(AcpSavedSession {
            session_id,
            cwd,
            title,
            updated_at,
            agent,
            label: label.to_string(),
            dirs,
            can_rename: false,
            can_delete: false,
        });
    }
    out
}

/// One request to an agent of its own, ended right after it: `initialize`, then the request `ask`
/// makes of its answer (None: nothing to ask). None too when no answer came in `secs`.
async fn one_shot(
    session: &Session,
    agent: AgentKind,
    cwd: &str,
    secs: u64,
    ask: impl Fn(&Value) -> Option<(&'static str, Value)>,
) -> Result<Option<(Value, Result<Value, String>)>, Error> {
    let dir = if cwd.trim().is_empty() { "~" } else { cwd.trim() };
    validate_dir(dir)?;
    let (_, agent_cmd) =
        acp_command_for(agent).ok_or_else(|| Error::Config(format!("ACP is not supported for {agent:?}")))?;
    let script = format!(
        r#"export PATH="$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin:$HOME/.volta/bin:$HOME/.local/share/fnm/aliases/default/bin:/usr/local/bin:$PATH"
for d in "$HOME"/.nvm/versions/node/*/bin; do [ -d "$d" ] && PATH="$d:$PATH"; done
cd {qdir} 2>/dev/null || true
{launch}"#,
        qdir = shell_dir(dir),
        launch = exec_line(agent, agent_cmd, &AcpOpen::default())
    );
    let line = |id: u64, method: &str, params: Value| {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string() + "\n"
    };

    let mut ch = session.exec_channel(&sh(&script)).await?;
    let init = json!({
        "protocolVersion": 1,
        "clientInfo": { "name": "omnimea", "version": CLIENT_VERSION },
        "clientCapabilities": {}
    });
    ch.data(line(1, "initialize", init).as_bytes()).await.map_err(Error::Ssh)?;

    let mut buf = Vec::<u8>::new();
    let mut greeting = None;
    let mut answer = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    'read: while let Ok(Some(msg)) = tokio::time::timeout_at(deadline, ch.wait()).await {
        match msg {
            ChannelMsg::Data { data } => {
                buf.extend_from_slice(&data);
                while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                    let raw: Vec<u8> = buf.drain(..=pos).collect();
                    let Ok(v) = serde_json::from_slice::<Value>(&raw) else { continue };
                    match v.get("id").and_then(Value::as_u64) {
                        Some(1) if greeting.is_none() && v.get("method").is_none() => {
                            let res = v.get("result").cloned().unwrap_or(Value::Null);
                            let Some((method, params)) = ask(&res) else { break 'read };
                            greeting = Some(res);
                            let _ = ch.data(line(2, method, params).as_bytes()).await;
                        }
                        Some(2) if v.get("method").is_none() => {
                            answer = Some(match v.get("error") {
                                Some(e) => Err(rpc_error_text(e)),
                                None => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                            });
                            break 'read;
                        }
                        _ => {}
                    }
                }
            }
            ChannelMsg::Eof | ChannelMsg::Close => break,
            _ => {}
        }
    }
    let _ = ch.eof().await;
    Ok(greeting.zip(answer))
}

fn session_can(init: &Value, what: &str) -> bool {
    let caps = init.get("agentCapabilities");
    let caps = caps.and_then(|c| c.get("sessionCapabilities").or_else(|| c.get("session_capabilities")));
    caps.and_then(|c| c.get(what)).is_some_and(|v| !v.is_null())
}

/// Query server-side resumable ACP sessions (`initialize` + `session/list`) via a quick one-shot SSH exec channel.
pub async fn list_acp_sessions(session: &Session, agent: AgentKind, cwd: &str) -> Result<Vec<AcpSavedSession>, Error> {
    let dir = cwd.trim();
    let params = if dir.is_empty() || dir == "~" { json!({}) } else { json!({ "cwd": dir }) };
    let answer =
        one_shot(session, agent, cwd, 6, |init| session_can(init, "list").then(|| ("session/list", params.clone())))
            .await?;
    let Some((init, Ok(res))) = answer else { return Ok(Vec::new()) };
    let label = acp_command_for(agent).map_or("", |(label, _)| label);
    let mut out = parse_acp_sessions_list(&res, agent, label);
    for s in &mut out {
        s.can_rename = session_can(&init, "title");
        s.can_delete = session_can(&init, "delete");
    }
    Ok(out)
}

/// Rename (`title`) or delete (None) a session kept on the host that is not open.
pub async fn change_acp_session(
    session: &Session,
    agent: AgentKind,
    session_id: &str,
    title: Option<&str>,
) -> Result<(), Error> {
    let (what, method, params) = match title {
        Some(t) => ("title", "session/set_title", json!({ "sessionId": session_id, "title": t.trim() })),
        None => ("delete", "session/delete", json!({ "sessionId": session_id })),
    };
    let mut tries = 0;
    loop {
        tries += 1;
        let ask = |init: &Value| session_can(init, what).then(|| (method, params.clone()));
        match one_shot(session, agent, "~", 20, ask).await? {
            Some((_, Ok(_))) => return Ok(()),
            // Codex: the process that had it open last (a chat just closed, the change before
            // this one) is still ending.
            Some((_, Err(e))) if tries < 5 && e.contains("active writer") => {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Some((_, Err(e))) => return Err(Error::Config(e)),
            None => return Err(Error::Config("the agent did not answer or cannot do this".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cursors_goal_and_background_tasks_are_read() {
        let update =
            |u: Value| parse_acp_incoming(7, &json!({ "method": "session/update", "params": { "update": u } }));
        let cursor = |caps: Value| {
            update(json!({ "sessionUpdate": "cursor_update", "cursorId": "before:x", "capabilities": caps }))
        };
        assert_eq!(cursor(json!({ "fork": {} })), [AcpEvent::Cursor { acp_id: 7, cursor: "before:x".into() }]);
        assert!(cursor(json!({ "rewind": {} })).is_empty(), "a place of no use here");
        let goal = |g: Value| {
            update(
                json!({ "sessionUpdate": "session_info_update", "_meta": { "jetbrains": { "air": { "goal": g } } } }),
            )
        };
        let want = AcpGoal { objective: "Ship it".into(), status: "active".into() };
        assert_eq!(
            goal(json!({ "objective": "Ship it", "status": "active" })),
            [AcpEvent::Goal { acp_id: 7, goal: Some(want) }]
        );
        assert_eq!(goal(Value::Null), [AcpEvent::Goal { acp_id: 7, goal: None }], "the goal was dropped");
        assert!(update(json!({ "sessionUpdate": "session_info_update" })).is_empty(), "no word on a goal");
        assert_eq!(
            update(json!({ "sessionUpdate": "async_task_spawned", "asyncTaskId": "t1", "name": "sleep 300" })),
            [AcpEvent::Task { acp_id: 7, id: "t1".into(), name: "sleep 300".into(), state: "running".into() }]
        );
        assert_eq!(
            update(json!({ "sessionUpdate": "async_task_state_update", "asyncTaskId": "t1", "state": "stopped" })),
            [AcpEvent::Task { acp_id: 7, id: "t1".into(), name: String::new(), state: "stopped".into() }]
        );
    }

    #[test]
    fn running_agents_are_read_strictly() {
        let k = "0123456789abcdef0123456789abcdef";
        let meta = r#"{"agent":"claude","label":"Claude Code","cwd":"/root/w","session_id":"s1","models":[],"current_model":null}"#;
        let text = format!("{k}\t{meta}\n../etc\t{meta}\nx;rm\t{meta}\n{k}\tnot json\n{k}\n");
        let r = parse_running(&text);
        assert_eq!(r.len(), 1, "bad folder names and metas are left out");
        assert_eq!(r[0].meta.session_id, "s1");
        assert_eq!(r[0].keep, k);
        assert!(is_keep(&new_keep()) && !is_keep("ABCDEF0123456789abcdef0123456789") && !is_keep("abc"));
        assert!(first_id() < 1 << 53);
    }

    /// Two devices' relays writing long lines at once: each reaches the agent whole (without the
    /// lock, lines over the pipe's buffer mix now and then).
    #[cfg(unix)]
    #[test]
    fn two_relays_write_whole_lines() {
        use std::process::{Command, Stdio};
        if Command::new("python3").arg("-V").output().is_err() {
            eprintln!("python3 not found: test skipped");
            return;
        }
        let home = std::env::temp_dir().join(format!("sb-acp-relay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let keep = new_keep();
        let d = home.join(".cache/omnimea/acp").join(&keep);
        std::fs::create_dir_all(&d).unwrap();
        assert!(Command::new("mkfifo").arg(d.join("in")).status().unwrap().success());
        std::fs::write(d.join("out"), "").unwrap();
        // The agent: reads every line and counts those that mix two devices' letters.
        let reader = "import sys\nn = bad = 0\nfor l in sys.stdin:\n    n += 1\n    bad += len(set(l.strip())) != 1\nprint(n, bad)";
        let agent = Command::new("sh")
            .args(["-c", "exec python3 -c \"$1\" < \"$2\"", "sh", reader])
            .arg(d.join("in"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        std::fs::write(d.join("pid"), format!("{}\n", agent.id())).unwrap();
        // Held open as the agent does itself: it reads on when one relay is done before the other.
        let held = std::fs::OpenOptions::new().write(true).open(d.join("in")).unwrap();
        // Fed from here (the lines stay out of the temporary folder, which may be in RAM).
        let relays: Vec<_> = ['a', 'b']
            .into_iter()
            .map(|c| {
                let mut relay = Command::new("sh")
                    .args(["-c", &relay_script(&keep, 0, &new_keep())])
                    .env("HOME", &home)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap();
                let mut stdin = relay.stdin.take().unwrap();
                let feed = std::thread::spawn(move || {
                    use std::io::Write;
                    for _ in 0..40 {
                        stdin.write_all((c.to_string().repeat(300_000) + "\n").as_bytes()).unwrap();
                    }
                });
                (relay, feed)
            })
            .collect();
        for (mut relay, feed) in relays {
            feed.join().unwrap();
            assert_eq!(relay.wait().unwrap().code(), Some(0));
        }
        drop(held);
        let out = agent.wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "80 0", "lines read, lines mixed");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn rpc_errors_keep_the_reason() {
        let e = json!({"code": -32603, "message": "Internal error", "data": {"details": "Unsupported format of modelId: x."}});
        assert_eq!(rpc_error_text(&e), "Internal error: Unsupported format of modelId: x.");
        assert_eq!(rpc_error_text(&json!({"message": "Bad", "data": "why"})), "Bad: why");
        assert_eq!(rpc_error_text(&json!({"message": "Bad", "data": {"other": 1}})), "Bad");
        assert_eq!(rpc_error_text(&json!({})), "ACP error");
    }

    #[test]
    fn codex_prefers_the_users_newer_codex() {
        let line = exec_line(AgentKind::Codex, "codex-acp", &AcpOpen::default());
        assert!(line.contains("export CODEX_PATH") && line.ends_with("exec codex-acp"));
    }

    use super::*;

    #[test]
    fn discovery_needs_a_recent_node_for_npm_agents() {
        let get = |l: &[AcpAgentInfo], k: AgentKind| l.iter().find(|a| a.agent == k).unwrap().clone();
        // No Node.js: the adapters cannot run, native agents can.
        let list = parse_acp_discovery("antigravity\t1\nclaude\t0\ncodex\t0\nnode\t0\n");
        assert!(get(&list, AgentKind::Antigravity).available && !get(&list, AgentKind::Antigravity).needs_node);
        assert!(get(&list, AgentKind::Claude).needs_node && get(&list, AgentKind::Codex).needs_node);
        // Ubuntu's Node 18 with the adapters installed (seen 2026-12-12): not offered, Node asked for.
        let list = parse_acp_discovery("claude\t1\ncodex\t1\nnode\t18\n");
        let c = get(&list, AgentKind::Claude);
        assert!(!c.available && c.needs_node);
        // Node 24: runs.
        let list = parse_acp_discovery("claude\t1\nopencode\t0\nnode\t24\n");
        let c = get(&list, AgentKind::Claude);
        assert!(c.available && !c.needs_node);
        assert!(!get(&list, AgentKind::Opencode).needs_node, "OpenCode is a native binary");
    }

    #[test]
    fn sign_in_methods_reuse_the_hosts_login_first() {
        // Real Antigravity 1.5.29 `initialize` answer (2026-12-11).
        let init = json!({ "authMethods": [
            { "id": "gemini-api-key", "name": "Gemini API key" },
            { "id": "agent-platform", "name": "Gemini Enterprise Agent Platform" },
            { "id": "oauth-personal", "name": "Continue with Google" },
        ]});
        assert_eq!(auth_method_ids(&init), ["oauth-personal", "agent-platform", "gemini-api-key"]);
        assert!(auth_method_ids(&json!({})).is_empty());
        assert!(is_auth_error(&Error::Config("Authentication required".into())));
        assert!(!is_auth_error(&Error::Config("Model is unavailable".into())));
        assert_eq!(login_needed(AgentKind::Codex), "ACP_LOGIN|codex login --device-auth");
        assert_eq!(login_needed(AgentKind::Qwen), "ACP_LOGIN|qwen");
    }

    #[test]
    fn options_and_commands_beside_the_model() {
        // codex-acp as it answers `session/new` (2026-12-23), cut short.
        let res = json!({
            "modes": { "currentModeId": "agent", "availableModes": [{ "id": "agent", "name": "Auto review" }] },
            "configOptions": [
                { "id": "model", "category": "model", "type": "select", "currentValue": "m", "options": [{ "value": "m", "name": "M" }] },
                { "id": "reasoning_effort", "category": "thought_level", "currentValue": "low", "options": [{ "value": "low", "name": "Low" }] },
                { "id": "fast-mode", "name": "Fast mode", "category": "speed", "currentValue": "off", "options": [{ "value": "off", "name": "Off" }, { "value": "on", "name": "On" }] },
                { "id": "mode", "name": "Mode", "category": "mode", "currentValue": "agent", "options": [
                    { "value": "read-only", "name": "Read-only", "description": "Requires approval" }, { "value": "agent", "name": "Auto review" }] },
            ]
        });
        let o = other_options(&res).unwrap();
        assert_eq!(o.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(), ["mode", "fast-mode"], "the mode first, once");
        assert_eq!(
            (o[0].current.as_deref(), o[0].values[0].description.as_str()),
            (Some("agent"), "Requires approval")
        );
        // An agent with modes only: set with `session/set_mode` (no id).
        let old = other_options(&json!({ "modes": res["modes"] })).unwrap();
        assert_eq!((old[0].id.as_str(), old[0].category.as_str(), old[0].values.len()), ("", "mode", 1));
        assert!(other_options(&json!({ "sessionId": "s" })).is_none());

        let upd = |u: Value| parse_acp_incoming(7, &json!({ "method": "session/update", "params": { "update": u } }));
        assert_eq!(
            upd(json!({ "sessionUpdate": "current_mode_update", "currentModeId": "plan" })),
            [AcpEvent::OptionChanged { acp_id: 7, id: String::new(), value: "plan".into() }]
        );
        let long = "ю".repeat(900);
        let evs = upd(json!({ "sessionUpdate": "available_commands_update", "availableCommands": [
            { "name": "compact", "description": "Free up context", "input": { "hint": "<instructions>" } },
            { "name": "$skill", "description": long, "input": null }, { "name": "" }] }));
        let [AcpEvent::Commands { commands, .. }] = &evs[..] else { panic!("{evs:?}") };
        assert_eq!(commands.len(), 2);
        assert_eq!(commands[0].hint, "<instructions>");
        assert_eq!(commands[1].description.chars().count(), 201);
    }

    #[test]
    fn claude_effort_is_read_beside_its_model() {
        // As claude-agent-acp 0.117 sends them (`session-config-options.js`, `session-effort.js`).
        let opts = json!([
            { "id": "model", "category": "model", "type": "select", "currentValue": "opus",
              "options": [{ "value": "opus", "name": "Opus 5.5" }, { "value": "haiku", "name": "Haiku 5.5" }] },
            { "id": "effort", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "medium",
              "options": [{ "value": "default", "name": "Default" }, { "value": "low", "name": "Low" },
                          { "value": "medium", "name": "Medium" }, { "value": "xhigh", "name": "Xhigh" }] },
        ]);
        let e = effort_config_option(Some(&opts)).unwrap();
        assert_eq!(e.config, "effort");
        assert_eq!(e.current.as_deref(), Some("medium"));
        assert_eq!(e.levels.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["default", "low", "medium", "xhigh"]);
        // A model without levels (Haiku): no effort option.
        assert!(effort_config_option(Some(&json!([opts[0].clone()]))).is_none());
        // The agent's own change of its options: the model and the effort both.
        let upd = json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "sessionId": "s",
            "update": { "sessionUpdate": "config_option_update", "configOptions": opts } } });
        let evs = parse_acp_incoming(7, &upd);
        assert!(evs.contains(&AcpEvent::ModelChanged { acp_id: 7, model: "opus".into() }));
        assert!(evs.iter().any(|ev| matches!(ev, AcpEvent::EffortChanged { acp_id: 7, levels, current: Some(c) } if levels.len() == 4 && c == "medium")));
    }

    #[test]
    fn models_come_from_the_options_and_effort_apart() {
        // codex-acp and `agy acp` as they answer `session/new` (2026-12-22), cut short.
        let codex = json!({
            "sessionId": "s",
            "models": { "currentModelId": "gpt-6.3-astra[xhigh]", "availableModels": [
                { "modelId": "gpt-6.3-astra[low]", "name": "6.3 Astra (low)" },
                { "modelId": "gpt-6.3-astra[xhigh]", "name": "6.3 Astra (xhigh)" },
                { "modelId": "gpt-6.3-astra[persistent]", "name": "6.3 Astra (persistent)" } ] },
            "configOptions": [
                { "id": "model", "category": "model", "type": "select", "currentValue": "gpt-6.3-astra",
                  "options": [{ "value": "gpt-6.3-astra", "name": "6.3 Astra" }, { "value": "gpt-6.2-sol", "name": "6.2 Sol" }] },
                { "id": "reasoning_effort", "category": "thought_level", "type": "select", "currentValue": "xhigh",
                  "options": [{ "value": "low", "name": "Low" }, { "value": "xhigh", "name": "Xhigh" }] } ],
        });
        let (models, current, config) = extract_models_from_session_result(&codex);
        assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["gpt-6.3-astra", "gpt-6.2-sol"]);
        assert_eq!((current.as_deref(), config.as_deref()), (Some("gpt-6.3-astra"), Some("model")));
        assert_eq!(effort_config_option(codex.get("configOptions")).unwrap().config, "reasoning_effort");
        // An agent with the older list only.
        let old = json!({ "models": codex["models"] });
        let (models, _, config) = extract_models_from_session_result(&old);
        assert_eq!((models.len(), config), (3, None));
        // OpenCode after a change to a model without levels: they are gone.
        let upd = json!({ "method": "session/update", "params": { "update": {
            "sessionUpdate": "config_option_update", "configOptions": [codex["configOptions"][0]] } } });
        assert!(parse_acp_incoming(7, &upd).contains(&AcpEvent::EffortChanged {
            acp_id: 7,
            levels: vec![],
            current: None
        }));
    }

    #[test]
    fn claude_starts_the_renamed_adapter_first() {
        assert_eq!(acp_command_for(AgentKind::Claude).unwrap().1, "claude-agent-acp");
        let line = exec_line(AgentKind::Claude, "claude-agent-acp", &AcpOpen::default());
        assert!(line.contains("\ncommand -v claude-agent-acp >/dev/null 2>&1 && exec claude-agent-acp\n"), "{line}");
        assert!(line.ends_with("exec claude-code-acp"), "{line}");
        let flags = AcpOpen { sandbox: true, skip_permissions: true, ..Default::default() };
        assert_eq!(exec_line(AgentKind::Opencode, "opencode acp", &flags), "exec opencode acp", "Antigravity's only");
        assert_eq!(
            exec_line(AgentKind::Antigravity, "agy acp", &flags),
            "exec agy acp --sandbox --dangerously-skip-permissions"
        );
        assert_eq!(exec_line(AgentKind::Antigravity, "agy acp", &AcpOpen::default()), "exec agy acp");
    }

    #[test]
    fn parses_acp_discovery_output() {
        let raw = "antigravity\t1\nopencode\t1\nclaude\t0\ncodex\t0\ngemini\t1\nqwen\t1\nnode\t24\n";
        let list = parse_acp_discovery(raw);
        assert_eq!(list.len(), ACP_AGENTS.len());
        assert!(list.iter().find(|a| a.agent == AgentKind::Antigravity).unwrap().available);
        assert!(list.iter().find(|a| a.agent == AgentKind::Opencode).unwrap().available);
        assert!(list.iter().find(|a| a.agent == AgentKind::Qwen).unwrap().available);
        assert!(!list.iter().find(|a| a.agent == AgentKind::Claude).unwrap().available);
        // Gemini CLI is no longer offered.
        assert!(list.iter().all(|a| a.agent != AgentKind::Gemini));
    }

    #[test]
    fn parses_acp_chunks_questions_usage_and_permissions() {
        let ask = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "call_1",
                    "name": "ask_question",
                    "title": "Run ask_question",
                    "status": "in_progress",
                    "args": {
                        "questions": [{
                            "question": "Pick color?",
                            "options": ["Red", "Blue"],
                            "is_multi_select": false
                        }]
                    }
                }
            }
        });
        let evs = parse_acp_incoming(7, &ask);
        assert!(evs.iter().any(|e| matches!(e, AcpEvent::Question { questions, .. } if questions.len() == 1 && questions[0].options == vec!["Red", "Blue"])));

        // What the agent does, for the chat's timeline: kind, files, an edit as a short diff; an
        // update keeps what it leaves out (None); the plan.
        let up =
            |u: serde_json::Value| json!({ "jsonrpc": "2.0", "method": "session/update", "params": { "update": u } });
        let edit = up(json!({
            "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Edit src/main.rs", "kind": "edit", "status": "pending",
            "locations": [{ "path": "/repo/src/main.rs", "line": 3 }],
            "content": [{ "type": "diff", "path": "/repo/src/main.rs", "oldText": "a\nb\nc", "newText": "a\nB\nc" }]
        }));
        assert_eq!(
            parse_acp_incoming(7, &edit),
            vec![AcpEvent::ToolCall {
                acp_id: 7,
                tool_call_id: "t1".into(),
                title: Some("Edit src/main.rs".into()),
                kind: Some("edit".into()),
                status: Some("pending".into()),
                output: "--- /repo/src/main.rs\n+++ /repo/src/main.rs\n@@ line 2 @@\n-b\n+B".into(),
                locations: vec!["/repo/src/main.rs:3".into()],
            }]
        );
        let done = up(json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed" }));
        assert!(
            matches!(&parse_acp_incoming(7, &done)[..], [AcpEvent::ToolCall { title: None, kind: None, status: Some(s), .. }] if s == "completed")
        );
        let plan = up(json!({ "sessionUpdate": "plan", "entries": [
            { "content": "Read the code", "status": "completed", "priority": "high" },
            { "content": "Fix the bug", "status": "in_progress", "priority": "medium" }
        ] }));
        assert!(
            matches!(&parse_acp_incoming(7, &plan)[..], [AcpEvent::Plan { entries, .. }] if entries.len() == 2 && entries[1].status == "in_progress")
        );

        let usage = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "update": { "sessionUpdate": "usage_update", "used": 11627, "size": 1048576 } }
        });
        assert_eq!(
            parse_acp_incoming(7, &usage),
            vec![AcpEvent::UsageUpdate { acp_id: 7, used: 11627, size: 1048576 }]
        );

        let title = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "update": { "sessionUpdate": "session_info_update", "title": "ACP Review" } }
        });
        assert_eq!(
            parse_acp_incoming(7, &title),
            vec![AcpEvent::SessionTitle { acp_id: 7, title: "ACP Review".into() }]
        );

        let perm = json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "session/request_permission",
            "params": {
                "toolCall": { "title": "Run cargo test", "rawInput": "cargo test --workspace" },
                "options": [
                    { "optionId": "allow_once", "name": "Allow once", "kind": "allow_once" },
                    { "optionId": "reject_once", "name": "Deny", "kind": "reject_once" }
                ]
            }
        });
        let pevs = parse_acp_incoming(7, &perm);
        assert!(matches!(&pevs[0], AcpEvent::PermissionRequest { request_id, .. } if request_id == "99"));
    }

    #[test]
    fn parses_user_message_chunk_and_skips_completed_ask_question() {
        let u = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "user_message_chunk",
                    "content": { "type": "text", "text": "Hello from replay" }
                }
            }
        });
        let evs = parse_acp_incoming(3, &u);
        assert_eq!(evs, vec![AcpEvent::UserMessageChunk { acp_id: 3, text: "Hello from replay".into() }]);

        let failed_q = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "tc-old",
                    "name": "ask_question",
                    "status": "failed",
                    "args": { "questions": [{ "question": "Old?", "options": ["A", "B"], "is_multi_select": false }] }
                }
            }
        });
        let evs2 = parse_acp_incoming(3, &failed_q);
        assert!(!evs2.iter().any(|e| matches!(e, AcpEvent::Question { .. })));

        let list = json!({
            "sessions": [
                { "sessionId": "s-1", "cwd": "/repo", "title": "Overview", "updatedAt": "2026-12-10T06:00:00Z" }
            ]
        });
        let parsed = parse_acp_sessions_list(&list, AgentKind::Antigravity, "Antigravity CLI");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].session_id, "s-1");
        assert_eq!(parsed[0].title, "Overview");
    }

    #[test]
    fn a_resource_link_becomes_a_markdown_link() {
        let update = serde_json::json!({ "content": { "type": "resource_link", "name": "report [1].md", "uri": "file:///root/w/my report.md" } });
        assert_eq!(extract_text_content(&update), "[report  1 .md](<file:///root/w/my report.md>)");
        let bad = serde_json::json!({ "content": { "type": "resource_link", "name": "x", "uri": "a>b" } });
        assert_eq!(extract_text_content(&bad), "");
    }
}
