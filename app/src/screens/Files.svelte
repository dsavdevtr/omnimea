<!-- The Files tab: two sides, each this computer or a vault host, and the transfer queue. Copy files
     and folders with the arrows, a pane's menu, by dragging them to the other side, or (in the app
     window) by dropping them from the system's file manager on a server's side. Kept while switching tabs. -->
<script lang="ts">
  import { ArrowLeft, ArrowLeftRight, ArrowRight, Check, Columns2, Rows2, X } from '@lucide/svelte'
  import { api, type EntryView } from '../api'
  import FilePane from '../components/FilePane.svelte'
  import { copy, copyable, copyMarked, copyPath, panes, setupWorkspace, transfers, workspace } from '../files.svelte'
  import { onDestroy } from 'svelte'
  import { bytes, t } from '../i18n'
  import { cssPx } from '../state.svelte'

  setupWorkspace()
  const left = $derived(workspace.sides[0])
  const right = $derived(workspace.sides[1])
  const isCopyable = (key: number, name: string) => !!panes[key]?.entries.some((e) => e.name === name && copyable(e))
  // Files and folders, between two places of which one at least is a server, both ready.
  // The chosen ones go together; otherwise the one selected.
  const marks = (key: number) => panes[key]?.marked ?? []
  const arrow = (from: number, to: number) => (marks(from).length ? copyMarked(from, to) : copy(from, to, panes[from].selected))
  const canCopy = (from: number, to: number, name = marks(from)[0] ?? panes[from]?.selected ?? '') =>
    isCopyable(from, name) && !!panes[to]?.path && (!!panes[from]?.host || !!panes[to]?.host) && [from, to].every((k) => !panes[k]?.host || panes[k].conn !== undefined)

  // Dragging a file or folder to the other side copies it there, the chosen ones together when it is
  // one of them (pointer events: HTML5 drag and drop does not work inside the app window on Windows
  // while it takes files from the system).
  let drag = $state<null | { from: number; name: string; x: number; y: number; moved: boolean; many: number }>(null)
  const sideAt = (x: number, y: number): number | undefined => {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-side]')
    return el ? Number(el.dataset.side) : undefined
  }
  function startDrag(from: number, e: PointerEvent, entry: EntryView) {
    // Not with Ctrl or Shift: that click chooses.
    if (e.button !== 0 || e.pointerType !== 'mouse' || !copyable(entry) || e.ctrlKey || e.metaKey || e.shiftKey) return
    const many = marks(from).includes(entry.name) ? marks(from).length : 1
    drag = { from, name: entry.name, x: e.clientX, y: e.clientY, moved: false, many }
  }
  function onMove(e: PointerEvent) {
    if (!drag) return
    if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) > 6) drag.moved = true
    ;[drag.x, drag.y] = [e.clientX, e.clientY]
  }
  function onUp(e: PointerEvent) {
    const d = drag
    drag = null
    const to = d?.moved ? sideAt(e.clientX, e.clientY) : undefined
    if (!d || to === undefined || to === d.from || !canCopy(d.from, to, d.name)) return
    if (d.many > 1 && marks(d.from).includes(d.name)) copyMarked(d.from, to)
    else copy(d.from, to, d.name)
  }

  // Files from the system's file manager: dropped on a server's side, they are uploaded there.
  // Gone before the listener is in place: it is removed as soon as it is.
  let unlisten: (() => void) | undefined
  let gone = false
  // While they are dragged, the server's side under them is outlined.
  let dropOn = $state<number | undefined>()
  api.onFileDrop(({ kind, paths, x, y }) => {
    const at = kind === 'leave' ? undefined : sideAt(x, y)
    const to = at !== undefined && panes[at]?.host ? at : undefined
    dropOn = kind === 'over' ? to : undefined
    if (kind === 'drop' && to !== undefined) for (const p of paths) copyPath(null, p, to)
  }).then((u) => (gone ? u() : (unlisten = u)))
  onDestroy(() => ((gone = true), unlisten?.()))
  const pct = (x: { done: number; total: number }) => (x.total ? Math.round((100 * x.done) / x.total) : 0)
</script>

