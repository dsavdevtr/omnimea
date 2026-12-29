<script lang="ts">
  import KeyRow from '../components/KeyRow.svelte'
  import { GitFork, Pencil, Target, AlarmClock,
    ArrowRightLeft, Check, Columns2, Cpu, EllipsisVertical, FolderOpen, GitBranch, Grid2x2, History, LayoutPanelLeft, MessageSquareText, Palette, Plus, RotateCw, Route, Rows2, Search, ShieldAlert, ShieldCheck,
    LayoutList, LoaderCircle, ScrollText, SquareCode, SquareTerminal, Trash2, Unplug, X,
  } from '@lucide/svelte'
  import AgentChat from '../components/AgentChat.svelte'
  import ArtifactViewer from '../components/ArtifactViewer.svelte'
  import { openRemoteExternally, openRemoteFile, openViewInEditor, remoteFile } from '../remotefile.svelte'
  import PaneUsage from '../components/PaneUsage.svelte'
  import UsageRings from '../components/UsageRings.svelte'
  import { chatBars } from '../chatbar.svelte'
  import { api, mobile, type HostView } from '../api'
  import ContextMenu, { type MenuItem } from '../components/ContextMenu.svelte'
  import { hostColors } from '../design/tokens'
  import RemotePanel from '../components/RemotePanel.svelte'
  import ThemePanel from '../components/ThemePanel.svelte'
  import SearchPanel from '../components/SearchPanel.svelte'
  import SnippetsPanel from '../components/SnippetsPanel.svelte'
  import HistoryPanel from '../components/HistoryPanel.svelte'
  import Terminal from '../components/Terminal.svelte'
  import { t } from '../i18n'
  import { panes as filePanes } from '../files.svelte'
  import { menu } from '../hints.svelte'
  import {
    LOCAL, MAX_PANES, PARSER_CHAT, acpSessionOf, blurTerminal, chooseStandardCli, closeSession, colorsFor, discoverHostAcp, discoverTmux, focused, listAt,
    openAgentSession, openBeside, openSessionChoice, panesOf, pickHint, saveHostView, selectTmuxPane, sessions, switchToHostSshTab, syncCliToPane, type Layout,
    reconnectTab,
  } from '../sessions.svelte'
  import { cssPx, registerBackHandler, ui, type Side } from '../state.svelte'

  const tab = $derived(sessions.tabs.find((x) => x.key === sessions.active))
  $effect(() => {
    // Registered as the file opens: "back" closes it before what it was opened from.
    if (remoteFile.view) return registerBackHandler(() => ((remoteFile.view = null), true))
  })
  $effect(() => () => void (remoteFile.view = null))
  // Up to four panes in the tab: the one in focus gets the panels, the key row and the header.
  const panes = $derived(tab ? panesOf(tab.key) : [])
  const cur = $derived(focused() ?? tab)
  let hosts = $state<HostView[]>([])
  const names = $derived(Object.fromEntries(hosts.map((h) => [h.id, h.name])))
  api.hosts().then((hs) => (hosts = hs)).catch(() => {})
  let layoutMenu = $state<{ x: number; y: number } | null>(null)
  const layouts: [Layout, string, typeof Columns2][] = [
    ['cols', 'panes.cols', Columns2],
    ['rows', 'panes.rows', Rows2],
    ['grid', 'panes.grid', Grid2x2],
  ]
  const paneItems = (): MenuItem[] => {
    const full = panes.length >= MAX_PANES
    const add = (h: HostView) => () => void openBeside(h)
    return [
      {
        label: full ? t('panes.full', { n: MAX_PANES }) : t('panes.add'),
        icon: Plus,
        disabled: full,
        items: [{ label: t('panes.sameHost', { host: cur!.host.name }), run: add(cur!.host) }, 'separator', ...hosts.filter((h) => h.id !== cur!.host.id).map((h) => ({ label: h.name, run: add(h) }))],
      },
      'separator',
      ...layouts.map(([l, key, icon]) => ({
        label: t(key as 'panes.cols'),
        icon: (tab!.layout ?? 'cols') === l && panes.length > 1 ? Check : icon,
        disabled: panes.length < 2,
        run: () => (tab!.layout = l),
      })),
      // Closing the connection is on the tab and the host (right click, the red ×), not here.
      ...(cur && cur.parent !== undefined ? (['separator', { label: t('panes.close'), icon: X, run: () => closeSession(cur.key) }] as MenuItem[]) : []),
    ]
  }
  // A pane's colour: none, then each host colour in turn.
  const nextColor = (c?: number) => (c === undefined ? 0 : c + 1 >= hostColors.length ? undefined : c + 1)
  // Each pane's frame takes its own terminal's background (hosts can have their own schemes).
  const bgOf = (key: number) => (void [ui.theme, ui.accent, ui.termScheme], colorsFor(key).background)
  // Touch screens get the row of keys their keyboard lacks.
  const touch = matchMedia('(pointer: coarse)').matches
  // The row of keys: phones and tablets. A desktop, or a laptop with a touch screen, has its keys
  // (and a mouse): no row there.
  const keysRow = mobile || (touch && !matchMedia('(any-pointer: fine)').matches)
  const toggle = (s: Side) => (ui.side = ui.side === s ? '' : s)
  let lastChatKey = ''
  $effect(() => {
    const viewKey = cur ? `${cur.key}:${cur.view}:${cur.tmuxPane?.pane_id ?? ''}` : ''
    if (viewKey !== lastChatKey) {
      lastChatKey = viewKey
      if (cur?.view === 'chat' && (ui.side === 'themes' || touch)) {
        ui.side = ''
      }
    }
  })

  const agentCount = $derived((cur?.tmuxPanes ?? []).filter((p) => p.agent !== 'tmux').length)
  const tmuxTotal = $derived((cur?.tmuxPanes ?? []).length)

  // Predictable Back gesture when in Standard CLI mode: Back #1 -> Session Choice Screen, Back #2 -> Hosts!
  $effect(() =>
    registerBackHandler(() => {
      const c = cur
      if (!c || c.host.id === LOCAL || c.acpId !== undefined) return false
      if (c.view === 'cli' && !c.choosingSession) {
        openSessionChoice(c.key)
        return true
      }
      return false
    }),
  )

  /** From the chat back to the CLI: into the agent's TUI when the chat had a pane (works while the
   *  connection is down too: the CLI goes into the pane once it is back). */
  function chatToCli(p: NonNullable<typeof cur>) {
    p.view = 'cli'
    p.choosingSession = false
    if (p.tmuxPane) {
      saveHostView(p.host.id, { mode: 'tmux', view: 'cli', sessionName: p.tmuxPane.session_name, paneId: p.tmuxPane.pane_id })
      void syncCliToPane(p.key, p.tmuxPane)
    } else saveHostView(p.host.id, { mode: 'cli', view: 'cli' })
  }

  function toggleChatView() {
    if (!cur || cur.host.id === LOCAL) return
    if (cur.view === 'chat') {
      if (cur.choosingSession) {
        chooseStandardCli(cur.key)
      } else {
        chatToCli(cur)
      }
    } else {
      blurTerminal(cur.key)
      if (ui.side === 'themes' || touch) ui.side = ''
      cur.view = 'chat'
      if (!cur.tmuxPane) {
        cur.choosingSession = true
      } else {
        cur.choosingSession = false
        saveHostView(cur.host.id, { mode: 'tmux', view: 'chat', chatBeta: true, sessionName: cur.tmuxPane.session_name, paneId: cur.tmuxPane.pane_id })
      }
      if (cur.state === 'open') {
        void discoverTmux(cur.key)
        void discoverHostAcp(cur.key)
      }
    }
  }
  // `bar`: on a phone's toolbar row; the others are in its ⋯ (the desktop has them all on the strip).
  const tools = [
    { side: 'files' as const, icon: FolderOpen, label: () => t('session.files'), bar: true },
    { side: 'search' as const, icon: Search, label: () => t('find.title'), bar: true },
    { side: 'snippets' as const, icon: SquareCode, label: () => t('session.snippets'), bar: false },
    { side: 'history' as const, icon: History, label: () => t('panel.history'), bar: false },
    { side: 'themes' as const, icon: Palette, label: () => t('theme.title'), bar: true },
  ]

  // The chat's rings and ⋯ items, when the tab in focus shows a chat (not its session choice).
  const bar = $derived(cur && !cur.choosingSession ? chatBars[cur.key] : undefined)
  let winW = $state(window.innerWidth)
  const narrow = $derived(winW <= 720)
  let moreMenu = $state<{ x: number; y: number } | null>(null)
  function moreItems(at: { x: number; y: number }): MenuItem[] {
    const b = bar
    const chat: MenuItem[] = b
      ? [
          { label: t('agent.model'), hint: b.model ? t('agent.modelChange', { model: b.model }) : undefined, icon: Cpu, disabled: !b.canInteract, run: b.openModel },
          ...(b.options ? [{ label: t('agent.options'), hint: b.options.summary, icon: ShieldCheck, disabled: !b.canInteract, run: b.options.open }] : []),
          ...(b.goal ? [{ label: t('agent.goalSet'), hint: t('agent.goalHint'), icon: Target, disabled: !b.canInteract, run: b.goal }] : []),
          ...(b.fork ? [{ label: t('agent.fork'), hint: t('agent.forkHint'), icon: GitFork, disabled: !b.canInteract, run: b.fork }] : []),
          ...(b.rename ? [{ label: t('agent.renameChat'), icon: Pencil, disabled: !b.canInteract, run: b.rename }] : []),
          { label: t('agent.handoff'), hint: t('agent.handoffMenuHint'), icon: ArrowRightLeft, disabled: !b.canInteract, run: b.handoff },
          { label: t('agent.gitDiff'), hint: t('agent.gitHint'), icon: GitBranch, disabled: !b.canInteract, run: b.gitDiff },
          { label: t('agent.artifacts'), hint: t('agent.artifactsHint'), icon: FolderOpen, run: b.artifacts },
          ...(b.wake ? [{ label: b.wakeSet ? t('wake.cancelSet', { when: b.wakeSet }) : t('wake.later'), hint: b.wakeSet ? undefined : t('wake.menuHint'), icon: AlarmClock, run: () => b.wake?.() }] : []),
          ...(b.nudge ? [{ label: t('nudge.menu'), hint: t('nudge.menuHint'), icon: AlarmClock, run: b.nudge }] : []),
        ]
      : []
    const phone: MenuItem[] = narrow
      ? [
          ...tools.filter((x) => !x.bar).map((x) => ({ label: x.label(), icon: x.icon, run: () => toggle(x.side) })),
          ...(tab && !tab.draft ? [{ label: t('panes.title'), icon: LayoutPanelLeft, run: () => (layoutMenu = at) }] : []),
        ]
      : []
    const log: MenuItem[] =
      tab && tab.host.id !== LOCAL
        ? [{ label: t('connlog.menu'), hint: t('connlog.menuHint'), icon: ScrollText, run: () => (ui.connLog = { id: tab.host.id, name: tab.host.name }) }]
        : []
    const danger: MenuItem[] = [
      ...(b?.canClear ? [{ label: t('agent.clearChat'), icon: Trash2, danger: true, run: b.clear }] : []),
      ...(narrow && tab && !tab.draft ? [{ label: t('session.disconnect'), icon: Unplug, danger: true, run: () => void closeSession(tab.key) }] : []),
    ]
    const groups = [phone, chat, log].filter((g) => g.length)
    const out: MenuItem[] = groups.flatMap((g, i) => (i ? ['separator' as const, ...g] : g))
    return danger.length ? [...out, ...(out.length ? (['separator'] as MenuItem[]) : []), ...danger] : out
  }
