//! Agent orchestration subcommands for `omnimea` / `sbvault`:
//! `inbox`, `spawn`, `send`, `read`, `wait`, `diff`, `checkpoints`, `checkpoint-create`,
//! `checkpoint-restore`, `handoff`, `notify`.

use crate::{Ctx, Res, config_dir, connect, parse_args};
use sb_core::detect::AgentState;
use sb_core::device;
use sb_core::git::{self, HandoffReq, SpawnSessionReq};
use sb_core::tmux::{self, AgentKind};
use sbvault::Value;
use serde_json::json;
use std::env;
use std::path::PathBuf;
use std::process::Command;

pub fn is_agent_cmd(cmd: &str) -> bool {
    matches!(
        cmd,
        "inbox"
            | "spawn"
            | "send"
            | "read"
            | "wait"
            | "diff"
            | "checkpoints"
            | "checkpoint-create"
            | "checkpoint-restore"
            | "handoff"
            | "notify"
    )
}

fn parse_agent_kind(raw: &str) -> Res<AgentKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "claude" | "cc" => Ok(AgentKind::Claude),
        "codex" => Ok(AgentKind::Codex),
        "antigravity" | "agy" => Ok(AgentKind::Antigravity),
        "opencode" => Ok(AgentKind::Opencode),
        "aider" => Ok(AgentKind::Aider),
        "gemini" => Ok(AgentKind::Gemini),
        "goose" | "cline" => Ok(AgentKind::Goose),
        "tmux" | "bash" | "shell" => Ok(AgentKind::Tmux),
        other => Err(format!("unknown agent kind: {other}").into()),
    }
}

fn parse_state(raw: &str) -> Res<AgentState> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "blocked" => Ok(AgentState::Blocked),
        "error" => Ok(AgentState::Error),
        "done" => Ok(AgentState::Done),
        "working" => Ok(AgentState::Working),
        "idle" => Ok(AgentState::Idle),
        other => Err(format!("unknown state: {other} (expected blocked|done|idle|working|error)").into()),
    }
}

/// Emit OSC 7501 notification + set tmux `@omnimea_state` locally (works with zero vault!).
pub fn cmd_notify(args: &[String]) -> Res<()> {
    let mut level = "done".to_string();
    let mut msg = String::new();
    let mut app = "omnimea".to_string();
    let mut pane: Option<String> = env::var("TMUX_PANE").ok().filter(|s| !s.is_empty());
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--level" | "-l" => {
                i += 1;
                level = args.get(i).ok_or("--level requires a value")?.clone();
            }
            "--msg" | "-m" => {
                i += 1;
                msg = args.get(i).ok_or("--msg requires a value")?.clone();
            }
            "--app" => {
                i += 1;
                app = args.get(i).ok_or("--app requires a value")?.clone();
            }
            "--pane" => {
                i += 1;
                pane = Some(args.get(i).ok_or("--pane requires a value")?.clone());
            }
            other if !other.starts_with('-') && msg.is_empty() => msg = other.to_string(),
            other => return Err(format!("unknown notify option: {other}").into()),
        }
        i += 1;
    }
    let state = parse_state(&level)?;
    let state_str = match state {
        AgentState::Blocked => "blocked",
        AgentState::Error => "error",
        AgentState::Done => "done",
        AgentState::Working => "working",
        AgentState::Idle => "idle",
    };
    let clean_msg = msg.replace(['\x1b', '\x07', '\n', '\r'], " ").trim().to_string();
    let clean_app = app.replace(['\x1b', '\x07', ':', ';', '\n'], "");
    if clean_msg.is_empty() {
        print!("\x1b]7501;state={state_str}:app={clean_app}\x07");
    } else {
        // herdr-core reads `msg` as base64 (UTF-8); raw text would be dropped there.
        let b64 = sb_core::detect::osc7501::encode_text(&clean_msg);
        print!("\x1b]7501;state={state_str}:app={clean_app}:msg={b64}\x07");
    }
    if let Some(target) = pane
        && tmux::validate_target(&target).is_ok()
    {
        let opt_val = if clean_msg.is_empty() { state_str.to_string() } else { format!("{state_str}|{clean_msg}") };
        let _ = Command::new("tmux").args(["set-option", "-p", "-t", &target, "@omnimea_state", &opt_val]).status();
    }
    Ok(())
}

