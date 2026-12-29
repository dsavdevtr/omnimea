<!-- Command palette (Ctrl+K): connect to a host or run an action from the keyboard. -->
<script lang="ts">
  import { ArrowLeftRight, CornerDownLeft, Download, Lock, Plus, Search, SquareCode, SquareTerminal as TerminalSquare } from '@lucide/svelte'
  import { api, errorText, mobile, type HostView, type Imported, type SnippetView } from '../api'
  import { t } from '../i18n'
  import type { Os } from '../mock'
  import { localHost, lockVault, openConnectMenu, openSession, sessions } from '../sessions.svelte'
  import { runSnippet } from '../snippets.svelte'
  import { ui } from '../state.svelte'
  import OsBadge from './OsBadge.svelte'

  let query = $state('')
  let sel = $state(0)
  let all = $state<HostView[]>([])
  let el: HTMLDialogElement
  let snippetList = $state<SnippetView[]>([])
  const loaded = Promise.all([api.hosts().then((h) => void (all = h)), api.snippets().then((x) => void (snippetList = x))]).catch(() => {})
  // Snippets go into the open session, so they are offered only when there is one.
  const session = sessions.tabs.find((x) => x.key === sessions.active && x.state === 'open')
  $effect(() => el.showModal())

  const close = () => (ui.palette = false)
  const go = (screen: typeof ui.screen, create: typeof ui.create = '') => () => ((ui.create = create), (ui.screen = screen))
  // What an import brought, or why not, in the window's notice; then the hosts.
  const importing = (p: Promise<Imported>) =>
    p
      .then((r) => (ui.notice = t('create.imported', { h: r.hosts, k: r.keys, t: r.tunnels })))
      .catch((e) => (ui.notice = errorText(e)))
      .then(go('hosts'))
  const actions = [
    { label: t('palette.newHost'), icon: Plus, run: go('hosts', 'host') },
    { label: t('palette.newTunnel'), icon: ArrowLeftRight, run: go('tunnels', 'tunnel') },
    ...(mobile ? [] : [{ label: t('local.open'), icon: TerminalSquare, run: () => void openSession(localHost()) }]),
    { label: t('palette.importSsh'), icon: Download, run: () => importing(api.importSshConfig()) },
    ...(mobile ? [] : (['putty', 'mobaxterm', 'securecrt'] as const).map((c) => ({
      label: t('palette.importFrom', { app: { putty: 'PuTTY', mobaxterm: 'MobaXterm', securecrt: 'SecureCRT' }[c] }),
      icon: Download,
      run: () => importing(api.importClient(c)),
    }))),
    {
      label: t('palette.lock'),
      icon: Lock,
      run: lockVault,
    },
  ]
  // "ssh [-p 2222] [user@]host[:port]" or "user@host": connect without opening the host form.
  const quick = $derived.by(() => {
    const words = query.trim().split(/\s+/)
    const ssh = words[0] === 'ssh'
    if (ssh) words.shift()
    let port = 22
    const p = words.indexOf('-p')
    if (p >= 0) [port] = words.splice(p, 2).slice(1).map(Number)
    const m = words.length === 1 && words[0].match(/^(?:([^@\s]+)@)?([A-Za-z0-9.-]+)(?::(\d+))?$/)
    if (!m || (!ssh && !m[1])) return null
    port = m[3] ? Number(m[3]) : port
    return port >= 1 && port <= 65535 ? { user: m[1], host: m[2], port } : null
  })
  const offset = $derived(quick ? 1 : 0)

  async function quickConnect(c: NonNullable<typeof quick>) {
    const same = all.find((h) => h.address === c.host && h.port === c.port && (!c.user || h.user === c.user))
    if (same) return openConnectMenu(same)
    // Saved, so its host key and settings are remembered like any other host's.
    const id = await api.saveHost({ name: c.host, address: c.host, port: c.port === 22 ? undefined : c.port, user: c.user, tags: [], notes: '', color: 0, prod: false, jump: [] })
    const h = (await api.hosts()).find((x) => x.id === id)
    if (h) openConnectMenu(h)
  }

  const q = $derived(query.trim().toLowerCase())
  const hosts = $derived(
    all.filter((h) => [h.name, h.address, ...h.tags].some((s) => s.toLowerCase().includes(q))).slice(0, 6),
  )
  const snips = $derived(
    session ? snippetList.filter((x) => [x.name, x.command, ...x.tags].some((v) => v.toLowerCase().includes(q))).slice(0, 5) : [],
  )
  const shown = $derived(actions.filter((a) => a.label.toLowerCase().includes(q)))
  const count = $derived(offset + hosts.length + snips.length + shown.length)

  function pick(i: number) {
    close()
    if (quick && i === 0) return void quickConnect(quick).catch(() => {})
    i -= offset
    if (i < hosts.length) return openConnectMenu(hosts[i])
    i -= hosts.length
    if (i < snips.length) return runSnippet(snips[i])
    shown[i - snips.length]?.run()
  }

  function onkey(e: KeyboardEvent) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      sel = (sel + (e.key === 'ArrowDown' ? 1 : count - 1)) % Math.max(count, 1)
    } else if (e.key === 'Enter') {
      e.preventDefault()
      // Typed fast: Enter can come before the host list does.
      loaded.then(() => count && pick(sel))
    }
  }