<div class="files">
  <div class="layout" role="toolbar" aria-label={t('files.layout')}>
    <span class="muted">{t('files.layout')}</span>
    <div class="seg">
      <button class="btn" class:on={!workspace.stacked} aria-pressed={!workspace.stacked} onclick={() => (workspace.stacked = false)}><Columns2 size={15} />{t('files.sideBySide')}</button>
      <button class="btn" class:on={workspace.stacked} aria-pressed={workspace.stacked} onclick={() => (workspace.stacked = true)}><Rows2 size={15} />{t('files.stacked')}</button>
    </div>
    <button class="btn ghost" onclick={() => workspace.sides.reverse()}><ArrowLeftRight size={15} />{t('files.swap')}</button>
  </div>
  <div class="panes" class:stacked={workspace.stacked}>
    <div class="side" class:drop={dropOn === left} data-side={left}>
      {#key left}<FilePane paneKey={left} index={0} other={right} ondragstart={(e, entry) => startDrag(left, e, entry)} />{/key}
    </div>
    <div class="move">
      <button class="btn" disabled={!canCopy(left, right)} onclick={() => arrow(left, right)} title={t('files.toRight')} aria-label={t('files.toRight')}><ArrowRight size={16} /></button>
      <button class="btn" disabled={!canCopy(right, left)} onclick={() => arrow(right, left)} title={t('files.toLeft')} aria-label={t('files.toLeft')}><ArrowLeft size={16} /></button>
    </div>
    <div class="side" class:drop={dropOn === right} data-side={right}>
      {#key right}<FilePane paneKey={right} index={1} other={left} ondragstart={(e, entry) => startDrag(right, e, entry)} />{/key}
    </div>
  </div>

  <section class="queue card">
    <header>
      <strong>{t('files.queue')}</strong><span class="muted">{transfers.length}</span>
      <span class="spacer"></span>
      {#if transfers.some((x) => x.state !== 'running')}
        <button class="btn ghost" onclick={() => transfers.splice(0, transfers.length, ...transfers.filter((x) => x.state === 'running'))}>{t('files.clear')}</button>
      {/if}
    </header>
    {#each transfers as x (x.id)}
      <div class="job" class:done={x.state === 'done'}>
        <span class="what mono" title={x.label}>{x.label}</span>
        <span class="bar"><span style:width="{x.state === 'done' ? 100 : pct(x)}%"></span></span>
        <span class="muted nums">
          {#if x.state === 'failed' || x.state === 'cancelled'}<span class="bad">{x.state === 'cancelled' ? t('files.cancelled') : x.error}</span>
          {:else if x.state === 'done' && x.note}<span class="note" title={x.noteDetail}>{x.note}</span>
          {:else}{bytes(x.done)} / {bytes(x.total)}{/if}
        </span>
        {#if x.state === 'running'}
          <button class="btn ghost icon" onclick={() => api.cancelTransfer(x.id)} aria-label={t('files.cancel')}><X size={15} /></button>
        {:else if x.state === 'done'}
          <span class="ok"><Check size={16} /></span>
        {:else}<span></span>{/if}
      </div>
    {:else}
      <p class="muted none">{t('files.noTransfers')}</p>
    {/each}
  </section>
</div>

<svelte:window onpointermove={onMove} onpointerup={onUp} />
{#if drag?.moved}<div class="drag mono" style:left={cssPx(drag.x + 12)} style:top={cssPx(drag.y + 8)}>{drag.many > 1 ? t('files.markedN', { n: drag.many }) : drag.name}</div>{/if}

<style>
  .files {
    height: 100%;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-3);
  }
  .panes {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    gap: var(--space-3);
  }
  .side {
    display: flex;
    min-width: 0;
    min-height: 0;
  }
  .side > :global(*) {
    flex: 1;
  }
  .side.drop {
    border-radius: var(--radius-md);
    outline: 2px dashed var(--accent);
    outline-offset: 2px;
  }
  .layout {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    flex-wrap: wrap;
    font-size: var(--font-size-sm);
  }
  .seg {
    display: inline-flex;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }
  .seg .btn {
    border: 0;
    border-radius: 0;
    background: transparent;
  }
  .seg .btn.on {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
  }
  .layout .btn {
    gap: 6px;
    height: 30px;
  }
  .panes.stacked {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr) auto minmax(0, 1fr);
  }
  .panes.stacked .move {
    flex-direction: row;
    justify-content: center;
  }
  .panes.stacked .move :global(svg) {
    transform: rotate(90deg);
  }
  .drag {
    position: fixed;
    z-index: 30;
    padding: 2px 8px;
    border-radius: var(--radius-sm);
    background: var(--accent);
    color: var(--on-accent);
    font-size: var(--font-size-sm);
    pointer-events: none;
  }
  .move {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: var(--space-2);
  }

  .spacer {
    flex: 1;
  }
  .bad {
    color: var(--danger);
  }
  .note {
    color: var(--text-2);
  }
  .none {
    margin: 0;
    padding: var(--space-2) var(--space-4) var(--space-3);
    font-size: var(--font-size-sm);
  }
  .queue {
    flex: none;
    max-height: 30%;
    overflow: auto;
  }
  .queue header {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-4);
  }
  .job {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(120px, 1fr) auto 32px;
    align-items: center;
    gap: var(--space-4);
    padding: var(--space-2) var(--space-4);
  }
  .what {
    font-size: var(--font-size-sm);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--surface-2);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .done .bar span {
    background: var(--success);
  }
  .nums {
    font-size: var(--font-size-sm);
    white-space: nowrap;
  }
  .ok {
    color: var(--success);
    display: grid;
    place-items: center;
  }
  /* Phones: the two panes one under the other, the copy arrows between them. */
  @media (max-width: 720px) {
    .layout .muted,
    .seg {
      display: none;
    }
    .panes {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: minmax(0, 1fr) auto minmax(0, 1fr);
    }
    .move {
      flex-direction: row;
      justify-content: center;
    }
    .move :global(svg) {
      transform: rotate(90deg);
    }
    /* The name above, the progress and the sizes below. */
    .job {
      grid-template: 'what what act' auto 'bar nums act' auto / minmax(60px, 1fr) minmax(0, auto) 32px;
      gap: var(--space-1) var(--space-3);
    }
    .what {
      grid-area: what;
    }
    .bar {
      grid-area: bar;
    }
    .nums {
      grid-area: nums;
      white-space: normal;
      overflow-wrap: anywhere;
    }
    .job > :last-child {
      grid-area: act;
    }
  }
</style>
