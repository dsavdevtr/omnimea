//! Parser for OSC 7501 (Program Status Protocol): `\x1b]7501;state=...:app=...:msg=...\x1b\\` (or BEL `\x07`).

use super::AgentState;

/// One parsed OSC 7501 status report emitted by a CLI agent or wrapper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Osc7501Event {
    pub state: AgentState,
    pub app: Option<String>,
    pub msg: Option<String>,
}

/// Parse the payload after `7501;` (e.g. `state=blocked:app=claude:msg=Allow bash?`).
/// Also supports shorthand `@omnimea_state` payloads like `blocked|Allow bash?` or `working`.
pub fn parse_osc7501_payload(raw: &str) -> Option<Osc7501Event> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Shorthand for tmux `@omnimea_state`: "blocked|Allow bash?" or "working"
    if !trimmed.contains('=') {
        let (st_part, msg_part) = match trimmed.split_once('|') {
            Some((a, b)) => (a.trim(), Some(b.trim().to_string()).filter(|s| !s.is_empty())),
            None => (trimmed, None),
        };
        let state = parse_state_word(st_part)?;
        return Some(Osc7501Event { state, app: None, msg: msg_part });
    }

    let mut state = None;
    let mut app = None;
    let mut msg = None;
    let mut title = None;

    // OSC 7501 uses `:` (or `;`) separated `key=value` fields; `msg=` may contain colons if last.
    let mut rest = trimmed;
    while !rest.is_empty() {
        let (pair, next_rest) = if let Some(after_msg) = rest.strip_prefix("msg=") {
            // `msg=` takes the remainder unless another known key follows
            if let Some(pos) = find_next_key(after_msg) {
                (&rest[..4 + pos], &after_msg[pos + 1..])
            } else {
                (rest, "")
            }
        } else if let Some(pos) = rest.find([':', ';']) {
            (&rest[..pos], &rest[pos + 1..])
        } else {
            (rest, "")
        };
        if let Some((k, v)) = pair.split_once('=') {
            let val = v.trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "state" | "status" => state = parse_state_word(val),
                "app" | "agent" if !val.is_empty() => app = Some(val.to_string()),
                "msg" | "message" | "reason" if !val.is_empty() => msg = Some(decode_text(val)),
                "title" if !val.is_empty() => title = Some(decode_text(val)),
                _ => {}
            }
        }
        rest = next_rest;
    }

    Some(Osc7501Event { state: state?, app, msg: msg.or(title) })
}

/// `msg` and `title` travel base64-encoded (UTF-8), as herdr-core reads them: raw text with spaces
/// or colons makes it drop the field or the whole report.
pub fn encode_text(text: &str) -> String {
    use base64ct::{Base64, Encoding};
    Base64::encode_string(text.as_bytes())
}

/// Base64 text from a herdr-style report; anything else (older raw emitters) is kept as it is.
fn decode_text(val: &str) -> String {
    use base64ct::{Base64, Encoding};
    Base64::decode_vec(val)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
        .unwrap_or_else(|| val.to_string())
}

/// Where the next `:key=` / `;key=` field starts (`key`: lowercase letters and `_`), so a raw `msg`
/// may itself hold colons ("Allow tool: Bash?") without swallowing the fields after it.
fn find_next_key(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    (0..b.len()).find(|&i| {
        if !matches!(b[i], b':' | b';') {
            return false;
        }
        let key_len = b[i + 1..].iter().take_while(|c| c.is_ascii_lowercase() || **c == b'_').count();
        key_len > 0 && b.get(i + 1 + key_len) == Some(&b'=')
    })
}

fn parse_state_word(w: &str) -> Option<AgentState> {
    match w.trim().to_ascii_lowercase().as_str() {
        "blocked" | "waiting" | "attention" | "needs_input" | "prompt" => Some(AgentState::Blocked),
        "working" | "running" | "busy" | "thinking" => Some(AgentState::Working),
        "done" | "finished" | "complete" | "completed" => Some(AgentState::Done),
        "error" | "failed" => Some(AgentState::Error),
        "idle" | "ready" | "clear" => Some(AgentState::Idle),
        _ => None,
    }
}

/// Extract the latest OSC 7501 event from a raw terminal byte stream (before ANSI stripping).
pub fn extract_latest_osc7501(bytes: &[u8]) -> Option<Osc7501Event> {
    let mut latest = None;
    let mut i = 0;
    while i + 7 < bytes.len() {
        if bytes[i] == 0x1b && bytes[i + 1] == b']' && bytes[i + 2..].starts_with(b"7501;") {
            let start = i + 7;
            let mut j = start;
            let mut found_end = None;
            while j < bytes.len() && j - start < 1024 {
                if bytes[j] == 0x07 {
                    found_end = Some((j, j + 1));
                    break;
                }
                if bytes[j] == 0x1b && j + 1 < bytes.len() && bytes[j + 1] == b'\\' {
                    found_end = Some((j, j + 2));
                    break;
                }
                j += 1;
            }
            if let Some((end, next)) = found_end {
                if let Ok(payload) = std::str::from_utf8(&bytes[start..end])
                    && let Some(ev) = parse_osc7501_payload(payload)
                {
                    latest = Some(ev);
                }
                i = next;
                continue;
            }
        }
        i += 1;
    }
    latest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_st_and_bel_osc7501_events() {
        let stream = b"hello\x1b]7501;state=working:app=claude\x1b\\...more...\x1b]7501;state=blocked:app=claude:msg=Allow tool: Bash?\x07tail";
        let ev = extract_latest_osc7501(stream).expect("must extract latest");
        assert_eq!(ev.state, AgentState::Blocked);
        assert_eq!(ev.app.as_deref(), Some("claude"));
        assert_eq!(ev.msg.as_deref(), Some("Allow tool: Bash?"));
    }

    #[test]
    fn decodes_herdr_base64_text_and_keeps_raw_text() {
        let msg = encode_text("Какую сборку: Android или Windows?");
        let ev = parse_osc7501_payload(&format!("state=blocked:kind=question:app=agy:msg={msg}:progress=40")).unwrap();
        assert_eq!(ev.state, AgentState::Blocked);
        assert_eq!(ev.msg.as_deref(), Some("Какую сборку: Android или Windows?"));
        let title = encode_text("Сборка APK");
        let ev = parse_osc7501_payload(&format!("state=working:title={title}")).unwrap();
        assert_eq!(ev.msg.as_deref(), Some("Сборка APK"));
        // Raw words that are not valid base64 text stay as written.
        for raw in ["Done", "test", "Allow tool: Bash?"] {
            let ev = parse_osc7501_payload(&format!("state=done:msg={raw}")).unwrap();
            assert_eq!(ev.msg.as_deref(), Some(raw));
        }
    }

    #[test]
    fn parses_tmux_option_shorthand() {
        let ev = parse_osc7501_payload("done|Build succeeded").expect("shorthand");
        assert_eq!(ev.state, AgentState::Done);
        assert_eq!(ev.msg.as_deref(), Some("Build succeeded"));
    }
}
