<script lang="ts">
  import { QUICK_SESSION } from '../quickactions'
  import { AlertTriangle, Bell, Bot, CheckCircle2, ChevronRight, CircleDot, LoaderCircle, Plug, RefreshCw, Server, Zap } from '@lucide/svelte'
  import { api, type AgentKind, type AgentState, type HostView, type TmuxPane } from '../api'
  import { t } from '../i18n'
  import { accountSwitch, quotaInfo } from '../agent/quota'
  import { LOCAL, acpSessions, discoverTmux, focusAcpSession, openAgentTarget, openSession, paneTarget, sessions } from '../sessions.svelte'

  interface InboxEntry {
    id: string
    hostId: string
    hostName: string
    tabKey: number
    acpId?: number
    agent: AgentKind
    label: string
    subtitle: string
    preview: string
    cwd: string
    paneId?: string
    state: AgentState
  }

  let filter = $state<'all' | 'blocked' | 'working' | 'done'>('all')
  let refreshing = $state(false)
  let savedHosts = $state<HostView[]>([])

  $effect(() => {
    api.hosts().then((h) => (savedHosts = h)).catch(() => {})
  })

  const stateRank: Record<AgentState, number> = {
    blocked: 0,
    error: 1,
    done: 2,
    working: 3,
    idle: 4,
  }

  const allEntries = $derived.by(() => {
    const seen = new Set<string>()
    const list: InboxEntry[] = []
    for (const a of acpSessions) {
      if (a.closed) continue
      const lastMsg = (a.messages.at(-1)?.text ?? '').replace(/[*_`~#]+/g, '').replace(/\s+/g, ' ').trim()
      list.push({
        id: `acp:${a.acpId}`,
        hostId: a.hostId,
        hostName: a.hostName,
        tabKey: a.tabKey,
        acpId: a.acpId,
        agent: a.agent,
        label: a.label,
        subtitle: a.title || `ACP · ${a.sessionId.slice(0, 12)}`,
        preview: a.stateReason || lastMsg || a.cwd,
        cwd: a.cwd,
        state: a.state,
      })
    }
    for (const tab of sessions.tabs) {
      if (tab.host.id === LOCAL || tab.acpId !== undefined) continue
      for (const pane of tab.tmuxPanes ?? []) {
        if (pane.session_name === QUICK_SESSION) continue
        const key = `${tab.host.id}::${pane.pane_id}`
        if (seen.has(key)) continue
        seen.add(key)
        list.push({
          id: key,
          hostId: tab.host.id,
          hostName: tab.host.name,
          tabKey: tab.key,
          agent: pane.agent,
          label: pane.agent_label,
          subtitle: paneTarget(pane),
          preview: pane.state_reason || pane.preview || pane.cwd,
          cwd: pane.cwd,
          paneId: pane.pane_id,
          state: pane.state ?? 'idle',
        })
      }
    }
    return list.sort((a, b) => {
      const ra = stateRank[a.state] ?? 4
      const rb = stateRank[b.state] ?? 4
      if (ra !== rb) return ra - rb
      const acpFirst = Number(b.acpId !== undefined) - Number(a.acpId !== undefined)
      if (acpFirst !== 0) return acpFirst
      const ag = Number(b.agent !== 'tmux') - Number(a.agent !== 'tmux')
      if (ag !== 0) return ag
      return a.hostName.localeCompare(b.hostName) || a.subtitle.localeCompare(b.subtitle)
    })
  })

  const filtered = $derived(
    allEntries.filter((e) => {
      if (filter === 'blocked') return e.state === 'blocked' || e.state === 'error'
      if (filter === 'working') return e.state === 'working'
      if (filter === 'done') return e.state === 'done'
      return true
    }),
  )

  const counts = $derived({
    all: allEntries.length,
    blocked: allEntries.filter((e) => e.state === 'blocked' || e.state === 'error').length,
    working: allEntries.filter((e) => e.state === 'working').length,
    done: allEntries.filter((e) => e.state === 'done').length,
  })

  const unconnectedHosts = $derived.by(() => {
    const openIds = new Set(sessions.tabs.filter((x) => x.state !== 'closed').map((x) => x.host.id))
    return savedHosts.filter((h) => !openIds.has(h.id))
  })

  async function refreshAll() {
    refreshing = true
    try {
      const openTabs = sessions.tabs.filter((x) => x.state === 'open' && x.host.id !== LOCAL && x.parent === undefined && x.acpId === undefined)
      await Promise.all(openTabs.map((x) => discoverTmux(x.key).catch(() => [])))
    } finally {
      refreshing = false
    }
  }

  function agentColor(kind: AgentKind): string {
    switch (kind) {
      case 'claude': return '#d97757'
      case 'codex': return '#10a37f'
      case 'antigravity': return '#6366f1'
      case 'opencode': return '#0ea5e9'
      case 'aider': return '#22c55e'
      case 'gemini': return '#3b82f6'
      case 'goose': return '#f59e0b'
      default: return '#64748b'
    }
  }

  function stateLabel(st: AgentState): string {
    return t(`state.${st}` as 'state.blocked')
  }

  function openEntry(entry: InboxEntry) {
    if (entry.acpId !== undefined) {
      focusAcpSession(entry.acpId)
    } else if (entry.paneId) {
      openAgentTarget(entry.hostId, entry.paneId)
    }
  }
</script>

<div class="page inbox-page">
  <div class="page-head">
    <div class="inbox-titles">
      <h1>{t('inbox.title')}</h1>
      <p class="muted sub">{t('inbox.sub')}</p>
    </div>
    <span class="spacer"></span>
    <button type="button" class="btn" onclick={refreshAll} disabled={refreshing}>
      <RefreshCw size={15} class={refreshing ? 'spin' : ''} />
      <span>{t('inbox.refreshAll')}</span>
    </button>
  </div>

  <div class="filter-bar">
    <button type="button" class="chip" class:active={filter === 'all'} onclick={() => (filter = 'all')}>
      {t('inbox.filterAll')} ({counts.all})
    </button>
    <button type="button" class="chip urgent" class:active={filter === 'blocked'} onclick={() => (filter = 'blocked')}>
      {t('inbox.filterBlocked')} ({counts.blocked})
    </button>
    <button type="button" class="chip" class:active={filter === 'working'} onclick={() => (filter = 'working')}>
      {t('inbox.filterWorking')} ({counts.working})
    </button>
    <button type="button" class="chip" class:active={filter === 'done'} onclick={() => (filter = 'done')}>
      {t('inbox.filterDone')} ({counts.done})
    </button>
  </div>

  {#if filtered.length === 0}
    <div class="card empty-inbox">
      <Bot size={36} class="muted" />
      <h3>{t('inbox.empty')}</h3>
      <p class="muted">{t('inbox.emptyHint')}</p>
    </div>
  {:else}
    <div class="inbox-list">
      {#each filtered as entry (entry.id)}
        <button type="button" class="card inbox-card st-{entry.state}" onclick={() => openEntry(entry)}>
          <div class="ic-top">
            <span class="dot" style:background={agentColor(entry.agent)}></span>
            <strong>{entry.label}</strong>
            {#if entry.acpId !== undefined}
              <span class="ic-acp"><Zap size={10} />ACP</span>
            {/if}
            <span class="mono ic-sess">{entry.subtitle}</span>
            <span class="ic-host"><Server size={11} />{entry.hostName}</span>
            <span class="spacer"></span>
            <span class="state-pill st-{entry.state}">
              {#if entry.state === 'blocked'}
                <Bell size={11} />
              {:else if entry.state === 'error'}
                <AlertTriangle size={11} />
              {:else if entry.state === 'working'}
                <LoaderCircle size={11} class="spin" />
              {:else if entry.state === 'done'}
                <CheckCircle2 size={11} />
              {:else}
                <CircleDot size={11} />
              {/if}
              <span>{stateLabel(entry.state)}</span>
            </span>
          </div>
          <div class="ic-mid">
            <div class="ic-preview">{entry.preview}</div>
            <ChevronRight size={16} class="muted" />
          </div>
          {#if entry.state === 'error'}
            {@const q = quotaInfo(entry.preview)}
            {@const how = accountSwitch(entry.agent)}
            {#if q}
              <div class="ic-quota">
                {q.reset ? t('agent.quotaGoneReset', { when: q.reset }) : t('agent.quotaGone')}
                {#if how}· {t(how.inTui ? 'agent.switchAccountTui' : 'agent.switchAccountShell')} <code>{how.cmd}</code>{/if}
              </div>
            {/if}
          {/if}
          {#if entry.cwd}
            <div class="ic-cwd mono muted">{entry.cwd}</div>
          {/if}
        </button>
      {/each}
    </div>
  {/if}

  {#if unconnectedHosts.length > 0}
    <div class="quick-hosts">
      <span class="qh-lbl muted">{t('inbox.connectHosts')}</span>
      <div class="qh-chips">
        {#each unconnectedHosts as h (h.id)}
          <button type="button" class="btn ghost small qh-btn" onclick={() => openSession(h)}>
            <Plug size={13} />
            <span>{h.name}</span>
          </button>
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .inbox-page {
    max-width: 860px;
  }
  .inbox-titles h1 {
    margin: 0;
  }
  .sub {
    margin: 4px 0 0;
    font-size: 13px;
  }
  .filter-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-bottom: 14px;
  }
  .filter-bar .chip {
    border: 1px solid var(--border);
    padding: 5px 11px;
    cursor: pointer;
    font-size: 12.5px;
  }
  .chip.active {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }
  .chip.urgent:not(.active) {
    color: var(--danger);
    border: 1px solid color-mix(in srgb, var(--danger) 35%, transparent);
  }
  .empty-inbox {
    padding: 32px 20px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 8px;
  }
  .empty-inbox h3, .empty-inbox p { margin: 0; }
  .inbox-list {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .ic-quota {
    font-size: 12px;
    color: var(--danger);
  }
  .ic-quota code {
    font-size: 11.5px;
  }
  .inbox-card {
    width: 100%;
    padding: 12px 14px;
    text-align: left;
    display: flex;
    flex-direction: column;
    gap: 6px;
    cursor: pointer;
    color: var(--text);
    border-left: 3px solid var(--border);
  }
  .inbox-card.st-blocked {
    border-left-color: var(--danger);
    background: color-mix(in srgb, var(--danger) 6%, var(--surface));
  }
  .inbox-card.st-error {
    border-left-color: var(--warning);
  }
  .inbox-card.st-working {
    border-left-color: var(--info);
  }
  .inbox-card.st-done {
    border-left-color: var(--success);
  }
  .inbox-card:hover {
    border-color: var(--accent);
  }
  .ic-top {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 7px;
    font-size: 13.5px;
  }
  .ic-acp {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 1px 6px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
    font-size: 10.5px;
    font-weight: 700;
  }
  .ic-sess {
    font-size: 12px;
    color: var(--text-2);
  }
  .ic-host {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 1px 7px;
    border-radius: 999px;
    background: var(--surface-2);
    color: var(--text-2);
    font-size: 11px;
  }
  .spacer { flex: 1; }
  .state-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 11.5px;
    font-weight: 600;
  }
  .state-pill.st-blocked {
    background: color-mix(in srgb, var(--danger) 18%, transparent);
    color: var(--danger);
  }
  .state-pill.st-error {
    background: color-mix(in srgb, var(--warning) 18%, transparent);
    color: var(--warning);
  }
  .state-pill.st-working {
    background: color-mix(in srgb, var(--info) 18%, transparent);
    color: var(--info);
  }
  .state-pill.st-done {
    background: color-mix(in srgb, var(--success) 16%, transparent);
    color: var(--success);
  }
  .state-pill.st-idle {
    background: var(--surface-2);
    color: var(--text-2);
  }
  .ic-mid {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .ic-preview {
    flex: 1;
    min-width: 0;
    font-size: 13px;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ic-cwd {
    font-size: 11.2px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .quick-hosts {
    margin-top: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .qh-lbl {
    font-size: 12px;
    font-weight: 500;
  }
  .qh-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .qh-btn {
    border: 1px solid var(--border);
  }
</style>
