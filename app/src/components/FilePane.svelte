<!-- One side of the Files tab: this computer or a vault host (chosen here), a folder listing with
     the columns Name, Date, Size, Type, and the menu of a file on right click, a long press or
     Shift+F10 / the menu key. Both sides are this same pane. -->
<script lang="ts" module>
  // Android's storage access, one answer for every pane.
  const access = $state({ storage: true })
</script>

<script lang="ts">
  import {
    ArrowDown,
    ArrowDownUp,
    Eye,
    EyeOff,
    ArrowUp,
    Copy,
    ExternalLink,
    File,
    FilePen,
    Folder,
    FolderOpen,
    FolderPlus,
    FolderSymlink,
    Languages,
    Laptop,
    LockKeyhole,
    PencilLine,
    RefreshCw,
    Search,
    Server,
    SquareTerminal,
    Trash2,
    ListChecks,
    X,
  } from '@lucide/svelte'
  import { api, errorText, ios, mobile, windows, type EntryView, type HostView } from '../api'
  import { confirm } from '../confirm.svelte'
  import { askEncoding, cd, copy, copyable, copyMarked, join, openEditor, openOnComputer, panes, parent, refresh, setMarks, setSide, toggleMark, unmark } from '../files.svelte'
  import { bytes, t } from '../i18n'
  import { openSession } from '../sessions.svelte'
  import { ui, type FileSort } from '../state.svelte'
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte'
  import Dialog from './Dialog.svelte'
  import SearchDialog from './SearchDialog.svelte'

  let {
    paneKey,
    index,
    other,
    ondragstart,
  }: {
    paneKey: number
    /** Which side of the Files tab (0 left, 1 right). */
    index: number
    /** The other side's pane: "Copy to the other pane" goes there. */
    other: number
    /** Pointer down on a row: the screen may start dragging it to the other pane. */
    ondragstart?: (e: PointerEvent, entry: EntryView) => void
  } = $props()

  const pane = $derived(panes[paneKey])
  const remote = $derived(!!pane?.host)
  const ready = $derived(!!pane && (!pane.host || pane.conn !== undefined))
  const title = $derived(pane?.choose ? t('files.chooseServer') : (pane?.host?.name ?? t(mobile ? 'files.localPhone' : 'files.local')))
  // Windows: "/" of this computer is the list of drives.
  const drives = $derived(windows && !remote && pane?.path === '/')

  // Android: the phone's storage needs the user's permission; asked from here, not at start.

  $effect(() => {
    if (mobile && !ios && !remote && !pane?.choose) api.storageAccess(false).then((g) => (access.storage = g)).catch(() => {})
  })
  async function askStorage() {
    access.storage = await api.storageAccess(true).catch(() => false)
    if (access.storage) for (const [k, p] of Object.entries(panes)) if (!p.host) refresh(Number(k))
  }

  let hosts = $state<HostView[]>([])
  $effect(() => {
    void ui.changes
    api.hosts().then((h) => (hosts = h)).catch(() => {})
  })

  const mode = (m: number) => [6, 3, 0].map((s) => 'rwx'.replace(/./g, (c, i) => ((m >> s) & (4 >> i) ? c : '-'))).join('')
  // The exact time of the last change: the date with the year and the minute; seconds on hover.
  const locale = () => (ui.lang === 'en' ? 'en-GB' : 'ru-RU')
  const stamp = (s: number | null) =>
    s ? new Date(s * 1000).toLocaleString(locale(), { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit' }).replace(',', '') : ''
  const fullStamp = (s: number | null) => (s ? new Date(s * 1000).toLocaleString(locale()) : '')

  // Folders first, then by the chosen column; equal ones by name.
  const byName = (a: EntryView, b: EntryView) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' })
  const sorted = $derived.by(() => {
    const { by, desc } = ui.fileSort
    const key: Record<FileSort, (a: EntryView, b: EntryView) => number> = {
      name: byName,
      date: (a, b) => (a.mtime ?? 0) - (b.mtime ?? 0),
      size: (a, b) => a.size - b.size,
      type: (a, b) => kind(a).localeCompare(kind(b)),
    }
    // Hidden: names starting with a dot (Linux, macOS; Windows' hidden attribute is not seen).
    return (pane?.entries ?? []).filter((e) => ui.showHidden || !e.name.startsWith('.')).sort(
      (a, b) => Number(b.kind === 'dir') - Number(a.kind === 'dir') || (desc ? -1 : 1) * key[by](a, b) || byName(a, b),
    )
  })
  function sortBy(by: FileSort) {
    // A new column starts with what is most useful there: newest and largest first.
    ui.fileSort = ui.fileSort.by === by ? { by, desc: !ui.fileSort.desc } : { by, desc: by === 'date' || by === 'size' }
  }
  const columns = [['name', 'files.name'], ['date', 'files.date'], ['size', 'files.size'], ['type', 'files.type']] as const
  let sortMenu = $state<{ x: number; y: number } | null>(null)
  function kind(e: EntryView) {
    if (e.kind === 'dir') return t('files.folder')
    if (e.kind === 'symlink') return t('files.link')
    const ext = /\.([^.]+)$/.exec(e.name)?.[1]
    return ext && ext.length <= 8 && e.name.indexOf('.') > 0 ? ext.toLowerCase() : t('files.file')
  }
  const pathOf = (e: EntryView) => join(pane!.path, e.name)
  /** Several files and folders to copy together, as in a desktop's file manager: Ctrl+click adds or
   *  takes one off, Shift+click takes the range from the one chosen before (Ctrl+Shift adds it),
   *  Ctrl+A all, a plain click one again. From the menu's «Select several» (and on a phone) each
   *  tap ticks instead, with checkboxes. */
  const marked = $derived(pane?.marked ?? [])
  const marking = $derived(marked.length > 0)
  const picking = $derived(marking && !!pane?.picking)
  /** What can be chosen, in the order shown (a Shift range is what the user sees between two rows). */
  const markable = $derived(sorted.filter(copyable).map((e) => e.name))
  function rowClick(ev: MouseEvent, e: EntryView) {
    if (!pane) return
    const add = ev.ctrlKey || ev.metaKey
    if (ev.shiftKey && copyable(e)) {
      const [a, b] = [markable.indexOf(pane.selected), markable.indexOf(e.name)]
      const range = a < 0 ? [e.name] : markable.slice(Math.min(a, b), Math.max(a, b) + 1)
      // The one clicked before stays where the range starts from.
      return setMarks(paneKey, add ? [...new Set([...marked, ...range])] : range)
    }
    if (add && copyable(e)) {
      // The one chosen before goes with it.
      if (!marking && pane.selected && pane.selected !== e.name && markable.includes(pane.selected)) setMarks(paneKey, [pane.selected])
      toggleMark(paneKey, e.name)
      pane.selected = e.name
      return
    }
    if (picking && copyable(e)) return toggleMark(paneKey, e.name)
    if (marking) unmark(paneKey)
    pane.selected = e.name
  }
  const there = $derived(panes[other])
  const canCopyMarked = $derived(ready && !!there?.path && (remote || !!there?.host) && (!there?.host || there.conn !== undefined))
  const quote = (s: string) => `'${s.replace(/'/g, `'\\''`)}'`

  function choose(e: Event) {
    const v = (e.currentTarget as HTMLSelectElement).value
    const current = pane?.choose ? '' : (pane?.host?.id ?? 'local')
    ;(e.currentTarget as HTMLSelectElement).value = current
    if (v !== current) setSide(index, v === 'local' ? null : (hosts.find((h) => h.id === v) ?? null))
  }

  function open(e: EntryView) {
    if (e.kind !== 'file') return cd(paneKey, pathOf(e))
    if (remote) return openEditor(paneKey, pathOf(e))
    if (!mobile) return openOnComputer(paneKey, pathOf(e))
  }

  // Dialogs: a name (new folder, rename), permissions.
  let naming = $state<null | { mode: 'mkdir' | 'rename'; from: string; value: string; error: string }>(null)
  let perms = $state<null | { name: string; mode: number; error: string }>(null)
  let searching = $state(false)

  async function named() {
    const n = naming
    if (!n || !pane) return
    const name = n.value.trim()
    try {
      if (!name || /[\\/]/.test(name) || name === '.' || name === '..') throw new Error(t('files.badName'))
      if (n.mode === 'mkdir') await api.mkdir(pane.conn ?? null, join(pane.path, name))
      else if (name !== n.from) {
        const exists = pane.entries.some((e) => e.name === name)
        if (exists && !(await confirm(t('files.replaceTitle'), t('files.replace', { name }), t('files.replaceOk')))) return
        await api.renameFile(pane.conn ?? null, join(pane.path, n.from), join(pane.path, name), exists)
      }
      naming = null
      await cd(paneKey, pane.path)
      pane.selected = name
    } catch (e) {
      n.error = errorText(e)
    }
  }

  async function remove(e: EntryView) {
    if (!pane) return
    const [title, text] = remote ? [t('files.deleteTitle'), t('files.delete', { name: e.name })] : [t('files.deleteLocalTitle'), t('files.deleteLocal', { name: e.name })]
    if (!(await confirm(title, text, t('dialog.delete')))) return
    try {
      await api.removeFile(pane.conn ?? null, pathOf(e))
      pane.selected = ''
    } catch (err) {
      pane.error = errorText(err)
    }
    await cd(paneKey, pane.path)
  }

  async function chmod() {
    const p = perms
    if (!p || pane?.conn === undefined) return
    try {
      await api.chmodFile(pane.conn, join(pane.path, p.name), p.mode)
      perms = null
      await cd(paneKey, pane.path)
    } catch (e) {
      p.error = errorText(e)
    }
  }
  const toggle = (b: number, on: boolean) => perms && (perms.mode = on ? perms.mode | b : perms.mode & ~b)

  // The menu of a file (or of the folder itself, on empty space).
  let menu = $state<{ x: number; y: number; e?: EntryView } | null>(null)
  function items(e?: EntryView): MenuItem[] {
    const there = panes[other]
    const common: MenuItem[] = [
      { label: t('files.refresh'), icon: RefreshCw, run: () => refresh(paneKey) },
      { label: t('files.newFolder'), icon: FolderPlus, disabled: !ready || !pane?.path, run: () => (naming = { mode: 'mkdir', from: '', value: '', error: '' }) },
    ]
    if (!e || !pane) return common
    const file = e.kind === 'file'
    const path = pathOf(e)
    const openIn: MenuItem[] = file
      ? [
          ...(remote
            ? [
                { label: t('files.inEditor'), icon: FilePen, run: () => openEditor(paneKey, path) },
                { label: t('files.inEncoding'), icon: Languages, run: () => (askEncoding.file = { key: paneKey, path }) },
              ]
            : []),
          ...(mobile ? [] : [{ label: remote ? t('files.inProgramCopy') : t('files.inProgram'), icon: ExternalLink, run: () => openOnComputer(paneKey, path) }]),
          ...(windows && !mobile ? [{ label: t('files.chooseProgram'), icon: ExternalLink, run: () => openOnComputer(paneKey, path, true) }] : []),
        ]
      : remote
        ? [{ label: t('files.inTerminal'), icon: SquareTerminal, run: () => openSession(pane.host!, `cd -- ${quote(path)}\r`) }]
        : []
    // Files and folders (not links), never from this computer to this computer.
    const canCopy = copyable(e) && ready && !!there?.path && (remote || !!there.host) && (!there.host || there.conn !== undefined)
    return [
      { label: t('files.open'), icon: file ? File : FolderOpen, keys: 'Enter', disabled: file && !remote && mobile, run: () => open(e) },
      { label: t('files.openIn'), icon: ExternalLink, disabled: !openIn.length, items: openIn },
      'separator',
      { label: t('files.toOther'), icon: Copy, disabled: !canCopy, run: () => copy(paneKey, other, e.name) },
      { label: t('files.selectMany'), icon: ListChecks, disabled: !copyable(e), run: () => toggleMark(paneKey, e.name, true) },
      { label: t('files.rename'), icon: PencilLine, keys: 'F2', run: () => (naming = { mode: 'rename', from: e.name, value: e.name, error: '' }) },
      { label: t('dialog.delete'), icon: Trash2, keys: 'Del', danger: true, run: () => remove(e) },
      'separator',
      ...common,
      { label: t('files.perms'), icon: LockKeyhole, disabled: !remote, run: () => (perms = { name: e.name, mode: e.mode & 0o7777, error: '' }) },
    ]
  }
  function showMenu(ev: MouseEvent, e?: EntryView) {
    ev.preventDefault()
    ev.stopPropagation()
    if (e && pane) pane.selected = e.name
    menu = { x: ev.clientX, y: ev.clientY, e }
  }
  let press: ReturnType<typeof setTimeout> | undefined
  function touchStart(ev: PointerEvent, e: EntryView) {
    if (ev.pointerType === 'mouse') return
    const [x, y] = [ev.clientX, ev.clientY]
    press = setTimeout(() => (pane && (pane.selected = e.name), (menu = { x, y, e })), 550)
  }
  const touchEnd = () => clearTimeout(press)
  function rowKey(ev: KeyboardEvent, e: EntryView) {
    if ((ev.ctrlKey || ev.metaKey) && ev.code === 'KeyA') setMarks(paneKey, [...markable])
    else if (ev.key === 'Escape' && marking) unmark(paneKey)
    else if (ev.key === 'Enter') open(e)
    else if (ev.key === 'F2') naming = { mode: 'rename', from: e.name, value: e.name, error: '' }
    else if (ev.key === 'Delete') remove(e)
    else if (ev.key === 'ContextMenu' || (ev.key === 'F10' && ev.shiftKey)) {
      const b = (ev.currentTarget as HTMLElement).getBoundingClientRect()
      menu = { x: b.left + 24, y: b.top + 20, e }
    } else return
    ev.preventDefault()
  }
</script>

<section class="pane card" aria-label={title}>
  <header>
    {#if remote || pane?.choose}<Server size={16} />{:else}<Laptop size={16} />{/if}
    <select class="input source" value={pane?.choose ? '' : (pane?.host?.id ?? 'local')} onchange={choose} aria-label="{t('files.source')}: {title}">
      {#if pane?.choose}<option value="" disabled>{t('files.chooseServer')}</option>{/if}
      <option value="local">{t(mobile ? 'files.localPhone' : 'files.local')}</option>
      {#if pane?.host && !hosts.some((h) => h.id === pane.host!.id)}<option value={pane.host.id}>{pane.host.name}</option>{/if}
      {#each hosts as h (h.id)}<option value={h.id}>{h.name}</option>{/each}
    </select>
  </header>
  {#if !pane?.choose}<div class="bar">
    <button class="btn ghost icon" onclick={() => cd(paneKey, parent(pane!.path))} disabled={!pane?.path || pane.path === '/'} aria-label="{t('files.up')}: {title}"><ArrowUp size={15} /></button>
    <!-- The address: type a folder and press Enter (Esc puts the current one back). -->
    <input
      class="mono path"
      value={drives ? '' : (pane?.path ?? '')}
      placeholder={drives ? t('files.drives') : ''}
      title={pane?.path}
      aria-label="{t('files.address')}: {title}"
      spellcheck="false"
      autocapitalize="none"
      disabled={!ready}
      onkeydown={(e) => {
        const el = e.currentTarget
        if (e.key === 'Enter' && el.value.trim()) cd(paneKey, el.value.trim())
        else if (e.key === 'Escape') el.value = pane?.path ?? ''
        else return
        e.preventDefault()
      }}
      onblur={(e) => (e.currentTarget.value = drives ? '' : (pane?.path ?? ''))}
    />
    <button class="btn ghost icon" onclick={() => refresh(paneKey)} aria-label="{t('files.refresh')}: {title}" title={t('files.refresh')}><RefreshCw size={14} /></button>
    <button class="btn ghost icon" onclick={() => (naming = { mode: 'mkdir', from: '', value: '', error: '' })} disabled={!ready || !pane?.path} aria-label="{t('files.newFolder')}: {title}" title={t('files.newFolder')}><FolderPlus size={15} /></button>
    <button
      class="btn ghost icon"
      onclick={(e) => {
        const b = e.currentTarget.getBoundingClientRect()
        sortMenu = { x: b.left, y: b.bottom }
      }}
      aria-label="{t('files.sort')}: {title}"
      title={t('files.sort')}><ArrowDownUp size={15} /></button>
    <button class="btn ghost icon" onclick={() => (ui.showHidden = !ui.showHidden)} aria-pressed={ui.showHidden} aria-label="{t('files.hidden')}: {title}" title={t('files.hidden')}>
      <span class="hid">{#if ui.showHidden}<Eye size={15} />{:else}<EyeOff size={15} />{/if}<span class="badge"><Folder size={8} /></span></span>
    </button>
    {#if remote}
      <button class="btn ghost icon" onclick={() => (searching = true)} disabled={!ready} aria-label="{t('search.title')}: {title}" title={t('search.title')}><Search size={15} /></button>
    {/if}
  </div>{/if}
  {#if marking}
    <div class="marked-bar" role="toolbar" aria-label={t('files.markedN', { n: marked.length })}>
      <span>{t('files.markedN', { n: marked.length })}</span>
      <button type="button" class="btn small accent" disabled={!canCopyMarked} onclick={() => void copyMarked(paneKey, other)}><Copy size={14} /><span>{t('files.toOther')}</span></button>
      {#if marked.length < markable.length}<button type="button" class="btn small ghost" onclick={() => setMarks(paneKey, [...markable])}>{t('files.markAll')}</button>{/if}
      <button type="button" class="btn small ghost icon" onclick={() => unmark(paneKey)} aria-label={t('files.unmark')} title={t('files.unmark')}><X size={14} /></button>
    </div>
  {/if}
  {#if pane?.choose}
    <div class="choose-host">
      <p class="muted">{t('files.chooseServerHint')}</p>
      {#each hosts as h (h.id)}
        <button type="button" class="btn host-pick" onclick={() => setSide(index, h)}><Server size={16} /><span>{h.name}</span></button>
      {:else}
        <p class="muted">{t('files.noHosts')}</p>
      {/each}
    </div>
  {:else if !access.storage && !remote}
    <div class="access">
      <button class="btn accent" onclick={askStorage}>{t('files.storageAllow')}</button>
      <p>{t('files.storageNeeded')}</p>
    </div>
  {:else if pane?.error}<p class="err" role="alert">{pane.error}</p>{/if}
  <!-- Without access the phone's folders read as empty: only the card. -->
 {#if (access.storage || remote) && !pane?.choose}<div class="scroll" role="presentation" oncontextmenu={(ev) => showMenu(ev)}>
    <table class="table plain">
      <colgroup><col /><col class="wide c-date" /><col class="c-size" /><col class="wide c-type" /></colgroup>
      <thead>
        <tr>
          {#each columns as [by, label] (by)}
            <th class:wide={by === 'date' || by === 'type'} class:num={by === 'size'} aria-sort={ui.fileSort.by === by ? (ui.fileSort.desc ? 'descending' : 'ascending') : undefined}>
              <button class="sort" onclick={() => sortBy(by)}>
                {t(label)}
                {#if ui.fileSort.by === by}{#if ui.fileSort.desc}<ArrowDown size={12} />{:else}<ArrowUp size={12} />{/if}{/if}
              </button>
            </th>
          {/each}
        </tr>
      </thead>
      <tbody aria-busy={pane?.busy}>
        {#each sorted as e (e.name)}
          <tr
            class:selected={e.name === pane?.selected}
            class:marked={marked.includes(e.name)}
            onclick={(ev) => rowClick(ev, e)}
            ondblclick={() => open(e)}
            oncontextmenu={(ev) => showMenu(ev, e)}
            onpointerdown={(p) => (ondragstart?.(p, e), touchStart(p, e))}
            onpointerup={touchEnd}
            onpointercancel={touchEnd}
            onpointermove={(p) => p.pointerType !== 'mouse' && touchEnd()}
          >
            <td>
              <button class="name" aria-haspopup="menu" onkeydown={(k) => rowKey(k, e)}>
                {#if picking}<input type="checkbox" class="mark" tabindex="-1" checked={marked.includes(e.name)} disabled={!copyable(e)} aria-label={e.name} />{/if}
                {#if e.kind === 'dir'}<Folder size={16} class="folder" />{:else if e.kind === 'symlink'}<FolderSymlink size={16} class="muted" />{:else}<File size={16} class="muted" />{/if}
                <span class="label">
                  <span class="n">{e.name}</span>
                  {#if remote || e.mtime}
                    <span class="mono muted mode" aria-hidden="true">{remote ? mode(e.mode) : ''}<span class="narrow">{remote && e.mtime ? ' · ' : ''}{stamp(e.mtime)}</span></span>
                  {/if}
                </span>
              </button>
            </td>
            <td class="muted wide" title={fullStamp(e.mtime)}>{stamp(e.mtime)}</td>
            <td class="num muted">{e.kind === 'file' ? bytes(e.size) : ''}</td>
            <td class="muted wide">{kind(e)}</td>
          </tr>
        {:else}
          {#if pane && !pane.busy && !pane.error && ready}<tr><td colspan="4" class="muted">{t('files.empty')}</td></tr>{/if}
        {/each}
      </tbody>
    </table>
  </div>{/if}
</section>

{#if sortMenu}
  <ContextMenu
    x={sortMenu.x}
    y={sortMenu.y}
    label={t('files.sort')}
    items={columns.map(([by, label]) => ({
      label: t(label) + (ui.fileSort.by === by ? (ui.fileSort.desc ? ' ↓' : ' ↑') : ''),
      icon: ArrowDownUp,
      run: () => sortBy(by),
    }))}
    onclose={() => (sortMenu = null)}
  />
{/if}

{#if menu}
  {@const m = menu}
  <ContextMenu x={m.x} y={m.y} items={items(m.e)} label={m.e?.name ?? title} onclose={() => (menu = null)} />
{/if}

{#if naming}
  <Dialog title={naming.mode === 'mkdir' ? t('files.newFolder') : t('files.rename')} onclose={() => (naming = null)} onsubmit={named} error={naming.error} width={420}>
    <!-- svelte-ignore a11y_autofocus -->
    <label class="wide">{t('files.name')}<input class="input mono" bind:value={naming.value} required autofocus /></label>
  </Dialog>
{/if}

{#if perms}
  {@const p = perms}
  <Dialog title={t('files.permsTitle', { name: p.name })} onclose={() => (perms = null)} onsubmit={chmod} error={p.error} width={420}>
    <div class="perms wide">
      <span></span><span class="muted">{t('files.read')}</span><span class="muted">{t('files.write')}</span><span class="muted">{t('files.exec')}</span>
      {#each [['files.owner', 6], ['files.group', 3], ['files.others', 0]] as const as [who, s] (who)}
        <span>{t(who)}</span>
        {#each [4, 2, 1] as b (b)}
          <input type="checkbox" checked={!!(p.mode & (b << s))} onchange={(ev) => toggle(b << s, ev.currentTarget.checked)} aria-label="{t(who)}: {t(b === 4 ? 'files.read' : b === 2 ? 'files.write' : 'files.exec')}" />
        {/each}
      {/each}
    </div>
    <p class="mono muted octal wide">{p.mode.toString(8).padStart(3, '0')} · {mode(p.mode)}</p>
  </Dialog>
{/if}

{#if searching && pane?.path}
  <SearchDialog tabKey={paneKey} dir={pane.path} onclose={() => (searching = false)} />
{/if}

<style>
  .pane {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    container-type: inline-size;
  }
  header,
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
  }
  header {
    border-bottom: 1px solid var(--border);
  }
  .bar {
    padding-top: 4px;
    padding-bottom: 4px;
    border-bottom: 1px solid var(--border);
  }
  .bar .btn {
    width: 28px;
    height: 28px;
  }
  .source {
    flex: 1;
    min-width: 0;
    height: 30px;
    padding: 0 var(--space-2);
    font-weight: 600;
  }
  .path {
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 0 6px;
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    outline: none;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--font-size-sm);
  }
  .err {
    margin: var(--space-2) var(--space-4);
    color: var(--danger);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  .scroll {
    flex: 1;
    overflow: auto;
  }
  /* An eye with a small folder at its corner: crossed out while dot files are hidden. */
  .hid {
    position: relative;
    display: inline-flex;
  }
  .badge {
    position: absolute;
    right: -5px;
    bottom: -4px;
    display: inline-flex;
    padding: 1px;
    border-radius: 3px;
    background: var(--surface);
  }
  /* Scrolls inside its pane: on a phone the pane is half a screen and the text is long. */
  .access {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-3);
    flex: 1 1 auto;
    min-height: 0;
    overflow: auto;
    padding: var(--space-3) var(--space-4);
    font-size: var(--font-size-sm);
  }
  .access p {
    margin: 0;
  }
  .path:hover,
  .path:focus {
    border-color: var(--border);
    background: var(--surface);
    color: var(--text);
  }
  /* Fixed columns: a long name is cut with an ellipsis, never pushes the others out. A table
     still on phones (app.css makes tables scroll sideways there). */
  table {
    display: table;
    table-layout: fixed;
    width: 100%;
  }
  /* Digits of one width: "00.00.0000 00:00" fits whatever the numbers (16ch and the cell's padding). */
  table {
    font-variant-numeric: tabular-nums;
  }
  .c-date {
    width: calc(16ch + 2 * var(--space-4));
  }
  th .sort {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  th.num .sort {
    flex-direction: row-reverse;
  }
  /* The date under the name only where its column is hidden. */
  .narrow {
    display: none;
  }
  .c-size {
    width: 84px;
  }
  .c-type {
    width: 72px;
  }
  td,
  th {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .name {
    max-width: 100%;
  }
  .plain {
    border: 0;
    border-radius: 0;
  }
  .plain td {
    padding-top: 4px;
    padding-bottom: 4px;
  }
  .name {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    cursor: default;
    text-align: left;
    min-width: 0;
  }
  .label {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .n {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mode {
    font-size: 11px;
  }
  .name :global(.folder) {
    color: var(--accent);
  }
  .num {
    text-align: right;
    white-space: nowrap;
  }
  tbody tr {
    user-select: none;
  }
  tr.selected td {
    background: color-mix(in srgb, var(--accent) 12%, transparent) !important;
  }
  .perms {
    display: grid;
    grid-template-columns: 1fr repeat(3, auto);
    gap: var(--space-2) var(--space-4);
    align-items: center;
    justify-items: center;
  }
  .perms > span:nth-child(4n + 1) {
    justify-self: start;
  }
  .octal {
    margin: var(--space-3) 0 0;
  }
  /* Narrow panes (phones): name and size only. */
  @container (max-width: 420px) {
    .wide {
      display: none;
    }
    .narrow {
      display: inline;
    }
  }
  /* A phone's second side before a server is chosen. */
  .choose-host {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3);
    overflow: auto;
  }
  .host-pick {
    justify-content: flex-start;
    height: 44px;
  }
  /* Ticked files (copied together) and the bar that says how many. */
  .marked-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
    background: color-mix(in srgb, var(--accent) 10%, transparent);
    font-size: var(--font-size-sm);
  }
  .marked-bar > span {
    margin-right: auto;
    font-weight: 600;
  }
  tr.marked td {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .mark {
    flex: none;
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
    pointer-events: none;
  }
</style>
