<!-- Window tab strip: the vault, then open sessions. Production sessions are marked red. -->
<script lang="ts">
  import { middleCloses } from '../middle'
  import { Bot, ChevronDown, ChevronLeft, ChevronRight, CopyPlus, FilePen, FolderOpen, LayoutGrid, Menu, Plus, RotateCw, SquareTerminal, Unplug, X, Zap } from '@lucide/svelte'
  import type { HostView } from '../api'
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte'
  import { editors } from '../files.svelte'
  import { hostColors } from '../design/tokens'
  import { t } from '../i18n'
  import {
    acpSessionOf, closeHostConnections, closeSession, colorsFor, connect, connectionLabel, connectionsOf, openConnectMenu, panesOf, sessions, tabTitle, type Tab,
  } from '../sessions.svelte'
  import { ui } from '../state.svelte'

  const home = $derived(!['session', 'files', 'editor'].includes(ui.screen))
  const files = $derived(ui.screen === 'files')
  // Each tab's icon in its terminal's colours: tabs with their own schemes tell apart at a glance.
  const look = (key: number) => (void [ui.theme, ui.accent, ui.termScheme], colorsFor(key))
  // Tabs of one host side by side under its name (in the order hosts were first opened): several
  // connections to a host read as its sessions, not as copies of the host.
  const groups = $derived.by(() => {
    const out: { id: string; tabs: Tab[] }[] = []
    for (const x of sessions.tabs) {
      if (x.parent !== undefined || x.draft) continue
      const g = out.find((o) => o.id === x.host.id)
      if (g) g.tabs.push(x)
      else out.push({ id: x.host.id, tabs: [x] })
    }
    return out
  })
  // The new-connection menu of a host is in front: its block shows it (no tab is made for it yet).
  const draftHost = $derived(ui.screen === 'session' ? sessions.tabs.find((x) => x.key === sessions.active && x.draft)?.host.id : undefined)
  const nameOf = connectionLabel
  // Right click on a tab or on its host's name: new connection, close this one or all of the host's.
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null)
  function hostItems(h: HostView, one?: Tab): MenuItem[] {
    const open = connectionsOf(h.id)
    return [
      ...(h.id !== 'local' ? [{ label: t('tabs.newConnectionShort'), icon: CopyPlus, run: () => void openConnectMenu(h) }] : []),
      ...(one?.state === 'closed' ? [{ label: t('session.reconnect'), icon: RotateCw, run: () => connect(one.key) }] : []),
      'separator',
      ...(one ? [{ label: t('session.disconnect'), icon: X, danger: true, run: () => void closeSession(one.key) }] : []),
      ...(!one ? open.map((x) => ({ label: t('tabs.closeOne', { name: nameOf(x) }), icon: X, danger: true, run: () => void closeSession(x.key) })) : []),
      ...(open.length > 1 ? [{ label: t('host.closeConnections', { n: open.length }), icon: Unplug, danger: true, run: () => void closeHostConnections(h.id) }] : []),
    ]
  }
  // The sessions scroll apart from «Hosts»/«Files» and «+»: a mouse wheel scrolls them sideways,
  // arrows show what is out of sight, and the open tab is always brought into view (wide tabs hid the others and nothing scrolled them on a desktop).
  let strip = $state<HTMLDivElement>()
  let bar = $state<HTMLDivElement>()
  let canLeft = $state(false)
  let canRight = $state(false)
  function edges() {
    if (!strip) return
    canLeft = strip.scrollLeft > 1
    canRight = strip.scrollLeft + strip.clientWidth < strip.scrollWidth - 1
  }
  function onWheel(e: WheelEvent) {
    if (!strip || e.ctrlKey || Math.abs(e.deltaX) >= Math.abs(e.deltaY)) return
    if (strip.scrollWidth <= strip.clientWidth) return
    e.preventDefault()
    strip.scrollLeft += e.deltaMode === 1 ? e.deltaY * 32 : e.deltaY
  }
  function page(dir: 1 | -1) {
    strip?.scrollBy({ left: dir * strip.clientWidth * 0.8, behavior: 'smooth' })
  }
  $effect(() => {
    const el = strip
    const whole = bar
    if (!el || !whole) return
    const ro = new ResizeObserver(edges)
    ro.observe(el)
    for (const c of el.children) ro.observe(c)
    const mo = new MutationObserver(() => {
      for (const c of el.children) ro.observe(c)
      edges()
    })
    mo.observe(el, { childList: true, subtree: true })
    // Anywhere on the bar, not only over the sessions.
    whole.addEventListener('wheel', onWheel, { passive: false })
    edges()
    return () => {
      ro.disconnect()
      mo.disconnect()
      whole.removeEventListener('wheel', onWheel)
    }
  })
  $effect(() => {
    void [sessions.active, ui.screen, sessions.tabs.length]
    queueMicrotask(() => {
      strip?.querySelector<HTMLElement>('.tab.active, .grp-host.on')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
      edges()
    })
  })
  function openMenu(e: MouseEvent, h: HostView, one?: Tab) {
    e.preventDefault()
    const xs = hostItems(h, one)
    menu = { x: e.clientX, y: e.clientY, items: xs.filter((x, i) => x !== 'separator' || (i > 0 && i < xs.length - 1)) }
  }
