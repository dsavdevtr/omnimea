//! Runtime bridge for ACP JSON-RPC 2.0 sessions over SSH stdio.

use super::{Runtime, STOP_WAIT, lock};
use crate::{App, Error, Result};
use sb_core::acp::{self, AcpAgentInfo, AcpEffort, AcpEvent, AcpHandle, AcpImage, AcpOpen, AcpOption, AcpSavedSession};
use sb_core::ssh;
use sb_core::tmux::{AgentKind, UsageMetrics};
use sb_core::wake::{self, NudgeState, WakeTarget};
use serde::Serialize;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;

/// An agent running on the host apart from any connection (`acp::list_running`), as the session
/// list shows it: `here` when this app has a chat on it.
#[derive(Debug, Serialize, Clone)]
pub struct RunningAcpView {
    pub keep: String,
    pub here: bool,
    pub agent: AgentKind,
    pub label: String,
    pub cwd: String,
    pub session_id: String,
}

/// What may wait a moment: the parts of an answer as it is written, and its steps.
fn waits(e: &AcpEvent) -> bool {
    use AcpEvent::*;
    matches!(e, MessageChunk { .. } | ThoughtChunk { .. } | ToolCall { .. } | Plan { .. } | UsageUpdate { .. })
}

/// Add `e` to the events held, together with what it goes on or replaces.
fn hold(held: &mut Vec<AcpEvent>, e: AcpEvent) {
    use AcpEvent::*;
    match (held.last_mut(), &e) {
        (Some(MessageChunk { text, .. }), MessageChunk { text: more, .. })
        | (Some(ThoughtChunk { text, .. }), ThoughtChunk { text: more, .. }) => return text.push_str(more),
        _ => {}
    }
    match &e {
        // Whole each time: only the last counts.
        Plan { .. } => held.retain(|h| !matches!(h, Plan { .. })),
        UsageUpdate { .. } => held.retain(|h| !matches!(h, UsageUpdate { .. })),
        ToolCall { tool_call_id: id, title: t, kind: k, status: s, output: o, locations: l, .. } => {
            for h in held.iter_mut() {
                let ToolCall { tool_call_id, title, kind, status, output, locations, .. } = h else { continue };
                if tool_call_id != id {
                    continue;
                }
                // An update tells only what changed.
                if t.is_some() {
                    title.clone_from(t);
                }
                if k.is_some() {
                    kind.clone_from(k);
                }
                if s.is_some() {
                    status.clone_from(s);
                }
                if !o.is_empty() {
                    output.clone_from(o);
                }
                if !l.is_empty() {
                    locations.clone_from(l);
                }
                return;
            }
        }
        _ => {}
    }
    held.push(e);
}

/// `on_event` told the parts of an answer together, as often as the app's pace has it, and the rest
/// at once, all in order: a part of a few letters each cost as much to show as a page.
fn paced(on_event: impl Fn(AcpEvent) + Send + Sync + 'static) -> Arc<dyn Fn(AcpEvent) + Send + Sync> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AcpEvent>();
    tokio::spawn(async move {
        let mut pace = sb_core::pace::watch();
        let mut held = Vec::new();
        while let Some(e) = rx.recv().await {
            if !waits(&e) {
                on_event(e);
                continue;
            }
            hold(&mut held, e);
            let since = tokio::time::Instant::now();
            let mut last = None;
            loop {
                let wait = pace.borrow_and_update().chunks();
                if since.elapsed() >= wait {
                    break;
                }
                tokio::select! {
                    e = rx.recv() => match e {
                        Some(e) if waits(&e) => hold(&mut held, e),
                        e => {
                            last = e;
                            break;
                        }
                    },
                    () = tokio::time::sleep_until(since + wait) => break,
                    _ = pace.changed() => {}
                }
            }
            held.drain(..).for_each(&on_event);
            if let Some(e) = last {
                on_event(e);
            }
        }
    });
    Arc::new(move |e| {
        let _ = tx.send(e);
    })
}

impl Runtime {
    /// The ACP agents running on the host of `terminal_id`, started by this device or another.
    pub async fn acp_running(&self, terminal_id: u64) -> Result<Vec<RunningAcpView>> {
        let session = self.terminal_session(terminal_id).await?;
        let running = acp::list_running(&session).await?;
        let ours: Vec<String> = self.acp.lock().await.values().map(|(h, _, _, _)| h.keep().to_string()).collect();
        Ok(running
            .into_iter()
            .map(|r| RunningAcpView {
                here: ours.contains(&r.keep),
                keep: r.keep,
                agent: r.meta.agent,
                label: r.meta.label,
                cwd: r.meta.cwd,
                session_id: r.meta.session_id,
            })
            .collect())
    }