</script>

<svelte:window bind:innerWidth={winW} />

{#if tab}
  {@const c = cur ?? tab}
  <div class="session">
    <!-- One toolbar row: CLI/chat, files, search, palette, the usage
         rings, ⋯ for the rest. The host is named on the tab group above, not here. -->
    <header>
      {#if c.host.prod}<span class="prod-label">{t('session.prod')}</span>{/if}
      {#if c.host.jump.length}
        <span class="chain muted"><Route size={14} />{[...c.host.jump.map((j) => names[j] ?? j), c.host.name].join(' → ')}</span>
      {/if}
      {#if c.state === 'connecting'}<span class="muted">{t('session.connecting')}</span>{/if}
      {#if c.state === 'closed'}
        <button class="btn ghost" onclick={() => reconnectTab(c.key)}><RotateCw size={16} />{t('session.reconnect')}</button>
      {/if}
      {#if c.host.id !== LOCAL && c.acpId !== undefined}
        <button
          class="btn ghost agent-toggle"
          onclick={() => switchToHostSshTab(c.host.id, undefined, 'cli')}
          title={t('agent.acpToHostCli')}
        >
          <SquareTerminal size={16} />
          <span class="toggle-lbl">CLI</span>
        </button>
      {:else if c.host.id !== LOCAL}
        {#if c.view !== 'chat' && !c.choosingSession}
          <button class="btn ghost sessions-btn" class:has-agents={agentCount > 0} onclick={() => openSessionChoice(c.key)} title={t('agent.sessions')}>
            <LayoutList size={16} />
            <span class="toggle-lbl">{t('agent.sessions')}</span>
            {#if agentCount > 0}
              <span class="agent-badge">{agentCount}</span>
            {:else if tmuxTotal > 0}
              <span class="agent-badge muted-b">{tmuxTotal}</span>
            {/if}
          </button>
        {/if}
        {#if (PARSER_CHAT || c.view === 'chat') && !c.draft}
        <button
          class="btn agent-toggle"
          class:primary={c.view === 'chat'}
          class:ghost={c.view !== 'chat'}
          onclick={toggleChatView}
          title={c.view === 'chat' ? t('agent.toCli') : t('agent.chatBetaHint')}
          aria-pressed={c.view === 'chat'}
        >
          {#if c.view === 'chat'}
            <SquareTerminal size={16} />
            <span class="toggle-lbl">CLI</span>
          {:else}
            <MessageSquareText size={16} />
            <span class="toggle-lbl">{t('agent.chatShort')}</span>
            <span class="beta">β</span>
          {/if}
        </button>
        {/if}
      {/if}
      {#each tools.filter((x) => x.bar && (x.side !== 'files' || c.host.id !== LOCAL)) as x (x.side)}
        <button class="btn ghost icon phone" class:on={ui.side === x.side} onclick={() => toggle(x.side)} aria-label={x.label()} title={x.label()}><x.icon size={20} /></button>
      {/each}
      <span class="spacer"></span>
      {#if bar}
        <span class="pane-usage"><UsageRings usage={bar.usage} probing={bar.probing} onRefresh={bar.refreshUsage} /></span>
      {:else if c.host.id !== LOCAL && c.acpId === undefined && c.view === 'cli' && c.tmuxPane && ['claude', 'codex', 'antigravity'].includes(c.tmuxPane.agent)}
        {#key c.key}<PaneUsage tabKey={c.key} pane={c.tmuxPane} />{/key}
      {/if}
      {#if !tab.draft}
      <button
        class="btn ghost wide"
        class:on={panes.length > 1}
        aria-haspopup="menu"
        onclick={(e) => {
          const b = e.currentTarget.getBoundingClientRect()
          layoutMenu = { x: b.left, y: b.bottom + 4 }
        }}
      ><LayoutPanelLeft size={16} /><span class="label">{panes.length > 1 ? t('panes.n', { n: panes.length }) : t('panes.title')}</span></button>
      <!-- Closing is as easy as opening: the tab's × is small on a phone and off-screen with many tabs. -->
      <button class="btn ghost icon disconnect wide" title={t('session.disconnect')} aria-label={t('session.disconnect')} onclick={() => void closeSession(tab!.key)}><Unplug size={16} /></button>
      {/if}
      {#if narrow || bar}
        <button
          class="btn ghost icon more-btn"
          aria-haspopup="menu"
          aria-label={t('session.more')}
          title={t('session.more')}
          onclick={(e) => {
            const b = e.currentTarget.getBoundingClientRect()
            moreMenu = { x: b.right, y: b.bottom + 4 }
          }}
        ><EllipsisVertical size={20} /></button>
      {/if}
    </header>
    {#if moreMenu}
      <ContextMenu x={moreMenu.x} y={moreMenu.y} items={moreItems(moreMenu)} label={t('session.more')} onclose={() => (moreMenu = null)} />
    {/if}
    {#if layoutMenu}
      <ContextMenu x={layoutMenu.x} y={layoutMenu.y} items={paneItems()} label={t('panes.title')} onclose={() => (layoutMenu = null)} />
    {/if}

    {#if c.keyChanged}
      <div class="key-changed" role="alert">
        <ShieldAlert size={18} />
        <span>{t('session.keyChanged')}</span>
        <button class="btn" onclick={() => (ui.screen = 'known')}>{t('nav.known')}</button>
      </div>
    {/if}

    <!-- A slow network: something moves while the server is reached or its sessions are listed. -->
    {#if c.state === 'connecting' || (c.choosingSession && c.state === 'open' && !c.tmuxChecked)}
      <div class="loading-bar" role="progressbar" aria-label={t('session.connecting')}></div>
    {/if}
    <!-- The step a connection is at, in a terminal (the agent views say it themselves). -->
    {#if c.state === 'connecting' && c.stage && c.view !== 'chat' && !c.choosingSession}
      <div class="conn-stage" role="status">
        <LoaderCircle size={14} class="spin" /><span>{c.stage}</span>
        <button class="btn ghost small" onclick={() => (ui.connLog = { id: c.host.id, name: c.host.name })}><ScrollText size={13} />{t('connlog.open')}</button>
      </div>
    {/if}
    <div class="body">
      <div class="panes {panes.length > 1 ? (tab.layout ?? 'cols') : 'one'}" data-n={panes.length}>
        {#each panes as p (p.key)}
          <section
            class="pane"
            class:focus={panes.length > 1 && p.key === c.key}
            style:--pane={p.color === undefined ? 'transparent' : hostColors[p.color]}
            aria-label={p.host.name}
            onpointerdown={() => (sessions.focus = p.key)}
            onfocusin={() => (sessions.focus = p.key)}
          >
            {#if panes.length > 1}
              <div class="pane-head">
                <button class="pane-color" style:background={p.color === undefined ? 'var(--surface-2)' : hostColors[p.color]} onclick={() => (p.color = nextColor(p.color))} aria-label="{t('panes.color')} {p.host.name}"></button>
                <span class="pane-name">{p.host.name}</span>
                {#if p.state === 'connecting'}<span class="muted">· {t('session.connecting')}</span>{/if}
                {#if p.state === 'closed'}<button class="btn ghost small" onclick={() => reconnectTab(p.key)}><RotateCw size={13} />{t('session.reconnect')}</button>{/if}
                <span class="spacer"></span>
                <button class="btn ghost icon close" onclick={() => closeSession(p.key)} aria-label="{t('panes.closeOne')} {p.host.name}" title={t('panes.closeOne')}><X size={16} /></button>
              </div>
            {/if}
            {#if p.acpId === undefined}
              <div class="term-frame" class:prod={p.host.prod} class:hidden={p.view === 'chat' || !!p.choosingSession} style:background={bgOf(p.key)}>
                <Terminal tabKey={p.key} />
                {#if menu.key === p.key && p.view !== 'chat'}
                  {@const k = p.key}
                  {@const at = listAt(k)}
                  <ul class="hints" role="listbox" aria-label={t('session.hints')} style:left={at && cssPx(at.left)} style:top={at?.top !== undefined ? cssPx(at.top) : null} style:bottom={at ? (at.bottom !== undefined ? cssPx(at.bottom) : 'auto') : null}>
                    {#each menu.items as h, i}
                      <li><button class="mono" class:sel={i === menu.sel} role="option" aria-selected={i === menu.sel} onmousedown={(e) => (e.preventDefault(), pickHint(k, h))}>{h.label}</button></li>
                    {/each}
                  </ul>
                {/if}
              </div>
            {/if}
            {#if p.view === 'chat' || p.acpId !== undefined || p.choosingSession}
              <div class="chat-frame">
                <AgentChat
                  tab={p}
                  onSwitchCli={() => {
                    if (p.acpId !== undefined) {
                      switchToHostSshTab(p.host.id, undefined, 'cli')
                    } else if (p.choosingSession) {
                      chooseStandardCli(p.key)
                    } else {
                      chatToCli(p)
                    }
                  }}
                  onReconnect={() => reconnectTab(p.key)}
                  onRefreshPanes={async () => {
                    const targetKey = p.sshParentKey ?? p.key
                    const [list] = await Promise.all([discoverTmux(targetKey), discoverHostAcp(targetKey)])
                    return list
                  }}
                  onSelectPane={(pane) => {
                    if (p.acpId !== undefined) {
                      switchToHostSshTab(p.host.id, pane, 'chat')
                    } else {
                      selectTmuxPane(p.key, pane, 'chat')
                    }
                  }}
                  onOpenTui={(pane) => {
                    if (p.acpId !== undefined) {
                      switchToHostSshTab(p.host.id, pane, 'cli')
                    } else {
                      selectTmuxPane(p.key, pane, 'cli')
                    }
                  }}
                />
              </div>
            {/if}
          </section>
        {/each}
      </div>

      {#if ui.side === 'files' && c.host.id !== LOCAL}
        {#key c.key}<RemotePanel tabKey={c.key} host={c.host} ready={c.state === 'open' || !!filePanes[c.key]} />{/key}
      {:else if ui.side === 'search'}
        {#key c.key}<SearchPanel tabKey={c.key} />{/key}
      {:else if ui.side === 'snippets'}
        <SnippetsPanel />
      {:else if ui.side === 'history'}
        {#key c.key}<HistoryPanel tabKey={c.key} host={c.host} />{/key}
      {:else if ui.side === 'themes'}
        <ThemePanel tab={c} />
      {/if}
      <div class="strip" role="toolbar" aria-orientation="vertical" aria-label={t('session.tools')}>
        {#each tools.filter((x) => x.side !== 'files' || c.host.id !== LOCAL) as x (x.side)}
          <button class:on={ui.side === x.side} onclick={() => toggle(x.side)} title={x.label()} aria-label={x.label()} aria-pressed={ui.side === x.side}><x.icon size={18} /></button>
        {/each}
      </div>
    </div>

    {#if keysRow && c.view !== 'chat'}<KeyRow tabKey={c.key} />{/if}
    <!-- The terminal's encoding and size: nothing to do with a chat shown in its place. -->
    <footer class="mono muted" class:hidden={c.view === 'chat' || !!c.choosingSession}>
      <span>UTF-8</span><span>xterm-256color</span><span>{c.cols}×{c.rows}</span>
    </footer>
  </div>
{:else}
  <div class="empty">
    <SquareTerminal size={40} class="muted" />
    <h2>{t('session.empty')}</h2>
    <p class="muted">{t('session.pick')}</p>
    <button class="btn accent" onclick={() => (ui.screen = 'hosts')}>{t('nav.hosts')}</button>
  </div>
{/if}

{#if remoteFile.view}
  {@const v = remoteFile.view}
  <!-- A document's links are from its own folder; a file it only mentions may be from the agent's. -->
  {@const dir = v.path.replace(/\/[^/]*$/, '') || '/'}
  <ArtifactViewer
    path={v.path}
    content={v.content}
    loading={v.loading}
    error={v.error}
    cwd={dir}
    onClose={() => (remoteFile.view = null)}
    onOpenPath={(ref) => {
      const rest = ref.resolved.startsWith(`${dir}/`) ? ref.resolved.slice(dir.length) : ''
      void openRemoteFile(v.key, rest && v.cwd !== dir ? { ...ref, alt: [...(ref.alt ?? []), `${v.cwd.replace(/\/+$/, '')}${rest}`] } : ref, v.cwd)
    }}
    onOpenExternal={() => void openRemoteExternally(v.key, [v.path])}
    onOpenInEditor={openViewInEditor}
  />
{/if}

<style>
  .conn-stage {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px var(--space-3);
    font-size: var(--font-size-sm);
    color: var(--text-2);
    border-bottom: 1px solid var(--border);
  }
  .conn-stage span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .session {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 48px;
    padding: 0 var(--space-4);
    border-bottom: 1px solid var(--border);
  }
  .chain {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-left: var(--space-2);
  }
  .spacer {
    flex: 1;
  }
  header .btn.on {
    color: var(--accent);
  }
  .body {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .term-frame {
    position: relative;
    flex: 1;
    min-width: 0;
    margin: var(--space-2);
    border-radius: var(--radius-md);
    overflow: hidden;
  }
  .hints {
    position: absolute;
    left: 12px;
    bottom: 12px;
    z-index: 5;
    min-width: 320px;
    max-width: calc(100% - 24px);
    max-height: 50%;
    overflow-y: auto;
    margin: 0;
    padding: 4px;
    list-style: none;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--elevated);
    box-shadow: var(--shadow);
  }
  .hints button {
    display: block;
    width: 100%;
    padding: 4px 8px;
    border: 0;
    border-radius: 4px;
    background: none;
    color: var(--text);
    font-size: var(--font-size-sm);
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
  }
  .hints button.sel,
  .hints button:hover {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
  }
  .panes {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: grid;
    gap: var(--space-2);
    padding: var(--space-2);
  }
  .panes.one {
    padding: 0;
  }
  .panes.cols {
    grid-auto-flow: column;
    grid-auto-columns: minmax(0, 1fr);
  }
  .panes.rows {
    grid-auto-rows: minmax(0, 1fr);
  }
  .panes.grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    grid-auto-rows: minmax(0, 1fr);
  }
  /* Three in a grid: the third takes the whole bottom row. */
  .panes.grid[data-n='3'] .pane:nth-child(3) {
    grid-column: span 2;
  }
  .pane {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-md);
  }
  .panes:not(.one) .pane {
    border: 1px solid var(--border);
  }
  .pane.focus {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .pane:not(.focus) .pane-name {
    font-weight: 500;
    color: var(--text-2);
  }
  .pane .term-frame,
  .pane .chat-frame {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .term-frame.hidden {
    display: none;
  }
  .agent-toggle,
  .sessions-btn {
    gap: 6px;
    height: 30px;
    padding: 0 10px;
    font-weight: 500;
    border: 1px solid var(--border);
  }
  .agent-toggle .beta {
    color: var(--accent);
    font-weight: 700;
    font-size: 11px;
  }
  .sessions-btn.has-agents {
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
  }
  .agent-badge {
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: 999px;
    background: var(--accent);
    color: var(--bg);
    font-size: 11px;
    font-weight: 700;
    display: inline-grid;
    place-items: center;
  }
  .agent-badge.muted-b {
    background: var(--surface-2);
    color: var(--text-2);
  }
  .panes:not(.one) .term-frame {
    margin: 4px;
  }
  .pane-head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 30px;
    padding: 0 4px 0 8px;
    border-bottom: 1px solid var(--border);
    border-left: 4px solid var(--pane);
    border-top-left-radius: var(--radius-md);
    background: color-mix(in srgb, var(--pane) 22%, transparent);
    font-size: var(--font-size-sm);
  }
  .pane-name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pane-color {
    width: 14px;
    height: 14px;
    flex: none;
    border: 1px solid var(--border-strong);
    border-radius: 50%;
    cursor: pointer;
  }
  .btn.small {
    height: 24px;
    padding: 0 6px;
    font-size: var(--font-size-xs);
  }
  .btn.icon.close {
    width: 28px;
    height: 28px;
  }
  .btn.icon.small {
    width: 24px;
    padding: 0;
  }
  .strip {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: var(--space-2) 6px;
    border-left: 1px solid var(--border);
  }
  .strip button {
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .strip button:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .strip button.on {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
  }
  header .phone {
    display: none;
  }
  .term-frame.prod {
    box-shadow: inset 0 0 0 2px var(--danger);
  }
  .prod-label {
    padding: 2px 8px;
    border-radius: var(--radius-pill);
    background: color-mix(in srgb, var(--danger) 16%, transparent);
    color: var(--danger);
    font-size: var(--font-size-xs);
    font-weight: 600;
    white-space: nowrap;
  }
  /* No room for it there, and the tab says PROD. */
  @media (max-width: 720px) {
    .prod-label {
      display: none;
    }
  }
  .key-changed {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin: var(--space-2) var(--space-2) 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger);
    font-size: var(--font-size-sm);
  }
  .key-changed span {
    flex: 1;
  }
  .empty {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
  }
  .empty h2 {
    margin: var(--space-2) 0 0;
    font-size: var(--font-size-xl);
    font-weight: 600;
  }
  .empty p {
    margin: 0 0 var(--space-3);
  }
  footer {
    display: flex;
    gap: var(--space-4);
    height: 26px;
    align-items: center;
    padding: 0 var(--space-4);
    border-top: 1px solid var(--border);
    font-size: var(--font-size-xs);
  }
  footer.hidden {
    display: none;
  }
  /* Phones: terminals and the files panel one under another, buttons without words. */
  @media (max-width: 720px) {
    .sessions-btn .toggle-lbl {
      display: none;
    }
    header {
      padding: 0 var(--space-2) 0 var(--space-3);
    }
    header .label,
    .chain,
    footer,
    .strip {
      display: none;
    }
    header .phone {
      display: grid;
    }
    header .wide {
      display: none;
    }
    .body {
      flex-direction: column;
    }
    .term-frame {
      margin: var(--space-1, 4px);
    }
    .panes.cols,
    .panes.grid {
      grid-auto-flow: row;
      grid-template-columns: none;
      grid-auto-rows: minmax(0, 1fr);
    }
    .panes.grid[data-n='3'] .pane:nth-child(3) {
      grid-column: auto;
    }
    .hints {
      min-width: 0;
    }
  }
  /* Disconnect never shrinks; on touch it is a full finger target, set apart from the rest. */
  .disconnect {
    flex-shrink: 0;
  }
  @media (pointer: coarse) {
    .disconnect {
      width: 44px;
      height: 44px;
      margin-left: var(--space-2);
    }
  }
</style>
