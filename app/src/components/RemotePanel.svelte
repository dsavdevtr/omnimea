<!-- A session's server files beside its terminal: browse, open text files in the editor. -->
<script lang="ts">
  import { ArrowUp, Columns2, File, Folder, FolderSymlink, RefreshCw } from '@lucide/svelte'
  import { onDestroy } from 'svelte'
  import { api, type EntryView, type HostView } from '../api'
  import { cd, copyPath, join, openEditor, openInFiles, panes, parent, remoteFor, transfers } from '../files.svelte'
  import { bytes, t } from '../i18n'

  let { tabKey, host, ready }: { tabKey: number; host: HostView; ready: boolean } = $props()

  // Only once the session is in: its host key is settled then, so files never ask a second time.
  $effect(() => {
    if (ready) remoteFor(tabKey, host)
  })
  const r = $derived(panes[tabKey])

  const open = (e: EntryView) =>
    e.kind === 'file' ? openEditor(tabKey, join(r.path, e.name)) : cd(tabKey, join(r.path, e.name))

  // Files dropped from the system's file manager (Explorer, Finder) on this panel go up to its folder.
  let panel = $state<HTMLElement>()
  let dropping = $state(false)
  // Gone before the listener is in place: it is removed as soon as it is.
  let unlisten: (() => void) | undefined
  let gone = false
  api
    .onFileDrop(({ kind, paths, x, y }) => {
      const b = panel?.getBoundingClientRect()
      const inside = kind !== 'leave' && !!b?.width && x >= b.left && x <= b.right && y >= b.top && y <= b.bottom
      dropping = kind === 'over' && inside
      if (kind === 'drop' && inside) for (const p of paths) copyPath(null, p, tabKey)
    })
    .then((u) => (gone ? u() : (unlisten = u)))
  onDestroy(() => ((gone = true), unlisten?.()))
  const pct = (x: { done: number; total: number }) => (x.total ? Math.round((100 * x.done) / x.total) : 0)
  const mine = $derived(transfers.filter((x) => x.target.startsWith(`${tabKey}:`) && x.state !== 'done'))
</script>

<aside class="sftp" class:drop={dropping} bind:this={panel}>
  <div class="path">
    <button class="btn ghost icon" onclick={() => cd(tabKey, parent(r.path))} disabled={!r?.path || r.path === '/'} aria-label={t('files.up')}><ArrowUp size={15} /></button>
    <span class="mono where" title={r?.path}>{r?.path ?? ''}</span>
    <button class="btn ghost icon" onclick={() => cd(tabKey, r.path)} disabled={!r?.path} aria-label={t('files.refresh')}><RefreshCw size={14} /></button>
  </div>
  <button class="btn two" onclick={() => openInFiles(tabKey)} title={t('files.twoPanesHint')}><Columns2 size={15} />{t('files.twoPanes')}</button>
  {#if r?.error}<p class="err" role="alert">{r.error}</p>{/if}
  <ul aria-busy={r?.busy}>
    {#each r?.entries ?? [] as e (e.name)}
      <li>
        <button onclick={() => open(e)} title={e.name}>
          {#if e.kind === 'dir'}<Folder size={16} class="folder" />{:else if e.kind === 'symlink'}<FolderSymlink size={16} class="muted" />{:else}<File size={16} class="muted" />{/if}
          <span class="name">{e.name}</span>
          {#if e.kind === 'file'}<span class="muted size">{bytes(e.size)}</span>{/if}
        </button>
      </li>
    {:else}
      {#if r && !r.busy && !r.error}<li class="muted none">{t('files.empty')}</li>{/if}
    {/each}
  </ul>
  {#each mine as x (x.id)}
    <p class="transfer" class:err={x.state === 'failed'} title={x.label}>
      {x.state === 'failed' ? x.error : `${x.label.split('/').pop()} · ${pct(x)}%`}
    </p>
  {/each}
  <p class="muted drop">{t('files.dropHere')}</p>
</aside>

<style>
  .sftp.drop {
    outline: 2px dashed var(--accent);
    outline-offset: -4px;
  }
  .sftp {
    width: 300px;
    flex: none;
    display: flex;
    flex-direction: column;
    border-left: 1px solid var(--border);
    background: var(--surface);
  }
  @media (max-width: 720px) {
    .sftp {
      width: auto;
      height: 40%;
      border-left: 0;
      border-top: 1px solid var(--border);
    }
  }
  .path {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
    font-size: var(--font-size-sm);
  }
  .two {
    margin: var(--space-2) var(--space-2) 0;
    justify-content: center;
    gap: 6px;
    height: 30px;
    font-size: var(--font-size-sm);
  }
  .path .btn {
    width: 28px;
    height: 28px;
  }
  .where {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .transfer {
    margin: 0;
    padding: var(--space-1) var(--space-3);
    font-size: var(--font-size-xs);
    border-top: 1px solid var(--border);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .drop {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    font-size: var(--font-size-xs);
    border-top: 1px dashed var(--border);
  }
  .err {
    margin: var(--space-2) var(--space-3);
    color: var(--danger);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: var(--space-1) 0;
    overflow: auto;
    flex: 1;
  }
  li button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    height: 30px;
    padding: 0 var(--space-4);
    border: 0;
    background: none;
    color: inherit;
    cursor: pointer;
    text-align: left;
  }
  li button:hover {
    background: var(--surface-2);
  }
  li :global(.folder) {
    color: var(--accent);
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .size {
    font-size: var(--font-size-xs);
  }
  .none {
    padding: var(--space-3) var(--space-4);
  }
</style>
