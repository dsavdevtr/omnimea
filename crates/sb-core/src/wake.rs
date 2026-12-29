//! Timers that run on the host, so they fire with no device connected:
//!
//! - a wake-up: one prompt («continue») to an agent at a time — an ACP agent (into its pipe,
//!   beside the devices joined to it) or a tmux agent (pasted into its pane);
//! - a nudge: a one-word request to an agent's CLI every day at set times, so that its usage
//!   window (Claude's five hours, Codex's) starts then and comes back sooner.
//!
//! A wake-up is a detached `sh` that sleeps (it dies with the host; the agent would too). Nudges
//! are lines of the user's crontab, marked `# omnimea-nudge <agent>`; no other line is touched.

use crate::acp::{KEEP_ROOT, is_keep};
use crate::ssh::{Error, Session, quote, sh};
use crate::tmux::{AgentKind, validate_target};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Request ids of wake-up prompts: above any device's (`acp::first_id`: below 2^32 · 10^6 plus
/// its count), below 2^53 (the agents are JavaScript). Plus the host's time, for one apart.
const WAKE_ID_BASE: u64 = 1 << 52;
/// Where tmux agents' wake-ups and the nudge script live on the host.
const WAKE_DIR: &str = "$HOME/.cache/omnimea/wake";
const NUDGE_SCRIPT: &str = "$HOME/.cache/omnimea/nudge.sh";
/// The crontab marker of a nudge line.
const NUDGE_MARK: &str = "# omnimea-nudge";
/// At most this many nudges a day per agent.
pub const MAX_NUDGES: usize = 6;

