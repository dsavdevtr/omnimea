//! Optional herdr-core (`hc`) multiplexer backend next to tmux.
//!
//! When a host already runs a herdr-core, its terminals are listed, read and driven through the
//! host's own `hc connect` (line-delimited JSON-RPC on stdin/stdout): no shell quoting of user
//! text, one command line that reads the same in sh, cmd and PowerShell, so Agent Chat and the
//! Inbox also work on Windows hosts without tmux. Omnimea never starts an hc core that is not
//! running: detection only looks for the core's socket (POSIX) or asks `hc server status`, which
//! does not start one (Windows). Herdr terminals appear as panes with ids `hc:<address>`.

use crate::detect::{self, AgentState, StateSource};
use crate::quick;
use crate::ssh::{Error, Session, quote, sh};
use crate::tmux::{self, PaneCapture, TmuxPane};
use serde_json::{Value, json};
use std::time::Duration;

/// Pane id prefix of herdr terminals (`hc:t7`, `hc:review`, `hc:vps/t3`).
pub const PANE_PREFIX: &str = "hc:";
/// History lines above the screen read for the list's previews.
const PREVIEW_LINES: u32 = 18;
/// At most this many terminals are listed (each costs one screen read).
const MAX_TERMINALS: usize = 24;
/// `terminal.send` waits for a person's unfinished draft (up to 60 s) and for quiet output.
const RPC_TIMEOUT: Duration = Duration::from_secs(90);

/// Finds hc and a running core without starting one. Always exits 0 on a POSIX shell.
const DETECT_SCRIPT: &str = r#"HC=$(command -v hc 2>/dev/null || true)
if [ -z "$HC" ] && [ -x "$HOME/.local/bin/hc" ]; then HC="$HOME/.local/bin/hc"; fi
[ -n "$HC" ] || exit 0
for d in "${XDG_RUNTIME_DIR:-}" "/run/user/$(id -u 2>/dev/null)" "${TMPDIR:-/tmp}"; do
  if [ -n "$d" ] && [ -S "${d%/}/herdr-core/${HC_SESSION:-default}.sock" ]; then
    printf 'OMNIMEA-HC=%s\nOMNIMEA-HOME=%s\n' "$HC" "$HOME"
    exit 0
  fi
done
exit 0"#;

/// How to reach a running herdr-core on one host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launcher {
    command: String,
    /// The account's home on POSIX hosts (empty on Windows), for `~` paths in the chat.
    pub home: String,
}

impl Launcher {
    pub fn command(&self) -> &str {
        &self.command
    }
}

pub fn is_herdr_pane(pane_id: &str) -> bool {
    pane_id.starts_with(PANE_PREFIX)
}

/// The hc address inside a pane id: `t7`, a name, or `machine/t7`; nothing else gets through.
pub fn address_of(pane_id: &str) -> Result<&str, Error> {
    let addr = pane_id.strip_prefix(PANE_PREFIX).unwrap_or(pane_id);
    validate_address(addr)?;
    Ok(addr)
}

fn validate_address(addr: &str) -> Result<(), Error> {
    let ok_part = |p: &str| {
        !p.is_empty()
            && p.len() <= 64
            && !p.starts_with(['-', '.'])
            && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    let parts: Vec<&str> = addr.split('/').collect();
    if parts.len() > 2 || !parts.iter().all(|p| ok_part(p)) {
        return Err(Error::Config(format!("invalid herdr terminal: {addr}")));
    }
    Ok(())
}

/// The hc key name for one of the tmux key names the chat sends (same whitelist as tmux).
pub fn hc_key(key: &str) -> Result<&'static str, Error> {
    Ok(match tmux::validate_key(key)? {
        "C-c" => "ctrl+c",
        "C-d" => "ctrl+d",
        "C-l" => "ctrl+l",
        "Escape" => "esc",
        "Enter" => "enter",
        "Tab" => "tab",
        "BTab" => "shift+tab",
        "Up" => "up",
        "Down" => "down",
        "Left" => "left",
        "Right" => "right",
        "Space" => "space",
        "BSpace" => "backspace",
        k => k, // y, n, 1-9
    })
}