/// Dispatch vault-backed remote agent orchestration commands (`omnimea <cmd> <vault> ...`).
pub fn dispatch(raw_args: Vec<String>) -> Res<()> {
    if raw_args.first().map(String::as_str) == Some("notify") {
        return cmd_notify(&raw_args[1..]);
    }
    let cmd = raw_args[0].clone();
    let mut as_json = false;
    let mut host_opt: Option<String> = None;
    let mut dir_opt: Option<String> = None;
    let mut name_opt: Option<String> = None;
    let mut agent_opt: Option<String> = None;
    let mut worktree_opt: Option<String> = None;
    let mut base_opt: Option<String> = None;
    let mut prompt_opt: Option<String> = None;
    let mut lines_opt: u32 = 120;
    let mut until_opt: Option<String> = None;
    let mut timeout_secs: u64 = 300;
    let mut no_submit = false;
    let mut label_opt: Option<String> = None;
    let mut session_opt: Option<String> = None;
    let mut to_opt: Option<String> = None;
    let mut passthrough = vec![cmd.clone()];

    let mut i = 1;
    while i < raw_args.len() {
        match raw_args[i].as_str() {
            "--json" => as_json = true,
            "--no-submit" => no_submit = true,
            "--host" => {
                i += 1;
                host_opt = Some(raw_args.get(i).ok_or("--host requires a value")?.clone());
            }
            "--dir" => {
                i += 1;
                dir_opt = Some(raw_args.get(i).ok_or("--dir requires a value")?.clone());
            }
            "--name" => {
                i += 1;
                name_opt = Some(raw_args.get(i).ok_or("--name requires a value")?.clone());
            }
            "--agent" => {
                i += 1;
                agent_opt = Some(raw_args.get(i).ok_or("--agent requires a value")?.clone());
            }
            "--worktree" => {
                i += 1;
                worktree_opt = Some(raw_args.get(i).ok_or("--worktree requires a value")?.clone());
            }
            "--base" => {
                i += 1;
                base_opt = Some(raw_args.get(i).ok_or("--base requires a value")?.clone());
            }
            "--prompt" => {
                i += 1;
                prompt_opt = Some(raw_args.get(i).ok_or("--prompt requires a value")?.clone());
            }
            "--lines" => {
                i += 1;
                lines_opt = raw_args.get(i).ok_or("--lines requires a value")?.parse()?;
            }
            "--until" => {
                i += 1;
                until_opt = Some(raw_args.get(i).ok_or("--until requires a value")?.clone());
            }
            "--timeout" => {
                i += 1;
                timeout_secs = raw_args.get(i).ok_or("--timeout requires a value")?.parse()?;
            }
            "--label" => {
                i += 1;
                label_opt = Some(raw_args.get(i).ok_or("--label requires a value")?.clone());
            }
            "--session" => {
                i += 1;
                session_opt = Some(raw_args.get(i).ok_or("--session requires a value")?.clone());
            }
            "--to" => {
                i += 1;
                to_opt = Some(raw_args.get(i).ok_or("--to requires a value")?.clone());
            }
            other => passthrough.push(other.to_string()),
        }
        i += 1;
    }

    let (opts, pos) = parse_args(passthrough)?;
    let vault_from_env = env::var("OMNIMEA_VAULT").ok().filter(|s| !s.is_empty());
    let (vault_path, rest): (PathBuf, &[String]) = if pos.len() >= 2 && PathBuf::from(&pos[1]).exists() {
        (PathBuf::from(&pos[1]), &pos[2..])
    } else if let Some(vp) = vault_from_env {
        (PathBuf::from(vp), &pos[1..])
    } else if pos.len() >= 2 {
        (PathBuf::from(&pos[1]), &pos[2..])
    } else {
        return Err("missing vault file (pass <vault.omnimea> or set OMNIMEA_VAULT)".into());
    };

    let dir = config_dir()?;
    let state = device::DeviceState::load(&dir.join("device.json"))?;
    let dev = state.device("omnimea CLI")?;
    let mut ctx = Ctx { path: vault_path, keyfile: opts.keyfile, force: opts.force, dir, state, device: dev };
    let mut v = ctx.open(opts.accept_new)?;
    let local = ctx.local_or_warn(&v);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;

    let saved = rt.block_on(async {
        let mut any_saved = false;
        match cmd.as_str() {
            "inbox" => {
                let target_hosts: Vec<String> = if let Some(h) = host_opt.or_else(|| rest.first().cloned()) {
                    vec![h]
                } else {
                    v.records()
                        .values()
                        .filter(|r| r.get("kind").and_then(Value::as_str) == Some("host"))
                        .filter_map(|r| r.get("name").and_then(Value::as_str).map(String::from))
                        .collect()
                };
                let mut rows = Vec::new();
                for h in target_hosts {
                    match connect(&mut v, local.as_ref(), &h, opts.accept_new).await {
                        Ok((session, s)) => {
                            any_saved |= s;
                            if let Ok(panes) = tmux::list_panes(&session).await {
                                for p in panes {
                                    rows.push((h.clone(), p));
                                }
                            }
                        }
                        Err(e) => eprintln!("warning: {h}: {e}"),
                    }
                }
                rows.sort_by_key(|(_, p)| p.state.attention_rank());
                if as_json {
                    let out: Vec<_> = rows.iter().map(|(h, p)| json!({ "host": h, "pane": p })).collect();
                    println!("{}", serde_json::to_string_pretty(&out)?);
                } else if rows.is_empty() {
                    println!("No active tmux agent sessions found.");
                } else {
                    for (h, p) in rows {
                        println!(
                            "[{:?}] {h}  {}:{} ({})  {}  {}",
                            p.state, p.session_name, p.pane_id, p.agent_label, p.cwd, p.preview
                        );
                    }
                }
            }
            "spawn" => {
                let host = host_opt.or_else(|| rest.first().cloned()).ok_or("spawn requires --host <host>")?;
                let (session, s) = connect(&mut v, local.as_ref(), &host, opts.accept_new).await?;
                any_saved |= s;
                let agent = parse_agent_kind(agent_opt.as_deref().unwrap_or("antigravity"))?;
                let req = SpawnSessionReq {
                    session_name: name_opt.unwrap_or_else(|| format!("agent-{}", std::process::id())),
                    dir: dir_opt.unwrap_or_else(|| "~".into()),
                    agent,
                    create_worktree: worktree_opt.is_some(),
                    branch_name: worktree_opt.unwrap_or_default(),
                    base_branch: base_opt.unwrap_or_default(),
                    run_setup_script: false,
                    initial_prompt: prompt_opt.unwrap_or_default(),
                };
                let created = git::spawn_session(&session, &req).await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&created)?);
                } else {
                    println!("Spawned {} ({}) in {}", created.session_name, created.pane_id, created.cwd);
                }
            }
            "send" => {
                let [host, pane, text @ ..] = rest else {
                    return Err("usage: omnimea send <vault> <host> <pane> <text...> [--no-submit]".into());
                };
                let payload = text.join(" ");
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                tmux::send_to_pane(&session, pane, &payload, !no_submit).await?;
                println!("Sent to {host}:{pane}");
            }
            "read" => {
                let [host, pane] = rest else {
                    return Err("usage: omnimea read <vault> <host> <pane> [--lines N] [--json]".into());
                };
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                let cap = tmux::capture_pane(&session, pane, lines_opt).await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&cap)?);
                } else {
                    println!("{}", cap.content);
                }
            }
            "wait" => {
                let [host, pane] = rest else {
                    return Err(
                        "usage: omnimea wait <vault> <host> <pane> [--until blocked|done|idle|error] [--timeout S]"
                            .into(),
                    );
                };
                let target_state = until_opt.as_deref().map(parse_state).transpose()?;
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
                loop {
                    let cap = tmux::capture_pane(&session, pane, 80).await?;
                    let matched = match target_state {
                        Some(st) => cap.state == st,
                        None => matches!(
                            cap.state,
                            AgentState::Blocked | AgentState::Done | AgentState::Error | AgentState::Idle
                        ),
                    };
                    if matched {
                        if as_json {
                            println!("{}", serde_json::to_string_pretty(&cap)?);
                        } else {
                            println!("{:?}: {}", cap.state, cap.state_reason.unwrap_or_default());
                        }
                        break;
                    }
                    if tokio::time::Instant::now() >= deadline {
                        return Err(format!("timed out waiting for {host}:{pane} after {timeout_secs}s").into());
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                }
            }
            "diff" => {
                let [host, dir_arg @ ..] = rest else {
                    return Err("usage: omnimea diff <vault> <host> [dir] [--json]".into());
                };
                let dir_str = dir_opt.or_else(|| dir_arg.first().cloned()).unwrap_or_else(|| ".".into());
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                let diff = git::diff_summary(&session, &dir_str).await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&diff)?);
                } else {
                    println!("branch: {} ({} file(s))\n{}", diff.branch, diff.files.len(), diff.diff);
                }
            }
            "checkpoints" => {
                let [host, dir_arg @ ..] = rest else {
                    return Err("usage: omnimea checkpoints <vault> <host> [dir] [--session S] [--json]".into());
                };
                let dir_str = dir_opt.or_else(|| dir_arg.first().cloned()).unwrap_or_else(|| ".".into());
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                let list = git::list_checkpoints(&session, &dir_str, session_opt.as_deref().unwrap_or("")).await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&list)?);
                } else {
                    for cp in list {
                        println!("{}  {}  [{}]  {}  ({})", cp.short_sha, cp.ref_name, cp.branch, cp.label, cp.summary);
                    }
                }
            }
            "checkpoint-create" => {
                let [host, dir_arg @ ..] = rest else {
                    return Err(
                        "usage: omnimea checkpoint-create <vault> <host> [dir] [--session S] [--label L]".into()
                    );
                };
                let dir_str = dir_opt.or_else(|| dir_arg.first().cloned()).unwrap_or_else(|| ".".into());
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                let cp = git::create_checkpoint(
                    &session,
                    &dir_str,
                    session_opt.as_deref().unwrap_or("cli"),
                    label_opt.as_deref().unwrap_or("manual"),
                )
                .await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&cp)?);
                } else {
                    println!("Saved {} ({})", cp.ref_name, cp.short_sha);
                }
            }
            "checkpoint-restore" => {
                let [host, dir_str, ref_name] = rest else {
                    return Err(
                        "usage: omnimea checkpoint-restore <vault> <host> <dir> <ref_name> [--session S]".into()
                    );
                };
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                let backup =
                    git::restore_checkpoint(&session, dir_str, session_opt.as_deref().unwrap_or("cli"), ref_name)
                        .await?;
                println!("Restored {ref_name} (safety backup: {})", backup.ref_name);
            }
            "handoff" => {
                let [host, pane] = rest else {
                    return Err("usage: omnimea handoff <vault> <host> <pane> --to <agent> [--name S]".into());
                };
                let target_agent = parse_agent_kind(to_opt.as_deref().ok_or("handoff requires --to <agent>")?)?;
                let (session, s) = connect(&mut v, local.as_ref(), host, opts.accept_new).await?;
                any_saved |= s;
                let cap = tmux::capture_pane(&session, pane, 120).await?;
                let created = git::handoff_session(
                    &session,
                    &HandoffReq {
                        dir: if cap.cwd.is_empty() { "~".into() } else { cap.cwd },
                        source_session: pane.to_string(),
                        source_agent: cap.agent,
                        target_agent,
                        target_session: name_opt.unwrap_or_default(),
                        summary_markdown: cap
                            .content
                            .chars()
                            .rev()
                            .take(6000)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect(),
                    },
                )
                .await?;
                if as_json {
                    println!("{}", serde_json::to_string_pretty(&created)?);
                } else {
                    println!("Handed off to {} ({}) in {}", created.session_name, created.pane_id, created.cwd);
                }
            }
            _ => unreachable!(),
        }
        Res::Ok(any_saved)
    })?;
    if saved {
        ctx.save(&mut v)?;
    }
    Ok(())
}