/// Which agent a wake-up is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WakeTarget<'a> {
    /// An ACP agent's folder (`RunningAcp::keep`).
    Acp(&'a str),
    /// A tmux pane (`%12`).
    Pane(&'a str),
}

/// Where the wake-up of `target` is noted on the host (`<pid> <unix time>`).
fn wake_file(target: &WakeTarget) -> Result<String, Error> {
    match target {
        WakeTarget::Acp(keep) if is_keep(keep) => Ok(format!("{KEEP_ROOT}/{keep}/wake")),
        WakeTarget::Acp(_) => Err(Error::Config("not an agent of this host".into())),
        WakeTarget::Pane(pane) => {
            validate_target(pane)?;
            let name: String = pane.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            Ok(format!("{WAKE_DIR}/pane-{name}"))
        }
    }
}

/// Ends the wake-up noted in `$f` (its process group: `setsid` made it a leader), if any.
const CANCEL: &str = r#"if [ -s "$f" ]; then w=$(cut -d' ' -f1 "$f"); kill -- -"$w" 2>/dev/null || kill "$w" 2>/dev/null; fi
rm -f "$f""#;

/// Sleeps until `$2` (Unix time) in steps, then runs `$3` (a script). While an ACP agent waits for
/// it (`$4` its folder) it is no idle agent: its watchdog would end it (`acp::IDLE_MINUTES`).
const SLEEPER: &str = r#"at=$2
while [ "$(date +%s)" -lt "$at" ]; do
  if [ -n "$4" ]; then kill -0 "$(cat "$4/pid" 2>/dev/null)" 2>/dev/null || { rm -f "$1"; exit 0; }; touch "$4/seen"; fi
  n=$((at - $(date +%s))); [ $n -gt 60 ] && n=60; [ $n -gt 0 ] && sleep $n
done
sh -c "$3"
rm -f "$1""#;

/// Start the sleeper for `fire` (run as `sh -c`) in `delay` seconds; `$f` is the wake file.
fn start_script(file: &str, delay: u64, fire: &str, keep_dir: &str) -> String {
    format!(
        r#"f="{file}"
mkdir -p "$(dirname "$f")" || exit 1
{CANCEL}
at=$(( $(date +%s) + {delay} ))
if command -v setsid >/dev/null 2>&1; then s=setsid; else s=nohup; fi
$s sh -c {sleeper} omnimea-wake "$f" "$at" {fire} {keep_dir} </dev/null >/dev/null 2>&1 &
echo "$! $at" > "$f"
echo "$at""#,
        sleeper = quote(SLEEPER),
        fire = quote(fire),
    )
}

/// The prompt line a wake-up writes into an ACP agent's pipe: under the devices' lock, noted in its
/// output first as a relay notes a device's prompt (`acp::relay_script`), so every device sees it.
fn acp_fire(keep: &str, session_id: &str, text: &str) -> String {
    let line = json!({
        "jsonrpc": "2.0",
        "id": "__ID__",
        "method": "session/prompt",
        "params": { "sessionId": session_id, "prompt": [{ "type": "text", "text": text }] },
    })
    .to_string()
    .replace("\"__ID__\"", "$id");
    format!(
        r#"d="{KEEP_ROOT}/{keep}"
[ -p "$d/in" ] || exit 0
id=$(( {WAKE_ID_BASE} + $(date +%s) ))
l=$(cat <<OMNIMEA_WAKE
{line}
OMNIMEA_WAKE
)
exec 5>>"$d/lock"
if command -v flock >/dev/null 2>&1; then flock 5; k=1; else k=; n=0; until mkdir "$d/w" 2>/dev/null || [ $n -ge 50 ]; do n=$((n+1)); sleep 0.1; done; fi
printf '{{"by":"wake","said":%s}}\n' "$l" >>"$d/out"
printf '%s\n' "$l" >"$d/in"
[ -n "$k" ] || rmdir "$d/w" 2>/dev/null"#,
        // In the here-document only `$id` is expanded: the rest of the line has no `$`, `\` or
        // backquote left (JSON escapes them as $ etc.).
        line = shell_safe_json(&line),
    )
}

/// JSON with `$`, backquote and backslash written as `\u` escapes (the same JSON), so it can stand in
/// an unquoted here-document. `$id` (the request id) is kept.
fn shell_safe_json(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("$id") {
            out.push_str("$id");
            rest = &rest[3..];
            continue;
        }
        match c {
            '$' => out.push_str("\\u0024"),
            '`' => out.push_str("\\u0060"),
            '\\' => {
                // An escape JSON already has (\n, \", \\, \uXXXX): its backslash as \ would
                // change the string, so the pair is written as the character's \u form.
                let next = rest[1..].chars().next().unwrap_or(' ');
                let (code, len) = match next {
                    'n' => ("\\u000a", 2),
                    'r' => ("\\u000d", 2),
                    't' => ("\\u0009", 2),
                    'b' => ("\\u0008", 2),
                    'f' => ("\\u000c", 2),
                    '"' => ("\\u0022", 2),
                    '/' => ("/", 2),
                    '\\' => ("\\u005c", 2),
                    'u' => {
                        // \uXXXX: kept as it is, with its backslash as the one allowed here.
                        out.push_str("\\\\u");
                        rest = &rest[2..];
                        continue;
                    }
                    _ => ("", 1),
                };
                out.push_str(code);
                rest = &rest[len..];
                continue;
            }
            _ => out.push(c),
        }
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// What a wake-up does in a tmux pane: the text pasted (bracketed) as the app sends it
/// (`tmux::send_to_pane`), then Enter.
fn pane_fire(pane: &str, file: &str) -> String {
    let t = quote(pane);
    format!(
        r#"tmux load-buffer -b omnimea_wake "{file}.txt" && (tmux paste-buffer -d -p -r -b omnimea_wake -t {t} 2>/dev/null || tmux paste-buffer -d -r -b omnimea_wake -t {t}) && sleep 0.1 && tmux send-keys -t {t} Enter
rm -f "{file}.txt""#
    )
}

/// Set the wake-up of `target` in `delay` seconds (replacing one set before): `text` is sent then.
/// `session_id` is the ACP agent's session (unused for a pane). Returns the host's Unix time it is
/// set for.
pub async fn set(
    session: &Session,
    target: &WakeTarget<'_>,
    session_id: &str,
    delay: u64,
    text: &str,
) -> Result<u64, Error> {
    let file = wake_file(target)?;
    let text = text.trim();
    if text.is_empty() || text.len() > 4000 {
        return Err(Error::Config("the wake-up message is empty or too long".into()));
    }
    let delay = delay.min(14 * 24 * 3600);
    let (script, input) = match target {
        WakeTarget::Acp(keep) => {
            let check = format!(
                r#"[ -p "{KEEP_ROOT}/{keep}/in" ] && [ -s "{KEEP_ROOT}/{keep}/pid" ] || {{ echo "the agent is no longer running" >&2; exit 3; }}"#
            );
            let start =
                start_script(&file, delay, &acp_fire(keep, session_id, text), &format!("\"{KEEP_ROOT}/{keep}\""));
            (format!("{check}\n{start}"), None)
        }
        WakeTarget::Pane(pane) => {
            // The text goes to a file first (stdin): no quoting of what the user wrote.
            let start = start_script(&file, delay, &pane_fire(pane, &file), "''");
            (
                format!("umask 077; mkdir -p {WAKE_DIR} && cat > \"{file}.txt\" || exit 1\n{start}"),
                Some(text.as_bytes()),
            )
        }
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let status =
        session
            .exec_input(&sh(&script), input, |stderr, data| {
                if stderr { err.extend_from_slice(data) } else { out.extend_from_slice(data) }
            })
            .await?;
    let at = String::from_utf8_lossy(&out).trim().parse::<u64>().ok();
    match (status, at) {
        (Some(0), Some(at)) => Ok(at),
        _ => {
            let msg = String::from_utf8_lossy(&err).trim().to_string();
            Err(Error::Config(if msg.is_empty() { "could not set the wake-up on the host".into() } else { msg }))
        }
    }
}

/// Cancel the wake-up of `target` (none set: nothing happens).
pub async fn cancel(session: &Session, target: &WakeTarget<'_>) -> Result<(), Error> {
    let file = wake_file(target)?;
    session.exec(&sh(&format!("f=\"{file}\"\n{CANCEL}\nrm -f \"$f.txt\"")), |_, _| {}).await?;
    Ok(())
}

/// Seconds until the wake-up of `target` fires, if one is set and still waiting.
pub async fn left(session: &Session, target: &WakeTarget<'_>) -> Result<Option<u64>, Error> {
    let file = wake_file(target)?;
    let script = format!(
        r#"f="{file}"
[ -s "$f" ] || exit 0
read w at < "$f"
kill -0 "$w" 2>/dev/null || {{ rm -f "$f"; exit 0; }}
echo $(( at - $(date +%s) ))"#
    );
    let mut out = Vec::new();
    session
        .exec(&sh(&script), |stderr, data| {
            if !stderr {
                out.extend_from_slice(data)
            }
        })
        .await?;
    Ok(String::from_utf8_lossy(&out).trim().parse::<i64>().ok().map(|n| n.max(0) as u64))
}

// ---- Nudges ----

/// Agents a nudge can start: their CLIs answer one prompt and exit. OpenCode's free models have no
/// usage window.
pub fn nudge_agents() -> &'static [AgentKind] {
    &[AgentKind::Claude, AgentKind::Codex, AgentKind::Antigravity]
}

fn nudge_key(agent: AgentKind) -> Option<&'static str> {
    match agent {
        AgentKind::Claude => Some("claude"),
        AgentKind::Codex => Some("codex"),
        AgentKind::Antigravity => Some("antigravity"),
        _ => None,
    }
}

/// The script cron runs: the cheapest one-word request each CLI takes (Claude's smallest model,
/// Codex at low effort, read-only), its output kept in a short log beside it.
const NUDGE_BODY: &str = r##"#!/bin/sh
# Omnimea: a one-word request to an agent, so its usage window starts now (crontab lines
# "# omnimea-nudge"). Written by Omnimea; edit the schedule in the app.
export PATH="$HOME/.local/bin:$HOME/.opencode/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin:$HOME/.volta/bin:$HOME/.local/share/fnm/aliases/default/bin:/usr/local/bin:/usr/bin:/bin:$PATH"
for d in "$HOME"/.nvm/versions/node/*/bin; do [ -d "$d" ] && PATH="$d:$PATH"; done
log="$HOME/.cache/omnimea/nudge.log"
cd "$HOME" || exit 1
q="Reply with one word: ok"
# The request's text as set in the app (one line), else the one above.
[ -s "$HOME/.cache/omnimea/nudge-$1.txt" ] && q=$(head -n 1 "$HOME/.cache/omnimea/nudge-$1.txt")
{
  printf '%s %s\n' "$(date '+%F %T')" "$1"
  case "$1" in
    claude) timeout 300 claude -p --model haiku "$q" ;;
    codex) timeout 300 codex exec --skip-git-repo-check -s read-only -c model_reasoning_effort=low "$q" ;;
    antigravity) timeout 300 agy -p --print-timeout 280s "$q" ;;
    *) echo "unknown agent" ;;
  esac
  echo "exit $?"
} </dev/null >>"$log" 2>&1
tail -n 300 "$log" > "$log.tmp" 2>/dev/null && mv "$log.tmp" "$log"
"##;

/// What a nudge asks when no text is set for it (`NUDGE_BODY`).
pub const DEFAULT_NUDGE_PROMPT: &str = "Reply with one word: ok";
/// A nudge's text: one line, short (it is a request the agent's usage window starts with).
pub const MAX_NUDGE_PROMPT: usize = 500;

/// One agent's nudges: times of day on the host's clock.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Nudges {
    pub agent: AgentKind,
    /// `HH:MM`, host time, sorted.
    pub times: Vec<String>,
    /// The text sent, when set (`DEFAULT_NUDGE_PROMPT` otherwise).
    #[serde(default)]
    pub prompt: Option<String>,
}

/// The nudges set on the host, and its offset from UTC in minutes (times are its own).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct NudgeState {
    pub nudges: Vec<Nudges>,
    pub utc_offset_min: i32,
    /// The host has `crontab`.
    pub cron: bool,
    /// The last lines of the nudge log (what the agents answered).
    pub log: String,
    /// What a nudge sends when no text is set.
    #[serde(default)]
    pub default_prompt: String,
}

fn parse_hhmm(t: &str) -> Option<(u8, u8)> {
    let (h, m) = t.trim().split_once(':')?;
    let (h, m) = (h.parse::<u8>().ok()?, m.parse::<u8>().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

/// The crontab's nudge lines as `Nudges` (other lines are not read).
fn parse_crontab(text: &str) -> Vec<Nudges> {
    let mut out: Vec<Nudges> = Vec::new();
    for line in text.lines() {
        let Some((cmd, mark)) = line.split_once(NUDGE_MARK) else { continue };
        let Some(agent) = nudge_agents().iter().copied().find(|a| nudge_key(*a) == Some(mark.trim())) else { continue };
        let f: Vec<&str> = cmd.split_whitespace().collect();
        let (Some(m), Some(h)) =
            (f.first().and_then(|m| m.parse::<u8>().ok()), f.get(1).and_then(|h| h.parse::<u8>().ok()))
        else {
            continue;
        };
        if h > 23 || m > 59 {
            continue;
        }
        let t = format!("{h:02}:{m:02}");
        match out.iter_mut().find(|n| n.agent == agent) {
            Some(n) => n.times.push(t),
            None => out.push(Nudges { agent, times: vec![t], prompt: None }),
        }
    }
    for n in &mut out {
        n.times.sort();
        n.times.dedup();
    }
    out
}

/// The nudges on the host.
pub async fn nudges(session: &Session) -> Result<NudgeState, Error> {
    let script = r#"command -v crontab >/dev/null 2>&1 && echo cron=1 || echo cron=0
echo "tz=$(date +%z)"
echo ---
crontab -l 2>/dev/null | grep -F '# omnimea-nudge'
for a in claude codex antigravity; do f="$HOME/.cache/omnimea/nudge-$a.txt"; [ -s "$f" ] && printf '@@%s %s\n' "$a" "$(head -n 1 "$f" | head -c 2000)"; done
echo ---
tail -n 12 "$HOME/.cache/omnimea/nudge.log" 2>/dev/null"#;
    let mut out = Vec::new();
    session
        .exec(&sh(script), |stderr, data| {
            if !stderr && out.len() < 1 << 16 {
                out.extend_from_slice(data)
            }
        })
        .await?;
    let text = String::from_utf8_lossy(&out);
    let mut parts = text.splitn(3, "---\n");
    let head = parts.next().unwrap_or("");
    let cron = head.contains("cron=1");
    let tz = head.lines().find_map(|l| l.strip_prefix("tz=")).unwrap_or("+0000").trim();
    let utc_offset_min = parse_tz(tz);
    let tab = parts.next().unwrap_or("");
    let mut nudges = parse_crontab(tab);
    for (agent, prompt) in parse_prompts(tab) {
        match nudges.iter_mut().find(|n| n.agent == agent) {
            Some(n) => n.prompt = Some(prompt),
            None => nudges.push(Nudges { agent, times: Vec::new(), prompt: Some(prompt) }),
        }
    }
    let log = parts.next().unwrap_or("").trim().to_string();
    Ok(NudgeState { nudges, utc_offset_min, cron, log, default_prompt: DEFAULT_NUDGE_PROMPT.to_string() })
}

/// The nudge texts set on the host (`@@<agent> <text>` lines).
fn parse_prompts(text: &str) -> Vec<(AgentKind, String)> {
    text.lines()
        .filter_map(|l| {
            let (key, prompt) = l.strip_prefix("@@")?.split_once(' ')?;
            let agent = nudge_agents().iter().copied().find(|a| nudge_key(*a) == Some(key))?;
            let prompt = prompt.trim();
            (!prompt.is_empty()).then(|| (agent, prompt.to_string()))
        })
        .collect()
}

fn parse_tz(tz: &str) -> i32 {
    let sign = if tz.starts_with('-') { -1 } else { 1 };
    let d = tz.trim_start_matches(['+', '-']);
    if d.len() != 4 || !d.bytes().all(|b| b.is_ascii_digit()) {
        return 0;
    }
    sign * (d[..2].parse::<i32>().unwrap_or(0) * 60 + d[2..].parse::<i32>().unwrap_or(0))
}

/// Set an agent's nudges (host times, `HH:MM`; none: removed) and, when given, their text (empty:
/// the default one). The script is written each time.
pub async fn set_nudges(
    session: &Session,
    agent: AgentKind,
    times: &[String],
    prompt: Option<&str>,
) -> Result<(), Error> {
    let key = nudge_key(agent).ok_or_else(|| Error::Config("this agent has no usage window to start".into()))?;
    let prompt = prompt.map(str::trim);
    if let Some(p) = prompt
        && (p.chars().count() > MAX_NUDGE_PROMPT || p.contains(['\n', '\r']))
    {
        return Err(Error::Config(format!("the text must be one line of at most {MAX_NUDGE_PROMPT} characters")));
    }
    // Kept beside the script, read by it: written with the shell's quoting, never run.
    let text_file = format!("$HOME/.cache/omnimea/nudge-{key}.txt");
    let write_prompt = match prompt {
        None => String::new(),
        Some("") => format!("rm -f \"{text_file}\"\n"),
        Some(p) if p == DEFAULT_NUDGE_PROMPT => format!("rm -f \"{text_file}\"\n"),
        Some(p) => format!("printf '%s\\n' {} > \"{text_file}\" || exit 1\n", quote(p)),
    };
    let mut parsed: Vec<(u8, u8)> = times
        .iter()
        .map(|t| parse_hhmm(t).ok_or_else(|| Error::Config(format!("not a time of day: {t}"))))
        .collect::<Result<_, _>>()?;
    parsed.sort();
    parsed.dedup();
    if parsed.len() > MAX_NUDGES {
        return Err(Error::Config(format!("at most {MAX_NUDGES} a day")));
    }
    let lines: String =
        parsed.iter().map(|(h, m)| format!("{m} {h} * * * sh \"{NUDGE_SCRIPT}\" {key} {NUDGE_MARK} {key}\n")).collect();
    // The crontab is read, this agent's nudge lines dropped and the new ones added: all else kept.
    let script = format!(
        r#"command -v crontab >/dev/null 2>&1 || {{ echo "cron is not installed on the host" >&2; exit 1; }}
umask 077
mkdir -p "$HOME/.cache/omnimea" && cat > "{NUDGE_SCRIPT}" || exit 1
{write_prompt}t=$(mktemp) || exit 1
crontab -l 2>/dev/null | grep -v -F '{NUDGE_MARK} {key}' > "$t"
printf '%s' {lines} >> "$t"
crontab "$t"; r=$?
rm -f "$t"
exit $r"#,
        lines = quote(&lines),
    );
    let mut err = Vec::new();
    let status = session
        .exec_input(&sh(&script), Some(NUDGE_BODY.as_bytes()), |stderr, data| {
            if stderr {
                err.extend_from_slice(data)
            }
        })
        .await?;
    if status != Some(0) {
        let msg = String::from_utf8_lossy(&err).trim().to_string();
        return Err(Error::Config(if msg.is_empty() { "could not change the crontab".into() } else { msg }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crontab_lines_are_read_back() {
        let tab = "MAILTO=x\n0 6 * * * sh \"$HOME/.cache/omnimea/nudge.sh\" claude # omnimea-nudge claude\n\
                   30 11 * * * sh \"$HOME/.cache/omnimea/nudge.sh\" claude # omnimea-nudge claude\n\
                   5 7 * * * sh x codex # omnimea-nudge codex\n0 1 * * * backup\n";
        let n = parse_crontab(tab);
        assert_eq!(n.len(), 2);
        assert_eq!(
            n[0],
            Nudges { agent: AgentKind::Claude, times: vec!["06:00".into(), "11:30".into()], prompt: None }
        );
        assert_eq!(n[1].times, vec!["07:05".to_string()]);
        assert_eq!(parse_tz("+0300"), 180);
        assert_eq!(parse_tz("-0530"), -330);
        assert_eq!(parse_hhmm("24:00"), None);
        assert_eq!(parse_hhmm("7:5"), Some((7, 5)));
    }

    #[test]
    fn nudge_texts_are_read_back() {
        let tab = "0 6 * * * sh x claude # omnimea-nudge claude\n@@claude Скажи «ок» $HOME\n@@codex  \n@@other hi\n";
        assert_eq!(parse_prompts(tab), vec![(AgentKind::Claude, "Скажи «ок» $HOME".to_string())]);
    }

    #[test]
    fn json_survives_a_here_document() {
        let line = json!({ "id": "__ID__", "text": "Продолжай $HOME `x` \\ \"q\"\nnext" })
            .to_string()
            .replace("\"__ID__\"", "$id");
        let safe = shell_safe_json(&line);
        assert!(!safe.contains('`') && !safe.replace("$id", "").contains('$'));
        // What the shell would make of it: `$id` expanded, `\\` (the only backslash pairs left) one.
        let shell = safe.replace("$id", "42").replace("\\\\", "\\");
        let v: serde_json::Value = serde_json::from_str(&shell).unwrap();
        assert_eq!(v["id"], 42);
        assert_eq!(v["text"], "Продолжай $HOME `x` \\ \"q\"\nnext");
    }
}