/// Look for a running herdr-core on the host. `Ok(None)`: no hc, or its core is not running.
pub async fn detect(session: &Session) -> Result<Option<Launcher>, Error> {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = session
        .exec(&sh(DETECT_SCRIPT), |stderr, d| if stderr { err.extend_from_slice(d) } else { out.extend_from_slice(d) })
        .await?;
    if status == Some(0) {
        return Ok(parse_detect(&String::from_utf8_lossy(&out)));
    }
    // No POSIX `sh`: cmd and PowerShell both say "... is not recognized". On Windows
    // `hc server status` never starts a core, so it is a safe question there (and only there).
    if !String::from_utf8_lossy(&err).contains("recognized") {
        return Ok(None);
    }
    let mut out = Vec::new();
    let status = session
        .exec("hc server status --json", |stderr, d| {
            if !stderr {
                out.extend_from_slice(d)
            }
        })
        .await?;
    let running = status == Some(0)
        && serde_json::from_slice::<Value>(&out).is_ok_and(|v| v.get("pid").is_some_and(|p| !p.is_null()));
    Ok(running.then(|| Launcher { command: "hc connect".into(), home: String::new() }))
}

fn parse_detect(out: &str) -> Option<Launcher> {
    let mut hc = None;
    let mut home = String::new();
    for line in out.lines() {
        if let Some(p) = line.strip_prefix("OMNIMEA-HC=") {
            hc = Some(p.trim_end_matches('\r').to_string());
        } else if let Some(h) = line.strip_prefix("OMNIMEA-HOME=") {
            home = h.trim_end_matches('\r').to_string();
        }
    }
    hc.filter(|p| !p.is_empty()).map(|p| Launcher { command: format!("{} connect", quote(&p)), home })
}

/// One `hc connect` round: every call in order, replies matched by id. A call's own error is
/// its `Err`; the whole call fails only when hc could not be reached at all.
async fn rpc(session: &Session, hc: &Launcher, calls: &[(&str, Value)]) -> Result<Vec<Result<Value, String>>, Error> {
    let mut input = String::new();
    for (id, (method, params)) in calls.iter().enumerate() {
        input.push_str(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string());
        input.push('\n');
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let run = session.exec_input(hc.command(), Some(input.as_bytes()), |stderr, d| {
        if stderr { err.extend_from_slice(d) } else { out.extend_from_slice(d) }
    });
    let status = tokio::time::timeout(RPC_TIMEOUT, run)
        .await
        .map_err(|_| Error::Config("herdr-core did not answer in time".into()))??;
    let replies = parse_replies(&String::from_utf8_lossy(&out), calls.len());
    if replies.iter().all(|r| r.as_ref().is_err_and(|e| e == NO_REPLY)) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { format!("hc connect failed (exit {status:?})") } else { msg }));
    }
    Ok(replies)
}

const NO_REPLY: &str = "no reply from herdr-core";

fn parse_replies(out: &str, n: usize) -> Vec<Result<Value, String>> {
    let mut replies = vec![Err(NO_REPLY.to_string()); n];
    for line in out.lines() {
        let Ok(mut v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(slot) = v.get("id").and_then(Value::as_u64).and_then(|id| replies.get_mut(id as usize)) else {
            continue;
        };
        *slot = match v.get_mut("result").map(Value::take) {
            Some(r) => Ok(r),
            None => Err(v.pointer("/error/message").and_then(Value::as_str).unwrap_or("herdr-core error").to_string()),
        };
    }
    replies
}

fn one(mut replies: Vec<Result<Value, String>>) -> Result<Value, Error> {
    replies.pop().unwrap_or_else(|| Err(NO_REPLY.into())).map_err(Error::Config)
}

/// All live hc terminals of the host as panes, with previews and states.
pub async fn list(session: &Session, hc: &Launcher) -> Result<Vec<TmuxPane>, Error> {
    let listed = one(rpc(session, hc, &[("terminal.list", json!({}))]).await?)?;
    let terminals: Vec<Value> = listed
        .get("terminals")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|t| t.get("state").and_then(Value::as_str) == Some("live"))
                // Quick Actions are no agents: kept out of the Inbox and the session lists.
                .filter(|t| !is_action(t))
                .filter(|t| t.get("address").and_then(Value::as_str).is_some_and(|a| validate_address(a).is_ok()))
                .take(MAX_TERMINALS)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if terminals.is_empty() {
        return Ok(Vec::new());
    }
    let reads: Vec<(&str, Value)> = terminals
        .iter()
        .map(|t| ("terminal.read", json!({ "terminal": t["address"], "lines": PREVIEW_LINES })))
        .collect();
    let screens = rpc(session, hc, &reads).await?;
    Ok(terminals
        .iter()
        .zip(screens)
        .filter_map(|(t, s)| {
            let text = s.ok().and_then(|r| r.get("text").and_then(Value::as_str).map(str::to_string));
            pane_from(t, text.as_deref().unwrap_or(""))
        })
        .collect())
}

