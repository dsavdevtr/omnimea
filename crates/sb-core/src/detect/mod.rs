//! Declarative AI-agent state detection: OSC 7501 + tmux `@omnimea_state` + Herdr-compatible TOML manifests.

pub mod manifests;
pub mod osc7501;

use crate::tmux::AgentKind;
use serde::{Deserialize, Serialize};

/// Live operational state of an AI agent pane (ordered by Inbox attention priority).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Blocked,
    Error,
    Done,
    Working,
    #[default]
    Idle,
}

impl AgentState {
    /// Inbox attention sort rank (lower = higher urgency at top of Inbox).
    pub fn attention_rank(self) -> u8 {
        match self {
            AgentState::Blocked => 0,
            AgentState::Error => 1,
            AgentState::Done => 2,
            AgentState::Working => 3,
            AgentState::Idle => 4,
        }
    }
}

/// Which detection layer produced the current `AgentState`.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StateSource {
    Osc7501,
    TmuxOption,
    Manifest,
    #[default]
    Heuristic,
}

/// Detailed detection explanation (used at runtime and by `sbvault agent-explain --file`).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExplainReport {
    pub agent: AgentKind,
    pub state: AgentState,
    pub source: StateSource,
    pub matched_rule: Option<String>,
    pub reason: Option<String>,
    pub preview: String,
    pub interactive_tui: Option<String>,
}

pub use manifests::{detect_interactive_tui, explain_buffer, launch_command_for};
pub use osc7501::{Osc7501Event, extract_latest_osc7501, parse_osc7501_payload};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_seven_agent_manifests() {
        let reg = manifests::registry();
        for kind in [
            AgentKind::Antigravity,
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Opencode,
            AgentKind::Gemini,
            AgentKind::Aider,
            AgentKind::Goose,
        ] {
            assert!(reg.contains_key(&kind), "missing manifest for {kind:?}");
        }
    }

    #[test]
    fn classifies_blocked_working_error_done_and_interactive_tui() {
        let blocked = "Question 1/2: Which build?\n> 1. Android\n  2. Windows\nEnter to select";
        let r1 = explain_buffer(AgentKind::Antigravity, blocked, None, "agy");
        assert_eq!(r1.state, AgentState::Blocked);
        assert_eq!(r1.source, StateSource::Manifest);

        let working = "Running checks...\n⢿ Working... (esc to interrupt)";
        let r2 = explain_buffer(AgentKind::Claude, working, None, "node");
        assert_eq!(r2.state, AgentState::Working);

        let err = "Upstream request failed: Model is unavailable";
        let r3 = explain_buffer(AgentKind::Opencode, err, None, "opencode");
        assert_eq!(r3.state, AgentState::Error);

        let done = "Thought for 6s\nAll tests passed.\nGemini 4 Neon · high";
        let r4 = explain_buffer(AgentKind::Antigravity, done, None, "agy");
        assert_eq!(r4.state, AgentState::Done);

        let vim = "fn main() {}\n-- INSERT --";
        let r5 = explain_buffer(AgentKind::Tmux, vim, None, "nvim");
        assert_eq!(r5.interactive_tui.as_deref(), Some("nvim"));
    }

    #[test]
    fn opencode_free_limit_screen_is_an_error() {
        // Real OpenCode 1.19.6 screen once the free models' quota is gone (2026-12-10).
        let screen = "  ┃  Скажи OK\n     ▣  Build · DeepSeek V4.1 Flash Free\n             Free limit reached                                 esc\n             Subscribe to OpenCode Go for reliable access to the\n  ┃                          https://opencode.ai/go\n  ┃  Build     don't show again                         subscribe\n   ⬝⬝⬝⬝⬝⬝⬝⬝ Free usage exceeded, subscribe to Go [retrying in 13h 11m attempt #1";
        let r = explain_buffer(AgentKind::Opencode, screen, None, "opencode");
        assert_eq!(r.state, AgentState::Error);
        let r =
            explain_buffer(AgentKind::Opencode, "Error: This model is not available in your country", None, "opencode");
        assert_eq!(r.state, AgentState::Error);
        // An answer that merely talks about rate limits must not flip the session to Error.
        let r = explain_buffer(
            AgentKind::Opencode,
            "Added a rate limit middleware to the API.\n  ┃  Build · DeepSeek V4.1",
            None,
            "opencode",
        );
        assert_ne!(r.state, AgentState::Error);
    }

    #[test]
    fn osc7501_and_tmux_option_override_manifest_scraping() {
        let raw = "Done everything\x1b]7501;state=blocked:app=claude:msg=Confirm deploy?\x1b\\";
        let r = explain_buffer(AgentKind::Claude, raw, None, "node");
        assert_eq!(r.state, AgentState::Blocked);
        assert_eq!(r.source, StateSource::Osc7501);
        assert_eq!(r.reason.as_deref(), Some("Confirm deploy?"));

        let r2 = explain_buffer(AgentKind::Codex, "normal output", Some("working|Compiling"), "node");
        assert_eq!(r2.state, AgentState::Working);
        assert_eq!(r2.source, StateSource::TmuxOption);
        assert_eq!(r2.reason.as_deref(), Some("Compiling"));
    }
}