    /// Join an agent another device started (`RunningAcpView::keep`) over the connection of
    /// `terminal_id`, beside the devices on it already: its history from byte `from` of its output
    /// (a `Checkpoint` this device kept the chat at, else 0) comes as events, then `Ready`.
    pub async fn acp_join(
        &self,
        terminal_id: u64,
        keep: &str,
        from: u64,
        on_event: impl Fn(AcpEvent) + Send + Sync + 'static,
    ) -> Result<(u64, String, String)> {
        let epoch = self.epoch.load(SeqCst);
        let session = self.terminal_session(terminal_id).await?;
        let acp_id = self.next.fetch_add(1, SeqCst) + 1;
        let cb = paced(on_event);
        let handle = AcpHandle::join(&session, acp_id, keep, from, cb.clone()).await?;
        let session_id = handle.session_id.clone();
        if self.epoch.load(SeqCst) != epoch {
            handle.close();
            return Err(Error::Locked);
        }
        self.acp.lock().await.insert(acp_id, (Arc::new(handle), session, terminal_id, cb));
        self.changed().await;
        Ok((acp_id, session_id, keep.to_string()))
    }

    /// Discover which ACP-capable agents exist on the host of `terminal_id`.
    pub async fn acp_discover(&self, terminal_id: u64) -> Result<Vec<AcpAgentInfo>> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(acp::discover_acp_agents(&session).await?)
    }

    /// List server-side resumable ACP sessions (`session/list`) for an ACP agent on `terminal_id`.
    pub async fn acp_list_sessions(
        &self,
        terminal_id: u64,
        agent: AgentKind,
        cwd: &str,
    ) -> Result<Vec<AcpSavedSession>> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(acp::list_acp_sessions(&session, agent, cwd).await?)
    }

    /// Rename (`title`) or delete (None) a session kept on the host. One that runs is not deleted:
    /// its agent would go on writing it.
    pub async fn acp_change_saved(
        &self,
        terminal_id: u64,
        agent: AgentKind,
        session_id: &str,
        title: Option<&str>,
    ) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        if title.is_none() {
            let running = acp::list_running(&session).await?.iter().any(|r| r.meta.session_id == session_id);
            if running || !acp::direct_agents(&session, session_id).await?.is_empty() {
                return Err(Error::Invalid("this conversation is open: close it on every device first".into()));
            }
        }
        Ok(acp::change_acp_session(&session, agent, session_id, title).await?)
    }

    /// Start (or resume, or copy: `open`) a structured ACP session over the existing SSH connection of `terminal_id`.
    pub async fn acp_start(
        &self,
        terminal_id: u64,
        agent: AgentKind,
        cwd: &str,
        open: &AcpOpen,
        on_event: impl Fn(AcpEvent) + Send + Sync + 'static,
    ) -> Result<(u64, String, String)> {
        let epoch = self.epoch.load(SeqCst);
        let session = self.terminal_session(terminal_id).await?;
        let acp_id = self.next.fetch_add(1, SeqCst) + 1;
        let cb = paced(on_event);
        let resume_session_id = open.resume.as_deref().filter(|_| open.fork.is_none());
        // The conversation runs on the host already (started by another device, or by this one
        // before it lost its connection or was restarted): that agent is joined. A second agent
        // resumed on the same conversation would work beside it, each with its own copy, both
        // writing the same files (seen 2026-12-16).
        let running = match resume_session_id {
            Some(id) if !id.is_empty() => acp::list_running(&session)
                .await
                .unwrap_or_default()
                .into_iter()
                .find(|r| r.meta.session_id == id && r.meta.agent == agent),
            _ => None,
        };
        // One an older Omnimea runs straight on its connection: not to be joined, nor doubled.
        if running.is_none()
            && let Some(id) = resume_session_id
            && let Some((pid, from)) = acp::direct_agents(&session, id).await.unwrap_or_default().into_iter().next()
        {
            return Err(Error::Invalid(format!(
                "this conversation is open in an older Omnimea (connected from {from}, agent process {pid}): close the chat there or update that app, then open it here"
            )));
        }
        let handle = match running {
            Some(r) => match AcpHandle::join(&session, acp_id, &r.keep, 0, cb.clone()).await {
                Ok(h) => h,
                // Ended meanwhile: resumed as asked.
                Err(_) => AcpHandle::start(&session, acp_id, agent, cwd, open, cb.clone()).await?,
            },
            None => AcpHandle::start(&session, acp_id, agent, cwd, open, cb.clone()).await?,
        };
        let session_id = handle.session_id.clone();
        let keep = handle.keep().to_string();
        if self.epoch.load(SeqCst) != epoch {
            handle.close();
            return Err(Error::Locked);
        }
        self.acp.lock().await.insert(acp_id, (Arc::new(handle), session, terminal_id, cb));
        self.changed().await;
        Ok((acp_id, session_id, keep))
    }

    pub async fn acp_prompt(&self, acp_id: u64, text: &str, images: &[AcpImage]) -> Result<()> {
        let (handle, cb) = self
            .acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, _, _, cb)| (h.clone(), cb.clone()))
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.send_prompt(text, images, cb).await?)
    }

    pub async fn acp_set_model(&self, acp_id: u64, model_id: &str) -> Result<Option<AcpEffort>> {
        let handle = self
            .acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, _, _, _)| h.clone())
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.set_model(model_id).await?)
    }

    pub async fn acp_set_effort(&self, acp_id: u64, level: &str) -> Result<Option<AcpEffort>> {
        let handle = self
            .acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, _, _, _)| h.clone())
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.set_effort(level).await?)
    }

    /// Choose a value of one of the agent's options (its permission mode…).
    pub async fn acp_set_option(&self, acp_id: u64, id: &str, value: &str) -> Result<Option<Vec<AcpOption>>> {
        let handle = self.acp.lock().await.get(&acp_id).map(|(h, _, _, _)| h.clone());
        let handle = handle.ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.set_option(id, value).await?)
    }

    /// A message into the agent's running turn; false when it was not taken.
    pub async fn acp_steer(&self, acp_id: u64, text: &str, images: &[AcpImage]) -> Result<bool> {
        let handle = self.acp.lock().await.get(&acp_id).map(|(h, _, _, _)| h.clone());
        let handle = handle.ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.steer(text, images).await?)
    }

    pub async fn acp_set_title(&self, acp_id: u64, title: &str) -> Result<()> {
        Ok(self.acp_entry(acp_id).await?.0.set_title(title).await?)
    }

    /// Pause or drop the agent's goal (`action`: pause, clear).
    pub async fn acp_goal(&self, acp_id: u64, action: &str) -> Result<()> {
        Ok(self.acp_entry(acp_id).await?.0.goal(action).await?)
    }

    /// Stop a command the agent left in the background.
    pub async fn acp_stop_task(&self, acp_id: u64, id: &str) -> Result<()> {
        Ok(self.acp_entry(acp_id).await?.0.stop_task(id).await?)
    }

    /// The account's limits as the session's agent tells them; None when it does not.
    pub async fn acp_quota(&self, acp_id: u64) -> Result<Option<UsageMetrics>> {
        let handle = self
            .acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, _, _, _)| h.clone())
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.quota().await)
    }

    pub async fn acp_cancel(&self, acp_id: u64) -> Result<()> {
        let handle = self
            .acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, _, _, _)| h.clone())
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.cancel()?)
    }

    pub async fn acp_respond_permission(&self, acp_id: u64, request_id: &str, option_id: Option<&str>) -> Result<()> {
        let handle = self
            .acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, _, _, _)| h.clone())
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        Ok(handle.respond_permission(request_id, option_id)?)
    }

    /// The agent of `acp_id` over the connection of `terminal_id`, after its own went (the agent
    /// goes on on the host: `AcpEvent::Detached`).
    pub async fn acp_reattach(&self, acp_id: u64, terminal_id: u64) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        let handle = self
            .acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, _, _, _)| h.clone())
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))?;
        handle.reattach(session.clone()).await?;
        let old = self
            .acp
            .lock()
            .await
            .get_mut(&acp_id)
            .map(|e| (std::mem::replace(&mut e.1, session), std::mem::replace(&mut e.2, terminal_id)));
        if let Some((old_session, old_origin)) = old {
            self.release(old_session, old_origin).await;
        }
        self.changed().await;
        Ok(())
    }

    /// The agent of `acp_id`, its connection and its folder on the host.
    async fn acp_entry(&self, acp_id: u64) -> Result<(Arc<AcpHandle>, Arc<ssh::Session>)> {
        self.acp
            .lock()
            .await
            .get(&acp_id)
            .map(|(h, s, _, _)| (h.clone(), s.clone()))
            .ok_or_else(|| Error::Invalid(format!("no ACP session {acp_id}")))
    }

    /// Wake the agent of `acp_id` in `delay` seconds with `text`, from the host (no device needed).
    pub async fn acp_wake_set(&self, acp_id: u64, delay: u64, text: &str) -> Result<u64> {
        let (h, session) = self.acp_entry(acp_id).await?;
        Ok(wake::set(&session, &WakeTarget::Acp(h.keep()), &h.session_id, delay, text).await?)
    }

    pub async fn acp_wake_cancel(&self, acp_id: u64) -> Result<()> {
        let (h, session) = self.acp_entry(acp_id).await?;
        Ok(wake::cancel(&session, &WakeTarget::Acp(h.keep())).await?)
    }

    /// Seconds until the agent's wake-up, if one is set (by any device).
    pub async fn acp_wake_left(&self, acp_id: u64) -> Result<Option<u64>> {
        let (h, session) = self.acp_entry(acp_id).await?;
        Ok(wake::left(&session, &WakeTarget::Acp(h.keep())).await?)
    }

    /// The same for a tmux agent's pane on the host of `terminal_id`.
    pub async fn tmux_wake_set(&self, terminal_id: u64, pane_id: &str, delay: u64, text: &str) -> Result<u64> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(wake::set(&session, &WakeTarget::Pane(pane_id), "", delay, text).await?)
    }

    pub async fn tmux_wake_cancel(&self, terminal_id: u64, pane_id: &str) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(wake::cancel(&session, &WakeTarget::Pane(pane_id)).await?)
    }

    pub async fn tmux_wake_left(&self, terminal_id: u64, pane_id: &str) -> Result<Option<u64>> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(wake::left(&session, &WakeTarget::Pane(pane_id)).await?)
    }

    /// The daily nudges set on the host of `terminal_id` (`wake::nudges`).
    pub async fn nudges(&self, terminal_id: u64) -> Result<NudgeState> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(wake::nudges(&session).await?)
    }

    pub async fn set_nudges(
        &self,
        terminal_id: u64,
        agent: AgentKind,
        times: &[String],
        prompt: Option<&str>,
    ) -> Result<()> {
        let session = self.terminal_session(terminal_id).await?;
        Ok(wake::set_nudges(&session, agent, times, prompt).await?)
    }

    /// Closing the chat ends its agent on the host too, unless another device is joined to it.
    pub async fn acp_close(&self, acp_id: u64) {
        let removed = self.acp.lock().await.remove(&acp_id);
        if let Some((handle, session, origin_id, _)) = removed {
            let _ = tokio::time::timeout(STOP_WAIT, handle.leave(&session)).await;
            if let Ok(h) = Arc::try_unwrap(handle) {
                h.close();
            }
            self.release(session, origin_id).await;
            self.changed().await;
        }
    }

    /// A connection an ACP session no longer uses: ended unless something else still does.
    async fn release(&self, session: Arc<ssh::Session>, origin_id: u64) {
        let still_in_acp = self.acp.lock().await.values().any(|(_, s, _, _)| Arc::ptr_eq(s, &session));
        let still_in_term = self.terminals.lock().await.values().any(|t| Arc::ptr_eq(&t.session, &session));
        if !still_in_acp && !still_in_term {
            self.detached_sessions.lock().await.remove(&origin_id);
            if self.files_use(&session).await {
                return;
            }
            let _ = tokio::time::timeout(STOP_WAIT, session.close()).await;
        }
    }

    #[allow(dead_code)]
    pub(crate) fn _keep_lock_import(_app: &std::sync::Mutex<App>) {
        let _ = lock;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    #[tokio::test]
    async fn parts_of_an_answer_go_together_and_in_order() {
        let text = |t: &str| AcpEvent::MessageChunk { acp_id: 1, text: t.into() };
        let tool = |status: &str, output: &str| AcpEvent::ToolCall {
            acp_id: 1,
            tool_call_id: "t".into(),
            title: (status == "pending").then(|| "Read".into()),
            kind: None,
            status: Some(status.into()),
            output: output.into(),
            locations: vec![],
        };
        let done = || AcpEvent::TurnDone { acp_id: 1, stop_reason: "end_turn".into() };
        let seen: Arc<Mutex<Vec<AcpEvent>>> = Arc::default();
        let sink = seen.clone();
        let cb = paced(move |e| sink.lock().unwrap().push(e));
        for e in [text("a"), text("b"), tool("pending", "x"), tool("completed", ""), text("c"), done()] {
            cb(e);
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
        let whole = AcpEvent::ToolCall {
            acp_id: 1,
            tool_call_id: "t".into(),
            title: Some("Read".into()),
            kind: None,
            status: Some("completed".into()),
            output: "x".into(),
            locations: vec![],
        };
        assert_eq!(*seen.lock().unwrap(), [text("ab"), whole, text("c"), done()], "the end does not wait");
        // With no end in sight they come by themselves, and what is held when the chat goes is told.
        seen.lock().unwrap().clear();
        cb(text("d"));
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(*seen.lock().unwrap(), [text("d")]);
        cb(text("e"));
        drop(cb);
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(*seen.lock().unwrap(), [text("d"), text("e")]);
    }
}