/// Screen plus history of one hc terminal, in the shape of a tmux capture.
pub async fn capture(session: &Session, hc: &Launcher, pane_id: &str, lines: u32) -> Result<PaneCapture, Error> {
    let addr = address_of(pane_id)?;
    let lines = lines.clamp(50, 2000);
    let mut replies = rpc(
        session,
        hc,
        &[
            ("terminal.get", json!({ "terminal": addr })),
            ("terminal.read", json!({ "terminal": addr, "lines": lines })),
        ],
    )
    .await?
    .into_iter();
    let t = replies.next().unwrap_or_else(|| Err(NO_REPLY.into())).map_err(Error::Config)?;
    let read = replies.next().unwrap_or_else(|| Err(NO_REPLY.into())).map_err(Error::Config)?;
    let raw = read.get("text").and_then(Value::as_str).unwrap_or("");
    if is_action(&t) && t.get("state").and_then(Value::as_str) != Some("live") {
        return Ok(finished_action(&t, addr, raw, &hc.home));
    }
    let pane = pane_from(&t, raw).ok_or_else(|| Error::Config(format!("herdr terminal {addr} has ended")))?;
    let content = tmux::strip_ansi(raw);
    let busy = pane.state == AgentState::Working || tmux::detect_busy(&content);
    Ok(PaneCapture {
        pane_id: pane.pane_id,
        cwd: pane.cwd,
        home: hc.home.clone(),
        current_command: pane.current_command,
        pane_title: pane.pane_title,
        hash: tmux::hex_sha256(content.as_bytes()),
        usage: tmux::parse_usage(&content),
        content,
        agent: pane.agent,
        agent_label: pane.agent_label,
        busy,
        state: pane.state,
        state_source: pane.state_source,
        state_reason: pane.state_reason,
        interactive_tui: pane.interactive_tui,
    })
}

/// Paste text and press Enter. Text only ever comes from the person's own composer, so a terminal
/// waiting on a question (`blocked`) still gets it (`force`): that is their answer.
pub async fn send(session: &Session, hc: &Launcher, pane_id: &str, text: &str, submit: bool) -> Result<(), Error> {
    let addr = address_of(pane_id)?;
    if !submit {
        return Err(Error::Config("herdr terminals only take submitted text".into()));
    }
    let text = tmux::normalize_pane_input(text, true);
    one(rpc(session, hc, &[("terminal.send", json!({ "terminal": addr, "text": text, "force": true }))]).await?)?;
    Ok(())
}

/// Press whitelisted keys (tmux names, mapped to hc's) in order.
pub async fn send_keys(session: &Session, hc: &Launcher, pane_id: &str, keys: &[String]) -> Result<(), Error> {
    let addr = address_of(pane_id)?;
    if keys.is_empty() {
        return Ok(());
    }
    if keys.len() > 24 {
        return Err(Error::Config("too many keys in sequence".into()));
    }
    let keys = keys.iter().map(|k| hc_key(k)).collect::<Result<Vec<_>, _>>()?;
    one(rpc(session, hc, &[("terminal.keys", json!({ "terminal": addr, "keys": keys }))]).await?)?;
    Ok(())
}

/// End a terminal's program (`hc kill`: hangup, then escalate). The finished terminal stays in
/// `hc ls --all` until removed, as hc keeps them.
pub async fn kill(session: &Session, hc: &Launcher, pane_id: &str) -> Result<(), Error> {
    let addr = address_of(pane_id)?;
    one(rpc(session, hc, &[("terminal.kill", json!({ "terminal": addr }))]).await?)?;
    Ok(())
}

/// The label on every Quick Action terminal: only these are listed apart, read when finished and
/// closed by Omnimea (`close_action` refuses any other terminal).
const ACTION_LABEL: (&str, &str) = ("omnimea", "action");

