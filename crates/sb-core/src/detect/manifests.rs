//! Declarative TOML detection manifests (Herdr-compatible schema) for AI coding agents.

use super::{AgentState, ExplainReport, StateSource, osc7501};
use crate::tmux::AgentKind;
use regex::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct RawManifest {
    agent: String,
    label: String,
    launch_cmd: String,
    #[serde(default)]
    blocked_patterns: Vec<String>,
    #[serde(default)]
    working_patterns: Vec<String>,
    #[serde(default)]
    error_patterns: Vec<String>,
    #[serde(default)]
    done_patterns: Vec<String>,
}

pub struct CompiledManifest {
    pub agent: AgentKind,
    pub label: String,
    pub launch_cmd: String,
    pub blocked: Vec<(String, Regex)>,
    pub working: Vec<(String, Regex)>,
    pub error: Vec<(String, Regex)>,
    pub done: Vec<(String, Regex)>,
}

const BUNDLED_TOMLS: &[&str] = &[
    include_str!("../../manifests/antigravity.toml"),
    include_str!("../../manifests/claude.toml"),
    include_str!("../../manifests/codex.toml"),
    include_str!("../../manifests/opencode.toml"),
    include_str!("../../manifests/gemini.toml"),
    include_str!("../../manifests/aider.toml"),
    include_str!("../../manifests/goose.toml"),
];

fn parse_agent_kind(s: &str) -> AgentKind {
    match s.trim().to_ascii_lowercase().as_str() {
        "claude" => AgentKind::Claude,
        "codex" => AgentKind::Codex,
        "antigravity" | "agy" => AgentKind::Antigravity,
        "opencode" => AgentKind::Opencode,
        "aider" => AgentKind::Aider,
        "gemini" => AgentKind::Gemini,
        "goose" | "cline" => AgentKind::Goose,
        _ => AgentKind::Tmux,
    }
}

fn compile_list(pats: Vec<String>) -> Vec<(String, Regex)> {
    pats.into_iter().filter_map(|p| Regex::new(&p).ok().map(|re| (p, re))).collect()
}

pub fn registry() -> &'static HashMap<AgentKind, CompiledManifest> {
    static REG: OnceLock<HashMap<AgentKind, CompiledManifest>> = OnceLock::new();
    REG.get_or_init(|| {
        let mut map = HashMap::new();
        for raw_str in BUNDLED_TOMLS {
            if let Ok(raw) = toml::from_str::<RawManifest>(raw_str) {
                let kind = parse_agent_kind(&raw.agent);
                map.insert(
                    kind,
                    CompiledManifest {
                        agent: kind,
                        label: raw.label,
                        launch_cmd: raw.launch_cmd,
                        blocked: compile_list(raw.blocked_patterns),
                        working: compile_list(raw.working_patterns),
                        error: compile_list(raw.error_patterns),
                        done: compile_list(raw.done_patterns),
                    },
                );
            }
        }
        map
    })
}

/// Safe whitelisted CLI launch command for spawning a new agent session.
pub fn launch_command_for(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Antigravity => "agy",
        AgentKind::Claude => "claude",
        // Inline, not on the alternate screen: its history then goes to tmux's (and the terminal's)
        // scrollback, which the app scrolls; an older Codex without the flag starts as before.
        AgentKind::Codex => {
            "if codex --help 2>/dev/null | grep -q -- --no-alt-screen; then codex --no-alt-screen; else codex; fi"
        }
        AgentKind::Opencode => "opencode",
        AgentKind::Gemini => "gemini",
        AgentKind::Aider => "aider",
        AgentKind::Goose => "goose",
        AgentKind::Copilot => "copilot",
        AgentKind::Qwen => "qwen",
        AgentKind::Kimi => "kimi",
        AgentKind::Cline => "cline",
        AgentKind::Auggie => "auggie",
        AgentKind::Grok => "grok",
        AgentKind::Kilo => "kilo",
        AgentKind::Vibe => "vibe",
        AgentKind::Tmux => "bash",
    }
}

/// Detect fullscreen interactive non-agent TUI programs (`vim`, `less`, `htop`, `git rebase -i`)
/// so Chat UI can offer a 1-tap switch into Raw CLI.
pub fn detect_interactive_tui(current_command: &str, tail_lines: &[&str]) -> Option<String> {
    let cmd = current_command.rsplit('/').next().unwrap_or(current_command).trim().to_ascii_lowercase();
    for prog in [
        "vim", "nvim", "vi", "nano", "pico", "micro", "emacs", "less", "more", "htop", "top", "btop", "mc", "man",
        "tig", "lazygit",
    ] {
        if cmd == prog {
            return Some(prog.to_string());
        }
    }
    if tail_lines.iter().any(|l| {
        let low = l.to_ascii_lowercase();
        low.contains("-- insert --")
            || low.contains("gnu nano")
            || low.contains("# rebase ")
            || low.contains("git-rebase-todo")
    }) {
        return Some("editor".to_string());
    }
    None
}