</script>

<div class="tabs" class:grouped={groups.length > 0} bind:this={bar}>
  <button class="btn ghost icon menu" aria-label={t('nav.menu')} onclick={() => (ui.drawer = true)}><Menu size={18} /></button>
  <button class="tab home" class:active={home} onclick={() => (ui.screen = 'hosts')}>
    <LayoutGrid size={15} />
    <span>{t('nav.hosts')}</span>
  </button>
  <button class="tab home" class:active={files} onclick={() => (ui.screen = 'files')}>
    <FolderOpen size={15} />
    <span>{t('session.files')}</span>
  </button>
  {#if editors.files.length}
    <button class="tab home" class:active={ui.screen === 'editor'} onclick={() => (ui.screen = 'editor')}>
      <FilePen size={15} />
      <span>{t('tabs.editor')}</span>
      <span class="panes">{editors.files.length}</span>
    </button>
  {/if}
  {#if canLeft}<button class="btn ghost icon scroll-arrow" title={t('tabs.scrollLeft')} aria-label={t('tabs.scrollLeft')} onclick={() => page(-1)}><ChevronLeft size={16} /></button>{/if}
  <div class="strip" bind:this={strip} onscroll={edges}>
  {#each groups as g (g.id)}
    {@const h = g.tabs[0].host}
    <!-- A host's own block: its name on top across all its connections, their tabs under it. -->
    <div class="tab-group" class:prod={h.prod} style:--host={hostColors[h.color]}>
      <div class="grp-head" oncontextmenu={(e) => openMenu(e, h)} {...middleCloses(() => closeHostConnections(h.id))} role="presentation">
        <span class="color"></span>
        <!-- The host's name opens its new-connection menu, as a click on the host anywhere. -->
        <!-- «host N ▾»: the host's sessions (agents, tmux, ACP), as a click on the host anywhere. -->
        <button class="grp-host" class:on={draftHost === h.id} title={h.id !== 'local' ? t('tabs.hostSessions', { host: h.name }) : h.name} disabled={h.id === 'local'} onclick={() => openConnectMenu(h)}>
          <span class="grp-name">{h.name}</span>
          {#if g.tabs.length > 1}<span class="grp-count">{g.tabs.length}</span>{/if}
          {#if h.id !== 'local'}<ChevronDown size={13} />{/if}
        </button>
        {#if h.id !== 'local'}
          <button class="grp-add" class:on={draftHost === h.id} title={t('tabs.newConnection', { host: h.name })} aria-label={t('tabs.newConnection', { host: h.name })} onclick={() => openConnectMenu(h)}>
            <Plus size={12} /><span class="grp-add-lbl">{t('tabs.connection')}</span>
          </button>
        {/if}
      </div>
      <div class="grp-tabs">
        {#each g.tabs as s (s.key)}
          {@const acp = acpSessionOf(s.acpId)}
          {@const title = tabTitle(s)}
          {@const name = nameOf(s)}
          <div class="tab" class:active={ui.screen === 'session' && sessions.active === s.key} class:prod={s.host.prod} class:ended={s.state === 'closed'} class:acp-tab={!!acp} oncontextmenu={(e) => openMenu(e, h, s)} {...middleCloses(() => closeSession(s.key))} role="presentation">
            <!-- Switching tabs keeps each tab where it was: its session choice stays open, its own session stays its own. -->
            <button class="open" title="{h.name} · {name}{title.sub ? ` · ${title.sub}` : ''}" onclick={() => ((sessions.active = s.key), (sessions.focus = s.key), (ui.screen = 'session'))}>
              <span class="scheme" style:background={look(s.key).background} style:color={look(s.key).foreground}>
                {#if acp}<Zap size={12} />{:else if s.view === 'chat'}<Bot size={12} />{:else}<SquareTerminal size={12} />{/if}
              </span>
              <span class="sr-host">{h.name} · </span>
              <span class="tab-lbl">{name}</span>
              {#if title.sub}<span class="tab-sub">{title.sub}</span>{/if}
              {#if acp && (acp.state === 'blocked' || acp.state === 'working')}
                <span class="acp-dot st-{acp.state}"></span>
              {/if}
              {#if panesOf(s.key).length > 1}<span class="panes" title={t('panes.count', { n: panesOf(s.key).length })}>{panesOf(s.key).length}</span>{/if}
              {#if s.host.prod}<span class="badge prod">PROD</span>{/if}
            </button>
            <button class="close" onclick={() => closeSession(s.key)} aria-label="{t('tabs.close')} {acp ? `${acp.label} ACP` : `${s.host.name} · ${name}`}"><X size={13} /></button>
          </div>
        {/each}
      </div>
    </div>
  {/each}
  </div>
  {#if canRight}<button class="btn ghost icon scroll-arrow" title={t('tabs.scrollRight')} aria-label={t('tabs.scrollRight')} onclick={() => page(1)}><ChevronRight size={16} /></button>{/if}
  <button class="btn ghost icon" title="{t('tabs.new')} (Ctrl+K)" aria-label={t('tabs.new')} onclick={() => (ui.palette = true)}><Plus size={16} /></button>
</div>
{#if menu}<ContextMenu x={menu.x} y={menu.y} items={menu.items} label={t('tabs.menu')} onclose={() => (menu = null)} />{/if}

<style>
  .panes {
    min-width: 16px;
    padding: 0 4px;
    border-radius: var(--radius-pill);
    background: var(--surface-2);
    color: var(--text-2);
    font-size: 11px;
    text-align: center;
  }
  .scheme {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    flex: none;
    border-radius: 4px;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, currentColor 25%, transparent);
  }
  /* The host block: a header with its name (and "+ connection") over its own tabs, framed together. */
  .tab-group {
    display: flex;
    flex-direction: column;
    align-self: flex-end;
    flex: none;
    margin: 0 3px;
    border: 1px solid var(--border);
    border-bottom: 0;
    border-top: 2px solid var(--host);
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
    background: color-mix(in srgb, var(--host) 6%, transparent);
  }
  .tab-group.prod {
    border-top-color: var(--danger);
  }
  .grp-head {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 20px;
    padding: 0 4px 0 8px;
    white-space: nowrap;
  }
  .grp-host {
    /* Stays in sight while the host's tabs are scrolled under it. */
    position: sticky;
    left: 4px;
    z-index: 1;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 240px;
    min-width: 0;
    height: 19px;
    padding: 0 4px 0 6px;
    margin-left: -6px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: none;
    cursor: pointer;
    color: var(--text);
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.01em;
  }
  .grp-host:not(:disabled) {
    border-color: var(--border);
    background: var(--surface-2);
  }
  .grp-host.on {
    border-color: var(--accent);
  }
  .grp-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .grp-count {
    color: var(--text-2);
    font-size: 11px;
    font-weight: 500;
  }
  .grp-add {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 17px;
    margin-left: auto;
    padding: 0 6px 0 4px;
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: var(--surface-2);
    color: var(--text-2);
    font-size: 11px;
    cursor: pointer;
  }
  .grp-host:disabled {
    cursor: default;
  }
  .grp-host:not(:disabled):hover {
    border-color: var(--accent);
  }
  .grp-add.on,
  .grp-add:hover,
  .grp-add:focus-visible {
    border-color: var(--accent);
    color: var(--text);
  }
  /* The host's name for screen readers on each tab (shown once, in the block's header). */
  .sr-host {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .grp-tabs {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    padding: 0 2px;
  }
  .grp-tabs .tab {
    height: 30px;
    margin-top: 0;
  }
  .tab-sub {
    color: var(--text-2);
    font-size: 11.5px;
  }
  /* A tab is at most as wide as a browser's: the agent's name gives way first, then the title;
     all of it is in the tooltip. */
  .grp-tabs .open {
    max-width: 230px;
    min-width: 0;
  }
  .tab-lbl {
    flex: 0 1 auto;
    min-width: 32px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tab-sub {
    flex: 0 1000 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .grp-tabs .open > :not(.tab-lbl):not(.tab-sub) {
    flex: none;
  }
  .strip {
    display: flex;
    align-items: flex-end;
    align-self: stretch;
    gap: 2px;
    flex: 0 1 auto;
    min-width: 0;
    overflow-x: auto;
    overflow-y: hidden;
  }
  .scroll-arrow {
    flex: none;
  }
  .menu {
    display: none;
  }
  :global(.window.rail) .menu {
    display: inline-flex;
    flex: none;
  }
  @media (max-width: 720px) {
    .menu {
      display: inline-flex;
      flex: none;
    }
    .home span {
      display: none;
    }
    /* Phones: the host block stays, the extra labels make room. */
    .tab-sub,
    .grp-add-lbl {
      display: none;
    }
    .grp-host {
      max-width: 120px;
    }
    /* Next to the name, where it is seen (the block may be wider than the screen). */
    .grp-add {
      margin-left: 2px;
      height: 18px;
      padding: 0 4px;
    }
  }
  .tabs {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    height: 42px;
    padding: 0 var(--space-2);
    border-bottom: 1px solid var(--border);
    background: var(--sidebar);
    overflow: hidden;
  }
  .tab {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 32px;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm) var(--radius-sm) 0 0;
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    white-space: nowrap;
  }
  /* Room for the host blocks' headers only while sessions are open. */
  .tabs.grouped {
    height: 54px;
  }
  /* The strip's own scrollbar took its room from the fixed height: the host's name above the tabs
     was cut off on a phone. Touch scrolls by swiping, with no bar; a mouse gets
     a thin bar below the tabs, with the room added for it. */
  @media (pointer: coarse) {
    .strip {
      scrollbar-width: none;
    }
    .strip::-webkit-scrollbar {
      display: none;
    }
    /* Swiped on a touch screen. */
    .scroll-arrow {
      display: none;
    }
  }
  @media (pointer: fine) {
    .strip::-webkit-scrollbar {
      height: 4px;
    }
    .strip::-webkit-scrollbar-thumb {
      border: 0;
    }
    .tabs.grouped {
      height: 58px;
    }
  }
  .tabs > .btn {
    align-self: center;
  }
  .tab:hover {
    color: var(--text);
    background: var(--surface-2);
  }
  .tab.active {
    background: var(--bg);
    color: var(--text);
    box-shadow:
      inset 0 1px 0 var(--border),
      inset 1px 0 0 var(--border),
      inset -1px 0 0 var(--border);
  }
  .tab.active::after {
    content: '';
    position: absolute;
    left: 10px;
    right: 10px;
    top: 0;
    height: 2px;
    border-radius: 2px;
    background: var(--accent);
  }
  .tab.active.prod::after {
    background: var(--danger);
  }
  .grp-head .color {
    background: var(--host);
  }
  .color {
    width: 8px;
    height: 8px;
    border-radius: 2px;
  }
  .tab button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 100%;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    cursor: pointer;
  }
  .tab .close {
    opacity: 0.4;
  }
  .tab:hover .close,
  .tab .close:focus-visible {
    opacity: 0.9;
  }
  /* Closing reads as closing: red under the pointer. */
  .tab .close:hover,
  .tab .close:focus-visible {
    color: var(--danger);
  }
  .tab.ended .open {
    opacity: 0.55;
  }
  .acp-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex: none;
  }
  .acp-dot.st-blocked { background: var(--danger); }
  .acp-dot.st-working { background: var(--info); }
</style>