fn is_action(t: &Value) -> bool {
    t.pointer(&format!("/labels/{}", ACTION_LABEL.0)).and_then(Value::as_str) == Some(ACTION_LABEL.1)
}

/// Where an action runs: the agent's folder, `~` on the account's home (POSIX); on Windows (no
/// home known) a `~` folder leaves it to the core.
fn action_cwd(dir: &str, home: &str) -> Option<String> {
    let dir = dir.trim();
    let home = home.trim_end_matches('/');
    match dir.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => (!home.is_empty()).then(|| format!("{home}{rest}")),
        _ => Some(dir.to_string()),
    }
}

/// `terminal.run` params of a Quick Action: a shell line (`sh -c`, Windows `%COMSPEC% /d /s /c`),
/// labelled, no name (two runs of one action never clash), outliving the connection.
pub fn action_params(req: &quick::QuickRunReq, home: &str) -> Result<Value, Error> {
    quick::validate(req)?;
    Ok(json!({
        "line": req.command.trim(),
        "cwd": action_cwd(&req.dir, home),
        "labels": { ACTION_LABEL.0: ACTION_LABEL.1, "where": quick::window_name(&req.label) },
        "no_parent": true,
        "no_notify": true,
    }))
}

/// Start a Quick Action as its own hc terminal.
pub async fn run_action(session: &Session, hc: &Launcher, req: &quick::QuickRunReq) -> Result<quick::QuickRun, Error> {
    let params = action_params(req, &hc.home)?;
    let t = one(rpc(session, hc, &[("terminal.run", params)]).await?)?;
    let addr = t.get("address").and_then(Value::as_str).filter(|a| validate_address(a).is_ok());
    let addr = addr.ok_or_else(|| Error::Config("quick action started but its terminal was not reported".into()))?;
    Ok(quick::QuickRun {
        pane_id: format!("{PANE_PREFIX}{addr}"),
        session_name: "herdr".into(),
        window_index: 0,
        window_name: quick::window_name(&req.label),
    })
}

/// End and remove a Quick Action terminal; any other terminal is refused, so a wrong id never
/// touches an agent. One that is gone already is fine.
pub async fn close_action(session: &Session, hc: &Launcher, pane_id: &str) -> Result<(), Error> {
    let addr = address_of(pane_id)?;
    let t = match one(rpc(session, hc, &[("terminal.get", json!({ "terminal": addr }))]).await?) {
        Ok(t) => t,
        Err(_) => return Ok(()),
    };
    if !is_action(&t) {
        return Err(Error::Config("not a quick action terminal".into()));
    }
    let mut calls = Vec::new();
    if t.get("state").and_then(Value::as_str) == Some("live") {
        calls.push(("terminal.kill", json!({ "terminal": addr })));
    }
    calls.push(("terminal.rm", json!({ "terminal": addr })));
    rpc(session, hc, &calls).await?;
    Ok(())
}

/// A finished Quick Action read like the tmux one: its output, then the exit marker.
fn finished_action(t: &Value, addr: &str, raw: &str, home: &str) -> PaneCapture {
    let code = t.get("exit_code").and_then(Value::as_i64).unwrap_or(-1);
    let content = format!("{}\n{}{code}\n", tmux::strip_ansi(raw).trim_end(), quick::EXIT_MARKER);
    PaneCapture {
        pane_id: format!("{PANE_PREFIX}{addr}"),
        cwd: t.get("cwd").and_then(Value::as_str).unwrap_or("").to_string(),
        home: home.to_string(),
        current_command: String::new(),
        pane_title: String::new(),
        hash: tmux::hex_sha256(content.as_bytes()),
        content,
        agent: tmux::AgentKind::Tmux,
        agent_label: String::new(),
        busy: false,
        usage: None,
        state: AgentState::Done,
        state_source: StateSource::Heuristic,
        state_reason: None,
        interactive_tui: None,
    }
}