</script>

<dialog
  bind:this={el}
  class="palette card"
  aria-label={t('palette.placeholder')}
  oncancel={(e) => (e.preventDefault(), close())}
  onclick={(e) => e.target === el && close()}
>
  <div class="input-row">
    <Search size={18} class="muted" />
    <!-- svelte-ignore a11y_autofocus -->
    <input bind:value={query} oninput={() => (sel = 0)} onkeydown={onkey} placeholder={t('palette.placeholder')} autocapitalize="none" spellcheck="false" autofocus />
    <kbd>Esc</kbd>
  </div>
  {#if quick}
    <button class="item" class:sel={sel === 0} onclick={() => pick(0)}>
      <span class="aicon"><TerminalSquare size={16} /></span>
      <span>{t('palette.quick')}</span>
      <span class="mono">{quick.user ? `${quick.user}@` : ''}{quick.host}{quick.port !== 22 ? `:${quick.port}` : ''}</span>
      {#if sel === 0}<span class="enter muted">{t('host.connect')}<CornerDownLeft size={13} /></span>{/if}
    </button>
  {/if}
  {#if hosts.length}
    <div class="group">{t('palette.hosts')}</div>
    {#each hosts as h, i (h.id)}
      <button class="item" class:sel={offset + i === sel} onclick={() => pick(offset + i)}>
        <OsBadge os={(h.os ?? 'debian') as Os} color={h.color} size={26} />
        <strong>{h.name}</strong>
        {#if h.prod}<span class="badge prod">PROD</span>{/if}
        <span class="mono muted">{h.user ? `${h.user}@` : ''}{h.address}</span>
        {#if offset + i === sel}<span class="enter muted">{t('host.connect')}<CornerDownLeft size={13} /></span>{/if}
      </button>
    {/each}
  {/if}
  {#if snips.length}
    <div class="group">{t('palette.snippets', { host: session?.host.name ?? '' })}</div>
    {#each snips as x, j (x.id)}
      {@const n = offset + hosts.length + j}
      <button class="item" class:sel={n === sel} onclick={() => pick(n)}>
        <span class="aicon"><SquareCode size={16} /></span>
        <strong>{x.name}</strong>
        <span class="mono muted cmd">{x.command}</span>
      </button>
    {/each}
  {/if}
  {#if shown.length}
    <div class="group">{t('palette.actions')}</div>
    {#each shown as a, j}
      {@const n = offset + hosts.length + snips.length + j}
      <button class="item" class:sel={n === sel} onclick={() => pick(n)}>
        <span class="aicon"><a.icon size={16} /></span>
        <span>{a.label}</span>
      </button>
    {/each}
  {/if}
  <div class="foot muted"><kbd>↑</kbd><kbd>↓</kbd> · <kbd>Enter</kbd> · <kbd>Esc</kbd></div>
</dialog>

<style>
  .palette {
    width: 620px;
    max-width: calc(var(--app-w, 100vw) - 32px);
    margin: calc(var(--app-h, 100dvh) * 0.12) auto auto;
    padding: 0 0 var(--space-2);
    border: 1px solid var(--border);
    background: var(--elevated);
    color: var(--text);
    box-shadow: var(--shadow);
    /* A long address or hint must not let a swipe slide the list sideways. */
    overflow-x: hidden;
  }
  .palette::backdrop {
    background: var(--overlay, rgb(0 0 0 / 0.55));
    backdrop-filter: blur(2px);
  }
  .input-row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid var(--border);
  }
  .input-row input {
    flex: 1;
    border: 0;
    outline: none;
    background: transparent;
    font-size: var(--font-size-lg);
  }
  .group {
    padding: var(--space-3) var(--space-4) var(--space-1);
    font-size: var(--font-size-xs);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-3);
  }
  .item {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: calc(100% - 16px);
    margin: 0 8px;
    height: 40px;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    cursor: pointer;
    text-align: left;
  }
  .item:hover,
  .item.sel {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .cmd {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item strong {
    font-weight: 600;
  }
  .item > :global(*) {
    flex-shrink: 0;
  }
  .item > strong,
  .item > span:not(.aicon, .enter, .badge) {
    flex-shrink: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item .mono {
    font-size: var(--font-size-sm);
  }
  .enter {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--font-size-sm);
  }
  .aicon {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--text-2);
  }
  .foot {
    display: flex;
    gap: 4px;
    align-items: center;
    justify-content: flex-end;
    padding: var(--space-2) var(--space-4) 0;
    font-size: var(--font-size-xs);
  }
  /* A tap needs no keyboard hints, and they took the room of the address. */
  @media (pointer: coarse) {
    .enter,
    .foot,
    .input-row kbd {
      display: none;
    }
  }
</style>
