<script lang="ts">
  import { middleCloses } from '../middle'
  import {
    AlertTriangle,
    ArrowLeftRight,
    Bell,
    Bot,
    CheckCircle2,
    ChevronDown,
    ChevronUp,
    KeyRound,
    Lock,
    PanelLeftClose,
    PanelLeftOpen,
    RefreshCw,
    Server,
    Settings,
    ShieldCheck,
    SquareCode,
    SquareTerminal,
    X,
    Zap,
  } from '@lucide/svelte'
  import { api, type AgentKind, type AgentState, type HostView } from '../api'
  import {
    LOCAL, acpSessions, agentNotices, closeAcpSession, closeHostConnections, closeSession, connectionLabel, connectionsOf, dropNotice, inboxAttentionCount,
    localHost, lockVault, openAgentTarget, openConnectMenu, openNotice, paneTarget, sessions, type Tab,
  } from '../sessions.svelte'
  import { QUICK_SESSION } from '../quickactions'
  import { seen } from '../seen.svelte'
  import { hostColors } from '../design/tokens'
  import { t } from '../i18n'
  import { ui, type Screen } from '../state.svelte'
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte'
  import Logo from './Logo.svelte'

  // shortcut: session logs ([v1]) come back to the sidebar with their screen.
  const items: { key: Parameters<typeof t>[0]; icon: typeof Server; screen: Screen; count?: 'hosts' | 'inbox' | 'keys' | 'tunnels' | 'snippets' | 'known' }[] = [
    { key: 'nav.hosts', icon: Server, screen: 'hosts', count: 'hosts' },
    { key: 'nav.inbox', icon: Bot, screen: 'inbox', count: 'inbox' },
    { key: 'nav.keys', icon: KeyRound, screen: 'keys', count: 'keys' },
    { key: 'nav.tunnels', icon: ArrowLeftRight, screen: 'tunnels', count: 'tunnels' },
    { key: 'nav.snippets', icon: SquareCode, screen: 'snippets', count: 'snippets' },
    { key: 'nav.known', icon: ShieldCheck, screen: 'known', count: 'known' },
  ]
  // Counted again whenever the screen changes (after edits, the screen usually changes too).
  let counts = $state<Record<string, number>>({})
  let hostList = $state<HostView[]>([])
  // The open vault's file, shown at the bottom (its full path on hover).
  let vaultPath = $state('')
  // Header: the vault's name (its file without .omnimea or the older .sbvault); bottom: the folder it lives (and syncs) in.
  const vaultName = $derived((vaultPath.split(/[\\/]/).pop() ?? '').replace(/\.(omnimea|sbvault)$/i, ''))
  const vaultFolder = $derived(vaultPath.split(/[\\/]/).slice(-2, -1)[0] ?? '')
  $effect(() => {
    void [ui.screen, ui.changes]
    api.status().then((st) => (vaultPath = st.open ?? '')).catch(() => {})
    Promise.all([api.hosts(), api.keys(), api.tunnels(), api.snippets(), api.knownHosts()])
      .then(([h, k, tu, sn, kn]) => ((hostList = h), (counts = { hosts: h.length, keys: k.length, tunnels: tu.length, snippets: sn.length, known: kn.length })))
      .catch(() => {})
  })

  // Hosts and agents have short lists under them (the reviewer's variant, 2026-12-13): the name goes
  // to the screen, the arrow folds the list. Unfolded until the user folds them.
  // Five at first (the latest), all of them (scrolled) on "more".
  const SHORT = 5
  const SIDE_OPEN = 'omnimea.sideOpen.v2'
  const opened = $state<{ hosts: boolean; inbox: boolean; allHosts: boolean; allAgents: boolean }>(
    (() => {
      try {
        return { hosts: true, inbox: true, allHosts: false, allAgents: false, ...JSON.parse(localStorage.getItem(SIDE_OPEN) ?? '{}') }
      } catch {
        return { hosts: true, inbox: true, allHosts: false, allAgents: false }
      }
    })(),
  )
  $effect(() => {
    const v = JSON.stringify(opened)
    try {
      localStorage.setItem(SIDE_OPEN, v)
    } catch {
      // the menu just starts folded next time
    }
  })
  function navClick(s: Screen) {
    ui.screen = s
    ui.drawer = false
  }
  /** Hosts with something open first, then the ones connected to lately, then the rest by name;
   *  this computer's shell when it is open. */
  const sortedHosts = $derived.by(() => {
    void sessions.tabs.length
    const open = (h: HostView) => (connectionsOf(h.id).length ? 1 : 0)
    const at = (h: HostView) => seen[h.id]?.at ?? 0
    const local = connectionsOf(LOCAL).length ? [localHost()] : []
    return [...local, ...[...hostList].sort((a, b) => open(b) - open(a) || at(b) - at(a) || a.name.localeCompare(b.name))]
  })
  const shownHosts = $derived(opened.allHosts ? sortedHosts : sortedHosts.slice(0, SHORT))

  interface AgentRow {
    id: string
    hostId: string
    hostName: string
    paneId: string
    label: string
    sub: string
    /** The folder the agent works in: the row's name with the agent («project · Claude Code»). */
    folder: string
    agent: AgentKind
    state: AgentState
    acpId?: number
  }
  const stateRank: Record<AgentState, number> = { blocked: 0, error: 1, done: 2, working: 3, idle: 4 }
  /** The agents on the open connections (tmux panes and ACP sessions): the ones waiting first. */
  const agents = $derived.by(() => {
    const out: AgentRow[] = []
    for (const a of acpSessions) {
      // An agent that stopped stays here while its chat is open: hosts no longer list agents.
      if (a.closed && !sessions.tabs.some((x) => x.key === a.tabKey)) continue
      out.push({ id: `acp:${a.acpId}`, hostId: a.hostId, hostName: a.hostName, paneId: `acp:${a.acpId}`, label: a.title || a.label, sub: `${a.label} · ACP`, folder: a.title || folderOf(a.cwd), agent: a.agent, state: a.state, acpId: a.acpId })
    }
    const seen = new Set<string>()
    for (const x of sessions.tabs) {
      if (x.host.id === LOCAL || x.acpId !== undefined) continue
      for (const p of x.tmuxPanes ?? []) {
        const k = `${x.host.id}::${p.pane_id}`
        if (p.agent === 'tmux' || p.session_name === QUICK_SESSION || seen.has(k)) continue
        seen.add(k)
        out.push({ id: k, hostId: x.host.id, hostName: x.host.name, paneId: p.pane_id, label: p.session_name, sub: p.agent_label || paneTarget(p), folder: folderOf(p.cwd) || p.session_name, agent: p.agent, state: p.state ?? 'idle' })
      }
    }
    return out.sort((a, b) => stateRank[a.state] - stateRank[b.state] || a.hostName.localeCompare(b.hostName) || a.label.localeCompare(b.label))
  })
  const shownAgents = $derived(opened.allAgents ? agents : agents.slice(0, SHORT))
  /** A host's connections under it in the menu: its shells and session menus. Agents (ACP chats,
   *  tabs in an agent's tmux pane) are under «Agents» only — listed twice before. */
  const hostConns = (hostId: string) =>
    connectionsOf(hostId).filter((x) => {
      if (x.acpId !== undefined) return !agents.some((a) => a.acpId === x.acpId)
      if (!x.tmuxPane || x.choosingSession) return true
      return !agents.some((a) => a.hostId === hostId && a.paneId === x.tmuxPane!.pane_id)
    })

  const go = (fn: () => unknown) => {
    fn()
    ui.drawer = false
  }
  function toTab(x: Tab) {
    go(() => {
      sessions.active = x.key
      sessions.focus = x.key
      ui.screen = 'session'
    })
  }
  const isFront = (x: Tab) => ui.screen === 'session' && sessions.active === x.key
  function openAgent(a: AgentRow) {
    go(() => {
      dropNotice(a.id)
      if (!openAgentTarget(a.hostId, a.paneId)) ui.screen = 'inbox'
    })
  }
  /** Tabs showing an agent (its ACP tab, or tabs inside its tmux pane): what closing it closes. */
  const tabsOf = (a: AgentRow) =>
    a.acpId !== undefined ? [] : sessions.tabs.filter((x) => x.host.id === a.hostId && !x.draft && !x.choosingSession && x.tmuxPane?.pane_id === a.paneId)

  // Right click: a host's connections (new, close one, close all), an agent's (open, close).
  let menu = $state<{ x: number; y: number; items: MenuItem[]; label: string } | null>(null)
  function hostMenu(e: MouseEvent, h: HostView) {
    e.preventDefault()
    const open = connectionsOf(h.id)
    const items: MenuItem[] = [
      h.id === LOCAL ? { label: t('local.open'), icon: SquareTerminal, run: () => go(() => openConnectMenu(h)) } : { label: t('tabs.newConnectionShort'), icon: Server, run: () => go(() => openConnectMenu(h)) },
      ...(open.length ? (['separator'] as MenuItem[]) : []),
      ...open.map((x) => ({ label: t('tabs.closeOne', { name: connectionLabel(x) }), icon: X, danger: true, run: () => void closeSession(x.key) })),
      ...(open.length > 1 ? [{ label: t('host.closeConnections', { n: open.length }), icon: X, danger: true, run: () => void closeHostConnections(h.id) }] : []),
    ]
    menu = { x: e.clientX, y: e.clientY, items, label: h.name }
  }
  function agentMenu(e: MouseEvent, a: AgentRow) {
    e.preventDefault()
    const shown = tabsOf(a)
    const items: MenuItem[] = [
      { label: t('nav.openAgent'), icon: a.acpId !== undefined ? Zap : Bot, run: () => openAgent(a) },
      ...(a.acpId !== undefined || shown.length ? (['separator'] as MenuItem[]) : []),
      ...(a.acpId !== undefined
        ? [{ label: t('session.disconnect'), icon: X, danger: true, run: () => void closeAcpSession(a.acpId!) }]
        : shown.map((x) => ({ label: t('tabs.closeOne', { name: connectionLabel(x) }), icon: X, danger: true, run: () => void closeSession(x.key) }))),
    ]
    menu = { x: e.clientX, y: e.clientY, items, label: a.label }
  }
  /** The last part of a path; nothing for the home folder. */
  function folderOf(dir?: string | null): string {
    const d = (dir ?? '').trim().replace(/\/+$/, '')
    if (!d || d === '~' || /^\/(root|home\/[^/]+)$/.test(d)) return ''
    return d.split('/').pop() ?? ''
  }
  const stateWord = (st?: AgentState) => t(`state.${st ?? 'idle'}` as 'state.idle').toLowerCase()
  /** A connection's second line: what it shows, in words (the agent's state for an agent). */
  function connSub(x: Tab): { text: string; state?: AgentState } {
    if (x.state === 'closed') return { text: t('nav.connEnded') }
    const acp = x.acpId !== undefined ? acpSessions.find((a) => a.acpId === x.acpId) : undefined
    if (acp) return { text: `${stateWord(acp.state)} · ${t('nav.connChat')}`, state: acp.state }
    if (x.choosingSession) return { text: t('nav.connChoosing') }
    if (x.tmuxPane) {
      const st = (x.tmuxPanes ?? []).find((p) => p.pane_id === x.tmuxPane!.pane_id)?.state ?? x.tmuxPane.state
      return { text: `${stateWord(st)} · ${t(x.view === 'chat' ? 'nav.connChat' : 'nav.connTui')}`, state: st }
    }
    return { text: '' } // a shell: its name says it
  }
  const stateColor = (st: AgentState) => (st === 'blocked' || st === 'error' ? 'var(--danger)' : st === 'working' ? 'var(--info)' : st === 'done' ? 'var(--success)' : 'var(--text-3)')
  const hhmm = (at: number) => new Date(at).toLocaleTimeString(ui.lang, { hour: '2-digit', minute: '2-digit' })
  const active = (s?: Screen) => s && (ui.screen === s || (s === 'hosts' && ['session', 'editor'].includes(ui.screen)))
