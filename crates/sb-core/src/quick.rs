//! Quick Actions: a user's snippet (tests, build, lint…) run next to an agent, in its own window of
//! the dedicated tmux session `omnimea-actions`. The window outlives a dropped mobile connection, its
//! output stays readable after the command ends, and the exit status is printed as a marker line.

use crate::git::validate_dir;
use crate::ssh::{Error, Session, quote, sh};
use serde::{Deserialize, Serialize};

/// tmux session that holds every Quick Action window (kept apart from agents' sessions).
pub const ACTIONS_SESSION: &str = "omnimea-actions";
/// Printed by the wrapper after the command: `__OMNIMEA_ACTION_EXIT__=<status>`.
pub const EXIT_MARKER: &str = "__OMNIMEA_ACTION_EXIT__=";
const MAX_COMMAND_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuickRunReq {
    /// Working directory on the host (the agent's folder); `~` and `~/…` are expanded.
    pub dir: String,
    /// Button label; becomes the window name (sanitized).
    pub label: String,
    /// The final command (snippet variables already filled in).
    pub command: String,
    /// Run it as a herdr-core terminal (hosts with `hc` and no tmux, such as Windows).
    #[serde(default)]
    pub herdr: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuickRun {
    pub pane_id: String,
    pub session_name: String,
    pub window_index: u32,
    pub window_name: String,
}

/// `qa-<slug>`: ASCII letters, digits, `-` and `_` only, at most 32 bytes.
pub fn window_name(label: &str) -> String {
    let mut slug = String::new();
    for c in label.trim().chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 29 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() { "qa-action".into() } else { format!("qa-{slug}") }
}

/// The program run in the window: the user's command in a subshell (its `exit` or `cd` cannot skip
/// the marker), then the exit marker, then an interactive shell so the output can be inspected.
pub fn wrapper_script(command: &str) -> String {
    format!(
        "export PATH=\"$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.cargo/bin:/usr/local/bin:$PATH\"\n(\n{command}\n)\nOMNIMEA_STATUS=$?\nprintf '\\n{EXIT_MARKER}%s\\n' \"$OMNIMEA_STATUS\"\nexec \"${{SHELL:-sh}}\"\n"
    )
}

/// Exit status from the last marker line of captured output, or `None` while the command still runs.
pub fn parse_exit(content: &str) -> Option<i32> {
    content.lines().rev().find_map(|l| l.trim().strip_prefix(EXIT_MARKER)?.trim().parse().ok())
}

pub(crate) fn validate(req: &QuickRunReq) -> Result<(), Error> {
    validate_dir(&req.dir)?;
    let cmd = req.command.trim();
    if cmd.is_empty() || cmd.len() > MAX_COMMAND_BYTES || cmd.contains('\0') {
        return Err(Error::Config("invalid quick action command".into()));
    }
    Ok(())
}

fn build_run_script(req: &QuickRunReq) -> String {
    let dir = req.dir.trim();
    let qdir = if dir == "~" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = dir.strip_prefix("~/") {
        format!("\"$HOME/\"{}", quote(rest))
    } else {
        quote(dir)
    };
    let qsess = quote(ACTIONS_SESSION);
    let qexact = quote(&format!("={ACTIONS_SESSION}:"));
    let qwin = quote(&window_name(&req.label));
    let qwrap = quote(&format!("export COLORTERM=truecolor\n{}", wrapper_script(req.command.trim())));
    // Separate arguments after the options: tmux runs `sh -c <wrapper>` directly, not through the
    // user's default shell, so the wrapper is POSIX whatever that shell is (fish, ...).
    format!(
        r#"command -v tmux >/dev/null 2>&1 || {{ echo "tmux is not installed on this host" >&2; exit 1; }}
TARGET={qdir}
[ -d "$TARGET" ] || {{ echo "directory not found: $TARGET" >&2; exit 1; }}
FMT='#{{pane_id}}	#{{session_name}}	#{{window_index}}	#{{window_name}}'
if tmux has-session -t {qexact} 2>/dev/null; then
  tmux new-window -d -P -F "$FMT" -t {qexact} -n {qwin} -c "$TARGET" sh -c {qwrap}
else
  tmux new-session -d -P -F "$FMT" -s {qsess} -n {qwin} -c "$TARGET" sh -c {qwrap}
fi"#
    )
}

/// `%<digits>`: the only target form a Quick Action pane is ever addressed by.
fn is_pane_id(id: &str) -> bool {
    id.len() <= 12 && id.strip_prefix('%').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn build_close_script(pane_id: &str) -> String {
    let q = quote(pane_id);
    let qsess = quote(ACTIONS_SESSION);
    format!(
        r#"S=$(tmux list-panes -a -F '#{{pane_id}} #{{session_name}}' 2>/dev/null | awk -v p={q} '$1 == p {{ print $2; exit }}')
[ -n "$S" ] || exit 0
[ "$S" = {qsess} ] || {{ echo "not a quick action pane" >&2; exit 3; }}
tmux kill-pane -t {q}"#
    )
}

fn parse_run(out: &str) -> Option<QuickRun> {
    let line = out.lines().map(str::trim).find(|l| l.starts_with('%'))?;
    let mut it = line.split('\t');
    let pane_id = it.next()?.to_string();
    let session_name = it.next()?.to_string();
    let window_index = it.next()?.parse().ok()?;
    let window_name = it.next().unwrap_or_default().to_string();
    if !is_pane_id(&pane_id) {
        return None;
    }
    Some(QuickRun { pane_id, session_name, window_index, window_name })
}

async fn run_script(session: &Session, script: &str) -> Result<(Option<u32>, String, String), Error> {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = session
        .exec(
            &sh(script),
            |stderr, data| if stderr { err.extend_from_slice(data) } else { out.extend_from_slice(data) },
        )
        .await?;
    Ok((status, String::from_utf8_lossy(&out).into_owned(), String::from_utf8_lossy(&err).trim().to_string()))
}

/// Start a Quick Action in a new window of `omnimea-actions` (the session is created if missing).
pub async fn run(session: &Session, req: &QuickRunReq) -> Result<QuickRun, Error> {
    validate(req)?;
    let (status, out, err) = run_script(session, &build_run_script(req)).await?;
    if status != Some(0) {
        return Err(Error::Config(if err.is_empty() { "failed to start quick action".into() } else { err }));
    }
    parse_run(&out).ok_or_else(|| Error::Config("quick action started but its pane was not reported".into()))
}

/// Close a Quick Action window. Refuses any pane outside `omnimea-actions`, so a wrong id can never
/// kill an agent's pane.
pub async fn close(session: &Session, pane_id: &str) -> Result<(), Error> {
    if !is_pane_id(pane_id) {
        return Err(Error::Config(format!("invalid tmux pane: {pane_id}")));
    }
    let script = build_close_script(pane_id);
    let (status, _, err) = run_script(session, &script).await?;
    if status != Some(0) {
        return Err(Error::Config(if err.is_empty() { "failed to close quick action".into() } else { err }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_names_are_tmux_safe() {
        assert_eq!(window_name("Тесты"), "qa-action");
        assert_eq!(window_name("  Run tests: unit!  "), "qa-run-tests-unit");
        assert_eq!(window_name("npm run build && deploy"), "qa-npm-run-build-deploy");
        assert!(window_name(&"x".repeat(100)).len() <= 32);
        assert!(window_name("a;b$(id)`c'").bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    }

    #[test]
    fn exit_marker_is_parsed_from_the_last_line() {
        assert_eq!(parse_exit("running...\n"), None);
        assert_eq!(parse_exit("ok\n__OMNIMEA_ACTION_EXIT__=0\n$ "), Some(0));
        assert_eq!(parse_exit("__OMNIMEA_ACTION_EXIT__=0\nagain\n__OMNIMEA_ACTION_EXIT__=2\n"), Some(2));
        assert_eq!(parse_exit("echo __OMNIMEA_ACTION_EXIT__=$x\n"), None);
    }

    #[test]
    fn rejects_bad_requests() {
        let ok =
            QuickRunReq { dir: "~/proj".into(), label: "Tests".into(), command: "cargo test".into(), herdr: false };
        assert!(validate(&ok).is_ok());
        assert!(validate(&QuickRunReq { command: "  ".into(), ..ok.clone() }).is_err());
        assert!(validate(&QuickRunReq { dir: "a\nb".into(), ..ok.clone() }).is_err());
        assert!(validate(&QuickRunReq { command: "x".repeat(MAX_COMMAND_BYTES + 1), ..ok }).is_err());
    }

    #[test]
    fn parses_new_window_output() {
        let r = parse_run("%42\tomnimea-actions\t3\tqa-tests\n").unwrap();
        assert_eq!(
            r,
            QuickRun {
                pane_id: "%42".into(),
                session_name: ACTIONS_SESSION.into(),
                window_index: 3,
                window_name: "qa-tests".into()
            }
        );
        assert!(parse_run("%4;rm\tx\t1\ty").is_none());
        assert!(parse_run("").is_none());
        assert!(
            is_pane_id("%7") && !is_pane_id("%") && !is_pane_id("%1 2") && !is_pane_id("$1") && !is_pane_id("%1;x")
        );
    }

    /// Real tmux on this machine: the wrapper keeps quotes, `exit` and backslashes intact and prints
    /// the status. Skipped where tmux is not installed.
    #[test]
    fn wrapper_runs_under_sh_and_reports_status() {
        let Ok(out) = std::process::Command::new("sh")
            .arg("-c")
            .arg(wrapper_script("printf '%s\\n' \"it's\" 'a\\b'; exit 7").replace("exec \"${SHELL:-sh}\"", "true"))
            .output()
        else {
            return;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("it's\na\\b\n"), "{text}");
        assert_eq!(parse_exit(&text), Some(7));
    }

    /// The run/close scripts against a real, isolated tmux server (own socket dir). Skipped where
    /// tmux is not installed.
    #[test]
    fn run_and_close_scripts_on_real_tmux() {
        use std::process::Command;
        if Command::new("tmux").arg("-V").output().is_err() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("omnimea-qa-test-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let sh = |script: &str| {
            Command::new("sh").arg("-c").arg(script).env("TMUX_TMPDIR", &tmp).env_remove("TMUX").output().unwrap()
        };
        let req = QuickRunReq {
            dir: tmp.to_string_lossy().into(),
            label: "Tests".into(),
            command: "echo \"hi $((6*7))\"; exit 3".into(),
            herdr: false,
        };
        let out = sh(&build_run_script(&req));
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let run = parse_run(&String::from_utf8_lossy(&out.stdout)).unwrap();
        assert_eq!((run.session_name.as_str(), run.window_name.as_str()), (ACTIONS_SESSION, "qa-tests"));
        // A second action reuses the session as a new window.
        let run2 = parse_run(&String::from_utf8_lossy(&sh(&build_run_script(&req)).stdout)).unwrap();
        assert_eq!(run2.session_name, ACTIONS_SESSION);
        assert_ne!(run2.pane_id, run.pane_id);

        let mut text = String::new();
        for _ in 0..50 {
            let cap = sh(&format!("tmux capture-pane -p -t {}", quote(&run.pane_id)));
            text = String::from_utf8_lossy(&cap.stdout).into_owned();
            if parse_exit(&text).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(text.contains("hi 42"), "{text}");
        assert_eq!(parse_exit(&text), Some(3));

        // A pane of another session is never killed.
        let other = sh("tmux new-session -d -P -F '#{pane_id}' -s agent sleep 60");
        let other_id = String::from_utf8_lossy(&other.stdout).trim().to_string();
        let refused = sh(&build_close_script(&other_id));
        assert_eq!(refused.status.code(), Some(3));
        assert!(sh("tmux has-session -t =agent").status.success());

        assert!(sh(&build_close_script(&run.pane_id)).status.success());
        let left = sh("tmux list-panes -s -t =omnimea-actions -F '#{pane_id}'");
        let left = String::from_utf8_lossy(&left.stdout);
        assert!(!left.lines().any(|l| l == run.pane_id) && left.lines().any(|l| l == run2.pane_id), "{left}");
        // Closing an already gone pane is not an error.
        assert!(sh(&build_close_script(&run.pane_id)).status.success());

        let _ = sh("tmux kill-server");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