fn match_any(rules: &[(String, Regex)], lines: &[&str]) -> Option<(String, String)> {
    for line in lines.iter().rev() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        for (pat, re) in rules {
            if re.is_match(t) {
                return Some((pat.clone(), truncate_preview(t, 110)));
            }
        }
    }
    None
}

fn extract_preview(tail: &[&str]) -> String {
    for line in tail.iter().rev() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.chars().all(|c| matches!(c, '─' | '━' | '═' | '-' | ' ' | '│' | '┃' | '>' | '❯' | '›')) {
            continue;
        }
        let low = t.to_ascii_lowercase();
        if low.starts_with("? for shortcuts")
            || low.starts_with("esc to ")
            || low.starts_with("↑/↓")
            || low.contains("gemini 4 ")
            || low.starts_with("bypass permissions")
        {
            continue;
        }
        return truncate_preview(t, 110);
    }
    String::new()
}

fn truncate_preview(s: &str, max: usize) -> String {
    let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.chars().count() <= max {
        clean
    } else {
        let mut out: String = clean.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Evaluate pane state using strict priority:
/// 1) OSC 7501 embedded in raw capture (if present),
/// 2) `@omnimea_state` tmux user option,
/// 3) Declarative TOML manifest rules (`blocked` > `working` > `error` > `done` > `idle`).
pub fn explain_buffer(
    agent: AgentKind,
    raw_content: &str,
    tmux_state_opt: Option<&str>,
    current_command: &str,
) -> ExplainReport {
    let clean = crate::tmux::strip_ansi(raw_content);
    let all_lines: Vec<&str> = clean.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail_start = all_lines.len().saturating_sub(18);
    let tail = &all_lines[tail_start..];
    let interactive_tui = detect_interactive_tui(current_command, tail);
    let default_preview = extract_preview(tail);

    // 1. Live OSC 7501 in raw stream
    if let Some(ev) = osc7501::extract_latest_osc7501(raw_content.as_bytes()) {
        return ExplainReport {
            agent,
            state: ev.state,
            source: StateSource::Osc7501,
            matched_rule: Some("OSC 7501".to_string()),
            reason: ev.msg.clone(),
            preview: ev.msg.unwrap_or(default_preview),
            interactive_tui,
        };
    }

    // 2. `@omnimea_state` tmux user option (set by wrapper/hooks for background panes)
    if let Some(opt) = tmux_state_opt.map(str::trim).filter(|s| !s.is_empty())
        && let Some(ev) = osc7501::parse_osc7501_payload(opt)
    {
        return ExplainReport {
            agent,
            state: ev.state,
            source: StateSource::TmuxOption,
            matched_rule: Some("@omnimea_state".to_string()),
            reason: ev.msg.clone(),
            preview: ev.msg.unwrap_or(default_preview),
            interactive_tui,
        };
    }

    // 3. Declarative TOML manifest rules
    if let Some(m) = registry().get(&agent) {
        // Scan bottom 14 lines for blocked/working/error so old scrollback never causes false positives.
        let recent_start = tail.len().saturating_sub(14);
        let recent = &tail[recent_start..];

        if let Some((pat, line)) = match_any(&m.blocked, recent) {
            return ExplainReport {
                agent,
                state: AgentState::Blocked,
                source: StateSource::Manifest,
                matched_rule: Some(pat),
                reason: Some(line.clone()),
                preview: line,
                interactive_tui,
            };
        }
        let work_start = tail.len().saturating_sub(8);
        if let Some((pat, line)) = match_any(&m.working, &tail[work_start..]) {
            return ExplainReport {
                agent,
                state: AgentState::Working,
                source: StateSource::Manifest,
                matched_rule: Some(pat),
                reason: Some(line.clone()),
                preview: line,
                interactive_tui,
            };
        }
        if let Some((pat, line)) = match_any(&m.error, &tail[work_start..]) {
            return ExplainReport {
                agent,
                state: AgentState::Error,
                source: StateSource::Manifest,
                matched_rule: Some(pat),
                reason: Some(line.clone()),
                preview: line,
                interactive_tui,
            };
        }
        if let Some((pat, _)) = match_any(&m.done, tail) {
            return ExplainReport {
                agent,
                state: AgentState::Done,
                source: StateSource::Manifest,
                matched_rule: Some(pat),
                reason: None,
                preview: default_preview,
                interactive_tui,
            };
        }
    }

    // Generic heuristic fallback for plain tmux panes
    if crate::tmux::detect_busy(&clean) {
        return ExplainReport {
            agent,
            state: AgentState::Working,
            source: StateSource::Heuristic,
            matched_rule: Some("busy_spinner".to_string()),
            reason: None,
            preview: default_preview,
            interactive_tui,
        };
    }

    ExplainReport {
        agent,
        state: AgentState::Idle,
        source: StateSource::Heuristic,
        matched_rule: None,
        reason: None,
        preview: default_preview,
        interactive_tui,
    }
}