</script>

<nav class="sidebar">
  <button class="vault" onclick={() => (ui.screen = 'sync')} title={vaultPath}>
    <Logo size={30} />
    <span class="vault-name">
      <strong>Omnimea</strong>
      <span class="muted">{vaultName}</span>
    </span>
  </button>

  <div class="middle">
  <ul>
    {#each items as it}
      {@const folds = it.screen === 'hosts' || it.screen === 'inbox'}
      <li class:folds>
        <button class:active={active(it.screen)} onclick={() => navClick(it.screen)} title={t(it.key)}>
          <it.icon size={18} strokeWidth={1.8} />
          <span>{t(it.key)}</span>
          {#if it.count === 'inbox'}{#if inboxAttentionCount() > 0}<span class="count urgent">{inboxAttentionCount()}</span>{:else if agents.length}<span class="count">{agents.length}</span>{/if}{:else if it.count && counts[it.count] !== undefined}<span class="count">{counts[it.count]}</span>{/if}
        </button>
        {#if folds}
          {@const k = it.screen as 'hosts' | 'inbox'}
          <button class="fold-btn" onclick={() => (opened[k] = !opened[k])} aria-expanded={opened[k]} aria-label="{t(opened[k] ? 'nav.collapse' : 'nav.expand')}: {t(it.key)}" title={t(opened[k] ? 'nav.collapse' : 'nav.expand')}>
            {#if opened[k]}<ChevronUp size={16} />{:else}<ChevronDown size={16} />{/if}
          </button>
        {/if}
      </li>
      {#if it.screen === 'hosts' && opened.hosts}
        <li class="sub-list" class:scroll={opened.allHosts}>
          {#each shownHosts as h (h.id)}
            {@const open = hostConns(h.id)}
            <div class="sub-row host-row" oncontextmenu={(e) => hostMenu(e, h)} {...middleCloses(() => connectionsOf(h.id).length && closeHostConnections(h.id))} role="presentation">
              <button class="sub-main" onclick={() => go(() => openConnectMenu(h))} title={h.id === LOCAL ? t('local.open') : t('tabs.newConnection', { host: h.name })}>
                <span class="hdot" style:background={h.id === LOCAL ? 'var(--text-3)' : hostColors[h.color]}></span>
                <span class="sub-name">{h.name}</span>
                {#if open.length}<span class="count" title={t('nav.conns', { n: open.length })}>{open.length}</span>{/if}
              </button>
            </div>
            {#each open as x (x.key)}
              {@const sub = connSub(x)}
              <div class="sub-row conn-row" class:front={isFront(x)} oncontextmenu={(e) => hostMenu(e, h)} {...middleCloses(() => closeSession(x.key))} role="presentation">
                <button class="sub-main" onclick={() => toTab(x)} title="{h.name} · {connectionLabel(x)}">
                  {#if x.acpId !== undefined}<Zap size={13} />{:else if x.tmuxPane && !x.choosingSession}<Bot size={13} />{:else}<SquareTerminal size={13} />{/if}
                  <span class="two">
                    <span class="sub-name" class:ended={x.state === 'closed'}>{connectionLabel(x)}</span>
                    {#if sub.text}<small class="sub-st" style:color={sub.state && sub.state !== 'idle' ? stateColor(sub.state) : null}>{sub.text}</small>{/if}
                  </span>
                </button>
                <button class="x-btn" onclick={() => void closeSession(x.key)} title={t('session.disconnect')} aria-label="{t('session.disconnect')}: {h.name} · {connectionLabel(x)}"><X size={13} /></button>
              </div>
            {/each}
          {:else}
            <p class="sub-empty">{t('nav.noHosts')}</p>
          {/each}
          {#if sortedHosts.length > SHORT}
            <button class="more" onclick={() => (opened.allHosts = !opened.allHosts)}>{opened.allHosts ? t('nav.less') : t('nav.more', { n: sortedHosts.length - SHORT })}</button>
          {/if}
        </li>
      {:else if it.screen === 'inbox' && opened.inbox}
        <li class="sub-list" class:scroll={opened.allAgents}>
          {#each shownAgents as a (a.id)}
            <div class="sub-row agent-row" oncontextmenu={(e) => agentMenu(e, a)} {...middleCloses(() => a.acpId !== undefined && closeAcpSession(a.acpId))} role="presentation">
              <button class="sub-main" onclick={() => openAgent(a)} title="{a.label} · {a.sub} · {a.hostName}">
                <span class="two">
                  <span class="sub-name">{a.folder} · {a.sub}</span>
                  <small class="sub-st"><span style:color={a.state !== 'idle' ? stateColor(a.state) : null}>{stateWord(a.state)}</span> · {a.hostName}</small>
                </span>
              </button>
              {#if a.acpId !== undefined}
                <button class="x-btn" onclick={() => void closeAcpSession(a.acpId!)} title={t('session.disconnect')} aria-label="{t('session.disconnect')}: {a.label}"><X size={13} /></button>
              {/if}
            </div>
          {:else}
            <p class="sub-empty">{t('nav.noAgents')}</p>
          {/each}
          {#if agents.length > SHORT}
            <button class="more" onclick={() => (opened.allAgents = !opened.allAgents)}>{opened.allAgents ? t('nav.less') : t('nav.more', { n: agents.length - SHORT })}</button>
          {/if}
        </li>
      {/if}
    {/each}
  </ul>

  </div>

  {#if agentNotices.list.length}
    <!-- What agents asked for or finished: one click to the agent. -->
    <section class="notices" aria-label={t('nav.notices')}>
      <div class="notices-head">
        <Bell size={13} />
        <span>{t('nav.notices')}</span>
        <button class="clear" onclick={() => (agentNotices.list = [])}>{t('nav.clearNotices')}</button>
      </div>
      {#each agentNotices.list.slice(0, 6) as n (n.id)}
        <div class="notice st-{n.state}">
          <button class="notice-main" onclick={() => go(() => (openNotice(n) || (ui.screen = 'inbox')))}>
            <span class="n-ic">{#if n.state === 'done'}<CheckCircle2 size={14} />{:else}<AlertTriangle size={14} />{/if}</span>
            <span class="n-body">
              <span class="n-top"><strong>{n.label}</strong><span class="n-time">{hhmm(n.at)}</span></span>
              <span class="n-text">{t(n.state === 'done' ? 'nav.noticeDone' : n.state === 'error' ? 'nav.noticeError' : 'nav.noticeBlocked', { host: n.hostName })}{n.text ? ` · ${n.text}` : ''}</span>
            </span>
          </button>
          <button class="x-btn soft" onclick={() => dropNotice(n.id)} aria-label={t('nav.dismiss')} title={t('nav.dismiss')}><X size={12} /></button>
        </div>
      {/each}
      {#if agentNotices.list.length > 6}
        <button class="more" onclick={() => go(() => (ui.screen = 'inbox'))}>{t('nav.more', { n: agentNotices.list.length - 6 })}</button>
      {/if}
    </section>
  {/if}

  <div class="bottom">
    <ul>
      <li class="fold">
        <button onclick={() => ((ui.rail = !ui.rail), (ui.drawer = false))} title={t(ui.rail ? 'nav.unfold' : 'nav.fold')} aria-label={t(ui.rail ? 'nav.unfold' : 'nav.fold')}>
          {#if ui.rail}<PanelLeftOpen size={18} strokeWidth={1.8} />{:else}<PanelLeftClose size={18} strokeWidth={1.8} />{/if}
          <span>{t(ui.rail ? 'nav.unfold' : 'nav.fold')}</span>
        </button>
      </li>
      <li>
        <button class:active={ui.screen === 'sync'} onclick={() => (ui.screen = 'sync')} title={t('nav.sync')}>
          <RefreshCw size={18} strokeWidth={1.8} />
          <span>{t('nav.sync')}</span>
        </button>
      </li>
      <li>
        <button class:active={ui.screen === 'settings'} onclick={() => (ui.screen = 'settings')} title={t('nav.settings')}>
          <Settings size={18} strokeWidth={1.8} />
          <span>{t('nav.settings')}</span>
        </button>
      </li>
    </ul>
    <div class="status">
      <span class="dot ok"></span>
      <button class="vault-file secondary" title={vaultPath} onclick={() => (ui.screen = 'sync')}>{vaultFolder}</button>
      <button class="btn ghost icon" title={t('lock')} aria-label={t('lock')} onclick={lockVault}><Lock size={16} /></button>
    </div>
  </div>
</nav>
{#if menu}<ContextMenu x={menu.x} y={menu.y} items={menu.items} label={menu.label} onclose={() => (menu = null)} />{/if}

<style>
  .sidebar {
    width: 232px;
    flex: none;
    display: flex;
    flex-direction: column;
    background: var(--sidebar);
    border-right: 1px solid var(--border);
    padding: var(--space-3) var(--space-2);
  }
  .vault {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2);
    margin-bottom: var(--space-4);
    border: 0;
    border-radius: var(--radius-md);
    background: transparent;
    cursor: pointer;
    text-align: left;
  }
  .vault:hover {
    background: var(--surface-2);
  }
  .vault-name {
    flex: 1;
    display: flex;
    flex-direction: column;
    line-height: 1.25;
  }
  .vault-name strong {
    font-weight: 600;
  }
  .vault-name .muted {
    font-size: var(--font-size-sm);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li button {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    height: 34px;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    text-align: left;
  }
  li button:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  li button.active {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    color: var(--text);
  }
  li button.active :global(svg) {
    color: var(--accent);
  }
  li:not(.sub-list) > button > span:first-of-type {
    flex: 1;
  }
  .count {
    font-size: var(--font-size-xs);
    color: var(--text-3);
  }
  .bottom {
    margin-top: auto;
    flex: none;
  }
  /* The lists can grow: the middle scrolls, the bottom stays. */
  .middle {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
    margin-bottom: var(--space-2);
  }
  li.folds {
    position: relative;
  }
  li.folds > button:first-child {
    padding-right: 40px;
  }
  .fold-btn {
    position: absolute;
    top: 50%;
    right: 2px;
    transform: translateY(-50%);
    display: grid;
    place-items: center;
    width: 30px !important;
    height: 30px !important;
    padding: 0 !important;
    border-radius: var(--radius-sm);
    color: var(--text-2) !important;
  }
  .fold-btn:hover {
    color: var(--text) !important;
  }
  .sub-list {
    margin: 2px 0 6px 18px;
    padding-left: 8px;
    border-left: 1px solid var(--border);
  }
  .sub-list.scroll {
    max-height: 300px;
    overflow-y: auto;
  }
  .sub-row {
    display: flex;
    align-items: center;
    border-radius: var(--radius-sm);
  }
  .sub-row:hover {
    background: var(--surface-2);
  }
  .sub-row.front {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  li .sub-main {
    flex: 1;
    min-width: 0;
    height: 28px;
    gap: 8px;
    padding: 0 6px;
    font-size: var(--font-size-sm);
  }
  li .sub-main:hover {
    background: none;
  }
  .conn-row .sub-main {
    height: 38px;
    padding-left: 14px;
    color: var(--text-2);
  }
  .agent-row .sub-main {
    height: 40px;
  }
  .two {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 1.25;
  }
  .sub-st {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-3);
    font-size: var(--font-size-xs);
  }
  .conn-row .sub-main:hover,
  .conn-row.front .sub-main {
    color: var(--text);
  }
  .sub-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub-name.ended {
    text-decoration: line-through;
  }
  .hdot {
    width: 8px;
    height: 8px;
    flex: none;
    border-radius: 2px;
  }
  /* The red ×: closes that connection (a shell, tmux or ACP). */
  .sidebar .x-btn {
    flex: none;
    border: 0;
    background: none;
    cursor: pointer;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    padding: 0;
    margin-right: 2px;
    border-radius: var(--radius-sm);
    color: var(--danger);
    opacity: 0.75;
  }
  .sidebar .x-btn:hover,
  .sidebar .x-btn:focus-visible {
    opacity: 1;
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger);
  }
  .sidebar .x-btn.soft {
    color: var(--text-3);
  }
  .sidebar .more {
    display: block;
    width: auto;
    border: 0;
    background: none;
    cursor: pointer;
    height: 24px;
    padding: 0 6px;
    color: var(--accent);
    font-size: var(--font-size-xs);
  }
  .sub-empty {
    margin: 4px 6px;
    color: var(--text-3);
    font-size: var(--font-size-xs);
  }
  /* Outside the scrolled lists: always in sight, scrolled on its own when long. */
  .notices {
    flex: none;
    max-height: calc(var(--app-h, 100dvh) * 0.34);
    overflow-y: auto;
    margin: 0 0 var(--space-2);
    padding-top: var(--space-2);
    border-top: 1px solid var(--border);
  }
  .notices-head {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 var(--space-3) 4px;
    color: var(--text-2);
    font-size: var(--font-size-xs);
    font-weight: 600;
  }
  .notices-head .clear {
    margin-left: auto;
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-3);
    font: inherit;
    font-weight: 400;
    cursor: pointer;
  }
  .notices-head .clear:hover {
    color: var(--text);
  }
  .notice {
    display: flex;
    align-items: flex-start;
    margin: 0 0 2px;
    border-radius: var(--radius-sm);
  }
  .notice:hover {
    background: var(--surface-2);
  }
  .notice .x-btn {
    margin-top: 4px;
  }
  .notice-main {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 8px;
    padding: 5px 6px 5px var(--space-3);
    border: 0;
    background: none;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .n-ic {
    flex: none;
    margin-top: 1px;
    color: var(--danger);
  }
  .st-done .n-ic {
    color: var(--success);
  }
  .n-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .n-top {
    display: flex;
    gap: 6px;
    font-size: var(--font-size-sm);
  }
  .n-top strong {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
  }
  .n-time {
    flex: none;
    color: var(--text-3);
    font-size: var(--font-size-xs);
  }
  .n-text {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    color: var(--text-2);
    font-size: var(--font-size-xs);
  }
  .status {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-top: 1px solid var(--border);
    font-size: var(--font-size-sm);
  }
  .vault-file {
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .status .vault-file {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Folded: a rail of icons (names on hover); the tab strip's menu button slides the whole menu in
     over the screen, as on phones. */
  :global(.window.rail:not(.drawer)) .sidebar {
    width: 56px;
    padding-left: 6px;
    padding-right: 6px;
  }
  :global(.window.rail:not(.drawer)) .sidebar :is(.vault-name, li span, .status .vault-file, .status .dot, .fold-btn, .sub-list, .notices) {
    display: none;
  }
  :global(.window.rail:not(.drawer)) .sidebar :is(li button, .vault) {
    justify-content: center;
    padding: 0;
  }
  :global(.window.rail:not(.drawer)) .status {
    justify-content: center;
    padding: var(--space-2) 0;
  }
  :global(.window.rail.drawer) .sidebar {
    position: fixed;
    inset: 0 auto 0 0;
    z-index: 50;
  }
  /* Phones: a menu that slides in over the screen (Tabs has its button). */
  @media (max-width: 720px) {
    .sidebar {
      position: fixed;
      inset: 0 auto 0 0;
      z-index: 50;
      width: min(280px, calc(var(--app-w, 100vw) * 0.85));
      transform: translateX(-100%);
      transition: transform 0.2s;
    }
    :global(.window.drawer) .sidebar {
      transform: none;
    }
    li button {
      height: 44px;
    }
    .fold-btn {
      width: 44px !important;
      height: 44px !important;
    }
    li.folds > button:first-child {
      padding-right: 50px;
    }
    li .sub-main {
      height: 44px;
    }
    .conn-row .sub-main,
    .agent-row .sub-main {
      height: 48px;
    }
    .sidebar .x-btn {
      width: 40px;
      height: 40px;
    }
    .fold {
      display: none;
    }
  }
  /* A low window: the menu scrolls as one, so the lists, the notices and the bottom all stay reachable. */
  @media (max-height: 620px) {
    .sidebar {
      overflow-y: auto;
    }
    .middle {
      flex: none;
      overflow: visible;
    }
    .notices {
      max-height: none;
      overflow: visible;
    }
    .bottom {
      margin-top: var(--space-2);
    }
  }
  /* The page colour on the alert colour: reads in every theme (dark's red is a light one). */
  .count.urgent {
    min-width: 18px;
    padding: 1px 5px;
    border-radius: var(--radius-pill);
    background: var(--danger);
    color: var(--bg);
    font-weight: 700;
    line-height: 16px;
    text-align: center;
  }
</style>