fn join_argv(v: &Value) -> String {
    v.as_array().map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

/// One `terminal.get`/`terminal.list` entry and its screen text as a pane; `None` if it ended.
pub fn pane_from(t: &Value, screen: &str) -> Option<TmuxPane> {
    let addr = t.get("address").and_then(Value::as_str)?;
    validate_address(addr).ok()?;
    if t.get("state").and_then(Value::as_str) != Some("live") {
        return None;
    }
    let s = |v: &Value| v.as_str().unwrap_or("").trim().to_string();
    let name = Some(s(&t["name"])).filter(|n| !n.is_empty()).unwrap_or_else(|| addr.to_string());
    let fg = &t["foreground"];
    let fg_name = s(&fg["name"]);
    let fg_args = join_argv(&fg["argv"]);
    let argv = join_argv(&t["argv"]);
    let title = s(&t["title"]);
    let place = Some(s(&t["labels"]["where"])).filter(|w| !w.is_empty()).unwrap_or_else(|| name.clone());
    let cwd = Some(s(&fg["cwd"])).filter(|c| !c.is_empty()).unwrap_or_else(|| s(&t["cwd"]));
    let (agent, agent_label, agent_command) = tmux::classify_process(&fg_name, &fg_args, &argv, &[&title, &name]);
    let current_command =
        if fg_name.is_empty() { argv.split_whitespace().next().unwrap_or("").to_string() } else { fg_name };

    let mut explained = detect::explain_buffer(agent, screen, None, &current_command);
    // The program's own OSC 7501 word, as hc keeps it, beats anything read off the screen.
    if let Some(state) = t.pointer("/status/state").and_then(Value::as_str).and_then(parse_state) {
        explained.state = state;
        explained.source = StateSource::Osc7501;
        explained.reason =
            t.pointer("/status/msg").and_then(Value::as_str).filter(|m| !m.trim().is_empty()).map(str::to_string);
        if let Some(r) = &explained.reason {
            explained.preview = r.clone();
        }
    }
    let n = |v: &Value, d: u64| v.as_u64().unwrap_or(d) as u32;
    Some(TmuxPane {
        session_id: "herdr".into(),
        session_name: name,
        window_index: 0,
        window_name: place,
        pane_id: format!("{PANE_PREFIX}{addr}"),
        pane_index: 0,
        pane_pid: n(&t["pid"], 0),
        pane_title: title,
        current_command,
        cwd,
        width: n(&t["cols"], 80),
        height: n(&t["rows"], 24),
        active: true,
        attached: false,
        agent,
        agent_label,
        agent_command,
        state: explained.state,
        state_source: explained.source,
        state_reason: explained.reason,
        preview: explained.preview,
        interactive_tui: explained.interactive_tui,
    })
}

fn parse_state(s: &str) -> Option<AgentState> {
    Some(match s {
        "idle" => AgentState::Idle,
        "working" => AgentState::Working,
        "done" => AgentState::Done,
        "blocked" => AgentState::Blocked,
        "error" => AgentState::Error,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_actions_run_as_labelled_hc_terminals() {
        let req = |dir: &str| quick::QuickRunReq {
            dir: dir.into(),
            label: "Run tests!".into(),
            command: "  cargo test  ".into(),
            herdr: true,
        };
        let p = action_params(&req("~/proj"), "/home/alice").unwrap();
        assert_eq!(p["line"], "cargo test");
        assert_eq!(p["cwd"], "/home/alice/proj");
        assert_eq!(p["labels"]["omnimea"], "action");
        assert_eq!(p["labels"]["where"], "qa-run-tests");
        assert!(p.get("name").is_none(), "no name: a second run of the action must not clash");
        // Windows: no home known, `~` is the core's own folder; a real path goes through as is.
        assert!(action_params(&req("~"), "").unwrap()["cwd"].is_null());
        assert_eq!(action_params(&req("C:\\src\\app"), "").unwrap()["cwd"], "C:\\src\\app");
        assert_eq!(action_cwd("~other/x", "/home/alice").as_deref(), Some("~other/x"));
        assert!(action_params(&quick::QuickRunReq { command: " ".into(), ..req("~") }, "").is_err());

        // A finished action reads like the tmux one: output, then the exit marker.
        let t = json!({ "address": "t9", "state": "finished", "exit_code": 3, "labels": { "omnimea": "action" } });
        assert!(is_action(&t));
        let cap = finished_action(&t, "t9", "\x1b[31mFAILED\x1b[0m\n\n", "/home/alice");
        assert_eq!(cap.content, "FAILED\n__OMNIMEA_ACTION_EXIT__=3\n");
        assert_eq!(quick::parse_exit(&cap.content), Some(3));
        assert!(!is_action(&json!({ "address": "t1", "labels": { "omnimea": "agent" } })));
    }
    use crate::tmux::AgentKind;

    #[test]
    fn addresses_and_keys_are_strict() {
        assert_eq!(address_of("hc:t7").unwrap(), "t7");
        assert_eq!(address_of("hc:vps/t3").unwrap(), "vps/t3");
        assert_eq!(address_of("hc:review_2").unwrap(), "review_2");
        for bad in ["hc:", "hc:-rf", "hc:a/b/c", "hc:a b", "hc:$(x)", "hc:../t1", "hc:a;b", "hc:.x"] {
            assert!(address_of(bad).is_err(), "{bad}");
        }
        assert!(is_herdr_pane("hc:t1") && !is_herdr_pane("%12"));
        assert_eq!(hc_key("C-c").unwrap(), "ctrl+c");
        assert_eq!(hc_key("Escape").unwrap(), "esc");
        assert_eq!(hc_key("BTab").unwrap(), "shift+tab");
        assert_eq!(hc_key("3").unwrap(), "3");
        assert!(hc_key("C-z").is_err() && hc_key("enter; rm").is_err());
    }

    #[test]
    fn detect_output_quotes_the_hc_path() {
        let l = parse_detect("OMNIMEA-HC=/home/alice/.local/bin/hc\nOMNIMEA-HOME=/home/alice\n").unwrap();
        assert_eq!(l.command(), "'/home/alice/.local/bin/hc' connect");
        assert_eq!(l.home, "/home/alice");
        assert_eq!(parse_detect(""), None);
        assert_eq!(parse_detect("OMNIMEA-HOME=/root\n"), None);
    }

    #[test]
    fn replies_match_ids_and_carry_errors() {
        let out = "noise\n{\"id\":1,\"jsonrpc\":\"2.0\",\"result\":{\"text\":\"b\"}}\n\
                   {\"error\":{\"code\":-32000,\"message\":\"no terminal \\\"x\\\"\"},\"id\":0,\"jsonrpc\":\"2.0\"}\n";
        let r = parse_replies(out, 3);
        assert_eq!(r[0], Err("no terminal \"x\"".to_string()));
        assert_eq!(r[1], Ok(json!({"text":"b"})));
        assert_eq!(r[2], Err(NO_REPLY.to_string()));
    }

    #[test]
    fn terminals_become_panes_with_osc7501_status() {
        // Shape of a real `terminal.list` entry (hc 0.1.23).
        let t = json!({
            "address": "t9", "name": "orchestrator", "state": "live", "pid": 2408, "cols": 200, "rows": 120,
            "argv": ["/bin/bash"], "cwd": "/srv/infra", "title": "root@vps: /srv/infra",
            "labels": {"where": "orchestrator / 1"},
            "foreground": {"argv": ["python3", "/root/.local/bin/agy", "--resume", "abc"], "cwd": "/srv/app", "name": "agy", "pid": 9},
            "status": {"state": "blocked", "kind": "question", "msg": "Which build?", "app": "agy", "title": ""}
        });
        let p = pane_from(&t, "some screen\n> 1. Android").unwrap();
        assert_eq!(p.pane_id, "hc:t9");
        assert_eq!(p.session_name, "orchestrator");
        assert_eq!(p.window_name, "orchestrator / 1");
        assert_eq!(p.agent, AgentKind::Antigravity);
        assert_eq!(p.cwd, "/srv/app");
        assert_eq!(p.current_command, "agy");
        assert_eq!(p.state, AgentState::Blocked);
        assert_eq!(p.state_source, StateSource::Osc7501);
        assert_eq!(p.state_reason.as_deref(), Some("Which build?"));
        assert_eq!((p.width, p.height), (200, 120));

        // A plain shell without status: heuristics, generic kind, launch folder as cwd.
        let sh = json!({"address": "t1", "state": "live", "argv": ["/bin/bash"], "cwd": "/root", "status": null});
        let p = pane_from(&sh, "root@vps:~#").unwrap();
        assert_eq!(p.session_name, "t1");
        assert_eq!(p.agent, AgentKind::Tmux);
        assert_eq!(p.cwd, "/root");
        assert_eq!(p.current_command, "/bin/bash");

        let done = json!({"address": "t2", "state": "finished"});
        assert!(pane_from(&done, "").is_none());
        let evil = json!({"address": "t2;reboot", "state": "live"});
        assert!(pane_from(&evil, "").is_none());
    }
}
