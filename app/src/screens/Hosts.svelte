<script lang="ts">
  import { hostDraft } from '../drafts'
  import {
    ArrowLeftRight, Columns2, Command, Copy, CopyPlus, FolderInput, FolderOpen, FolderPlus, LayoutGrid, List, Pencil, Plug,
    KeyRound, Plus, Route, Search, ShieldCheck, SquareTerminal, Trash2, Unplug, X,
  } from '@lucide/svelte'
  import { onMount } from 'svelte'
  import { api, errorText, mac, mobile, type IdentityView, type GroupView, type HostView, type KeyView } from '../api'
  import ContextMenu, { type MenuItem } from '../components/ContextMenu.svelte'
  import GroupDialog from '../components/GroupDialog.svelte'
  import { confirm } from '../confirm.svelte'
  import Dialog from '../components/Dialog.svelte'
  import HostDialog from '../components/HostDialog.svelte'
  import Secret from '../components/Secret.svelte'
  import PromoteDialog from '../components/PromoteDialog.svelte'
  import OsBadge from '../components/OsBadge.svelte'
  import { hostColors } from '../design/tokens'
  import { since, t } from '../i18n'
  import { seen } from '../seen.svelte'
  import type { Os } from '../mock'
  import {
    MAX_PANES, acpSessions, chooseStandardCli, closeHostConnections, closeSession, connectionLabel, connectionsOf, inboxAttentionCount, localHost, openBeside,
    openConnectMenu, openSession, sessions,
  } from '../sessions.svelte'
  import { openInFiles } from '../files.svelte'
  import { ui } from '../state.svelte'

  let view = $state<'grid' | 'list'>('grid')
  let hosts = $state<HostView[]>([])
  let groups = $state<GroupView[]>([])
  let keys = $state<KeyView[]>([])
  let identities = $state<IdentityView[]>([])
  let tag = $state('')
  // A host form left unsaved (another screen, the vault locked) opens again as it was (drafts.ts).
  const draft = hostDraft()
  let editing = $state<HostView | 'new' | null>(ui.create === 'host' || (draft && draft.id === null) ? 'new' : null)
  ui.create = ''
  let error = $state('')
  let editingGroup = $state<GroupView | 'new' | null>(null)
  let isQuickStart = $state(false)
  let promoteOpen = $state(false)

  async function load() {
    try {
      const [h, g, k, id, st] = await Promise.all([api.hosts(), api.groups(), api.keys(), api.identities(), api.status()])
      hosts = h
      groups = g
      keys = k
      identities = id
      isQuickStart = !!st.quick_start
      const left = hostDraft()
      if (editing === null && left?.id) editing = h.find((x) => x.id === left.id) ?? null
    } catch (e) {
      error = errorText(e)
    }
  }

  onMount(load)

  const tags = $derived([...new Set(hosts.flatMap((h) => h.tags))].slice(0, 8))
  const sections = $derived.by(() => {
    const shown = tag ? hosts.filter((h) => h.tags.includes(tag)) : hosts
    // Nested groups read as a path: "Prod / EU". Depth-limited: synced edits can form a cycle.
    const path = (g: GroupView, depth = 0): string => {
      const p = groups.find((x) => x.id === g.parent)
      return p && depth < 8 ? `${path(p, depth + 1)} / ${g.name}` : g.name
    }
    const named = groups
      .map((g) => ({ name: path(g), group: g as GroupView | undefined, hosts: shown.filter((h) => h.group === g.id) }))
      .sort((a, b) => a.name.localeCompare(b.name))
    const loose = { name: t('hosts.ungrouped'), group: undefined, hosts: shown.filter((h) => !groups.some((g) => g.id === h.group)) }
    // Empty groups stay visible (unless a tag filter is on), so a new group can be found and filled.
    return [...named, loose].filter((s) => s.hosts.length || (s.group && !tag))
  })
  const byId = (id: string) => hosts.find((h) => h.id === id)?.name ?? id
  // The last connection from this device, and the tunnels running through each host.
  const last = (h: HostView) => (seen[h.id] ? (seen[h.id].ok ? 'ok' : 'down') : 'unknown')
  const status = (h: HostView) => t(last(h) === 'ok' ? 'host.ok' : last(h) === 'down' ? 'host.down' : 'host.unknown')
  const when = (at: number) => (Date.now() - at < 60_000 ? t('now') : t('host.seen', { t: since(at) }))
  let running = $state<Record<string, number>>({})
  Promise.all([api.tunnels(), api.tunnelStatus()])
    .then(([all, on]) => {
      const out: Record<string, number> = {}
      for (const s of on) {
        const x = all.find((y) => y.id === s.id)
        if (x) out[x.host] = (out[x.host] ?? 0) + 1
      }
      running = out
    })
    .catch(() => {})

  // The host's menu: right click, a long press on touch screens, or Shift+F10 / the menu key.
  let menu = $state<{ x: number; y: number; h: HostView } | null>(null)
  const address = (h: HostView) => `${h.user ? `${h.user}@` : ''}${h.address}${h.port !== 22 ? `:${h.port}` : ''}`
  async function act(run: () => Promise<unknown>) {
    try {
      await run()
      await load()
    } catch (e) {
      error = errorText(e)
    }
  }
  const items = (h: HostView): MenuItem[] => [
    // The host's new-connection menu (its shell first, then its agents); a tab once one is chosen.
    { label: t('host.connect'), icon: Plug, keys: 'Enter', run: () => void openConnectMenu(h) },
    // And the way back: any open connection to the host (shell, tmux, ACP), or all of them.
    ...(() => {
      const open = connectionsOf(h.id)
      return [
        ...open.map((x) => ({ label: t('tabs.closeOne', { name: connectionLabel(x) }), icon: X, danger: true, run: () => void closeSession(x.key) })),
        ...(open.length > 1 ? [{ label: t('host.closeConnections', { n: open.length }), icon: Unplug, danger: true, run: () => void closeHostConnections(h.id) }] : []),
      ]
    })(),
    {
      label: t('host.connectAs'),
      icon: SquareTerminal,
      items: [
        { label: t('host.inTerminal'), icon: SquareTerminal, run: () => chooseStandardCli(openSession(h, undefined, true)) },
        { label: t('host.inFiles'), icon: FolderOpen, run: () => openInFiles(h) },
        { label: t('host.beside'), icon: Columns2, run: () => void (openBeside(h) || (ui.notice = t('panes.full', { n: MAX_PANES }))) },
      ],
    },
    'separator',
    { label: t('host.edit'), icon: Pencil, keys: 'E', run: () => (editing = h) },
    {
      label: t('host.moveTo'),
      icon: FolderInput,
      items: [
        ...groups.map((g) => ({ label: g.name, disabled: g.id === h.group, run: () => act(() => api.moveHost(h.id, g.id)) })),
        ...(groups.length ? (['separator'] as const) : []),
        { label: t('hosts.ungrouped'), disabled: !h.group, run: () => act(() => api.moveHost(h.id, null)) },
      ],
    },
    { label: t('host.duplicate'), icon: CopyPlus, run: () => act(() => api.duplicateHost(h.id, t('host.copyName', { name: h.name }))) },
    {
      label: t('host.copyAddress'),
      icon: Copy,
      run: () => act(async () => {
        await api.writeClipboard(address(h))
        ui.notice = t('host.copied', { what: address(h) })
      }),
    },
    'separator',
    {
      label: t('host.delete'),
      icon: Trash2,
      danger: true,
      run: async () => {
        if (await confirm(t('host.deleteTitle', { name: h.name }), t('host.deleteText'), t('host.delete')))
          act(() => api.deleteRecord(h.id))
      },
    },
  ]
  let press: ReturnType<typeof setTimeout> | undefined
  let pressed = false
  function touchStart(e: PointerEvent, h: HostView) {
    if (e.pointerType === 'mouse') return
    const [x, y] = [e.clientX, e.clientY]
    pressed = false
    press = setTimeout(() => ((pressed = true), (menu = { x, y, h })), 550)
  }
  const touchEnd = () => clearTimeout(press)
  function cardKey(e: KeyboardEvent, h: HostView) {
    if (e.key === 'Enter') openConnectMenu(h)
    else if (e.key === 'e' || e.key === 'E' || e.key === 'у' || e.key === 'У') editing = h
    else if (e.key === 'ContextMenu' || (e.key === 'F10' && e.shiftKey)) {
      e.preventDefault()
      const b = (e.currentTarget as HTMLElement).getBoundingClientRect()
      menu = { x: b.left + 24, y: b.top + 24, h }
    } else return
    e.preventDefault()
  }
  const blockedAgents = $derived(inboxAttentionCount())
  const totalAgents = $derived(acpSessions.filter((a) => !a.closed).length + sessions.tabs.filter((t) => t.acpId === undefined).reduce((n, tab) => n + (tab.tmuxPanes?.filter((p) => p.agent !== 'tmux').length ?? 0), 0))
</script>

<div class="page">
  {#if error}<p class="page-error" role="alert">{error}</p>{/if}
  <div class="search-row">
    <button class="search" onclick={() => (ui.palette = true)}>
      <Search size={18} class="muted" />
      <span class="muted">{t('search')}</span>
      <span class="keys">{#if mac}<kbd><Command size={11} /></kbd>{:else}<kbd>Ctrl</kbd>{/if}<kbd>K</kbd></span>
    </button>
    <button class="btn" onclick={() => (editingGroup = 'new')}><FolderPlus size={16} />{t('group.new')}</button>
    {#if !mobile}<button class="btn" onclick={() => openSession(localHost())}><SquareTerminal size={16} />{t('local.open')}</button>{/if}
    <button class="btn accent" onclick={() => (editing = 'new')}><Plus size={16} />{t('host.new')}</button>
  </div>

  {#if blockedAgents > 0 || totalAgents > 0}
    <div class="card inbox-banner" class:urgent={blockedAgents > 0} role="status">
      <span class="ib-text">
        {blockedAgents > 0 ? t('inbox.bannerBlocked', { n: blockedAgents }) : t('inbox.bannerActive', { n: totalAgents })}
      </span>
      <button type="button" class="btn small" class:accent={blockedAgents > 0} onclick={() => (ui.screen = 'inbox')}>
        {t('inbox.openInbox')}
      </button>
    </div>
  {/if}

  {#if isQuickStart}
    <div class="card qs-banner" role="status">
      <ShieldCheck size={16} />
      <span>{t('quickStart.banner')}</span>
      <button
        type="button"
        class="btn accent small"
        onclick={() => {
          promoteOpen = true
        }}
      >
        <KeyRound size={13} />{t('quickStart.setup')}
      </button>
    </div>
  {/if}

  <div class="filters">
    <button class="chip" class:active={!tag} onclick={() => (tag = '')}>{t('filter.all')}</button>
    {#each tags as tg}<button class="chip" class:active={tag === tg} onclick={() => (tag = tag === tg ? '' : tg)}>#{tg}</button>{/each}
    <span class="spacer"></span>
    <div class="seg">
      <button class:on={view === 'grid'} onclick={() => (view = 'grid')} title={t('view.grid')}><LayoutGrid size={15} /></button>
      <button class:on={view === 'list'} onclick={() => (view = 'list')} title={t('view.list')}><List size={15} /></button>
    </div>
  </div>

  {#each sections as g}
    <section>
      <h2>
        {g.name}<span class="muted">{g.hosts.length}</span>
        {#if g.group}
          {@const group = g.group}
          <button class="btn ghost icon edit-group" onclick={() => (editingGroup = group)} aria-label="{t('group.edit')} {g.name}"><Pencil size={13} /></button>
        {/if}
      </h2>
      <div class:grid={view === 'grid'} class:list={view === 'list'}>
        {#each g.hosts as h}
          <div class="host" class:prod={h.prod} style:--c={hostColors[h.color]} role="button" tabindex="0" aria-haspopup="menu"
            onclick={() => (pressed ? (pressed = false) : openConnectMenu(h))} onkeydown={(e) => cardKey(e, h)}
            oncontextmenu={(e) => (e.preventDefault(), (menu = { x: e.clientX, y: e.clientY, h }))}
            onpointerdown={(e) => touchStart(e, h)} onpointerup={touchEnd} onpointercancel={touchEnd} onpointermove={(e) => e.pointerType !== 'mouse' && (e.movementX || e.movementY) && touchEnd()}>
            <OsBadge os={(h.os ?? 'debian') as Os} color={h.color} />
            <span class="body">
              <span class="title">
                <strong>{h.name}</strong>
                {#if h.prod}<span class="badge prod">PROD</span>{/if}
              </span>
              <span class="addr mono">{h.user ? `${h.user}@` : ''}{h.address}{h.port !== 22 ? `:${h.port}` : ''}</span>
              <span class="meta">
                <span class="dot {last(h)}" title={status(h)}></span>
                <span class="muted">{seen[h.id] ? `${status(h)} · ${when(seen[h.id].at)}` : status(h)}</span>
                {#if h.jump.length}<span class="muted via"><Route size={12} />{t('host.via', { h: h.jump.map(byId).join(' → ') })}</span>{/if}
                {#if running[h.id]}<span class="tunnels" title={t('host.tunnels')}><ArrowLeftRight size={12} />{running[h.id]}</span>{/if}
              </span>
              {#if h.tags.length}
                <span class="tags">{#each h.tags as tg}<span class="chip">#{tg}</span>{/each}</span>
              {/if}
            </span>
            <button class="edit btn ghost icon" title={t('host.edit')} aria-label={t('host.edit')}
              onclick={(e) => { e.stopPropagation(); editing = h }}><Pencil size={15} /></button>
          </div>
        {/each}
      </div>
    </section>
  {/each}
</div>

{#if menu}
  {@const m = menu}
  <ContextMenu x={m.x} y={m.y} items={items(m.h)} label={m.h.name} onclose={() => (menu = null)} />
{/if}

{#if editing}
  <HostDialog
    host={editing === 'new' ? undefined : editing}
    {groups}
    {keys}
    {hosts}
    {identities}
    onclose={(changed) => {
      editing = null
      if (changed) load()
    }}
  />
{/if}

{#if editingGroup}
  <GroupDialog
    group={editingGroup === 'new' ? undefined : editingGroup}
    {groups}
    {keys}
    {identities}
    onclose={(changed) => {
      editingGroup = null
      if (changed) load()
    }}
  />
{/if}

{#if promoteOpen}
  <PromoteDialog onclose={() => (promoteOpen = false)} ondone={() => (isQuickStart = false)} />
{/if}

<style>
  .qs-banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    margin-bottom: var(--space-3);
    border-color: color-mix(in srgb, var(--accent) 40%, var(--border));
    font-size: var(--font-size-sm);
  }
  .qs-banner span {
    flex: 1;
    min-width: 180px;
  }
  .edit-group {
    width: 24px;
    height: 24px;
    align-self: center;
    opacity: 0.5;
  }
  h2:hover .edit-group,
  .edit-group:focus-visible {
    opacity: 1;
  }
  .search-row {
    display: flex;
    gap: var(--space-3);
    margin-bottom: var(--space-4);
  }
  .search {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    height: 44px;
    padding: 0 var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    cursor: text;
    font-size: var(--font-size-lg);
    text-align: left;
  }
  .search:hover {
    border-color: var(--border-strong);
  }
  .search span:nth-of-type(1) {
    flex: 1;
  }
  .keys {
    display: flex;
    gap: 4px;
  }
  .search-row .btn {
    height: 44px;
    padding: 0 var(--space-4);
  }
  @media (max-width: 720px) {
    .search-row {
      flex-wrap: wrap;
    }
    .search {
      flex-basis: 100%;
    }
    .search .keys {
      display: none;
    }
    .search-row .btn {
      flex: 1;
      justify-content: center;
    }
    .filters {
      flex-wrap: wrap;
    }
  }
  .filters {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-bottom: var(--space-5);
  }
  .filters .chip {
    border: 0;
    height: 26px;
    padding: 0 var(--space-3);
    cursor: pointer;
    font-size: var(--font-size-sm);
  }
  .filters .chip.active {
    background: var(--text);
    color: var(--bg);
  }
  .spacer {
    flex: 1;
  }
  .seg {
    display: flex;
    padding: 2px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }
  .seg button {
    display: grid;
    place-items: center;
    width: 30px;
    height: 26px;
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--text-3);
    cursor: pointer;
  }
  .seg button.on {
    background: var(--surface);
    color: var(--text);
  }
  section {
    margin-bottom: var(--space-5);
  }
  h2 {
    display: flex;
    gap: var(--space-2);
    align-items: baseline;
    margin: 0 0 var(--space-3);
    font-size: var(--font-size-sm);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-2);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: var(--space-3);
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .host {
    position: relative;
    display: flex;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-3) var(--space-3) var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    cursor: pointer;
    text-align: left;
    overflow: hidden;
    transition:
      border-color 0.12s,
      transform 0.12s;
  }
  .host::before {
    content: '';
    position: absolute;
    left: 0;
    top: 0;
    bottom: 0;
    width: 3px;
    background: var(--c);
  }
  .host:hover {
    border-color: var(--border-strong);
    transform: translateY(-1px);
  }
  /* Always shown (phones have no hover); in the flow, so it never covers the name. */
  .edit {
    flex: none;
    align-self: flex-start;
    margin: -6px -6px 0 0;
    color: var(--text-2);
  }
  .list .edit {
    align-self: center;
    margin-block: 0;
  }
  .host.prod {
    border-color: color-mix(in srgb, var(--danger) 35%, var(--border));
  }
  .body {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .title {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-lg);
  }
  .title strong {
    font-weight: 600;
  }
  .addr {
    font-size: var(--font-size-sm);
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px var(--space-2);
    font-size: var(--font-size-xs);
    margin-top: 2px;
    white-space: nowrap;
  }
  .via,
  .tunnels {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
  .tunnels {
    color: var(--accent);
    font-weight: 600;
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 4px;
  }
  .list .host {
    align-items: center;
    padding-top: var(--space-2);
    padding-bottom: var(--space-2);
  }
  .list .body {
    flex-direction: row;
    align-items: center;
    gap: var(--space-4);
  }
  .list .title {
    min-width: 160px;
  }
  .list .tags {
    margin: 0 0 0 auto;
  }
  .inbox-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 12px;
    margin-bottom: 12px;
    font-size: 13px;
  }
  .inbox-banner.urgent {
    border-color: color-mix(in srgb, var(--danger) 55%, var(--border));
    background: color-mix(in srgb, var(--danger) 10%, var(--surface));
  }
  .ib-text { font-weight: 600; }
</style>
