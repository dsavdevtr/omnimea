<!-- Pick a folder on a host instead of typing its path: its subfolders over SFTP, up and into them,
     then "Choose this folder". `list` reads a folder (`~` is the login's home). -->
<script lang="ts">
  import { ArrowUp, Folder, FolderCheck, LoaderCircle, X } from '@lucide/svelte'
  import { errorText, type EntryView } from '../api'
  import { t } from '../i18n'
  import { registerBackHandler } from '../state.svelte'
  import { untrack } from 'svelte'

  let { start, list, onpick, onclose }: { start: string; list: (dir: string) => Promise<EntryView[]>; onpick: (path: string) => void; onclose: () => void } =
    $props()

  let path = $state('')
  let dirs = $state<string[]>([])
  let busy = $state(false)
  let error = $state('')
  let asked = 0

  const clean = (p: string) => p.replace(/\/{2,}/g, '/').replace(/(.)\/$/, '$1') || '/'
  const into = (name: string) => clean(path === '/' ? `/${name}` : `${path}/${name}`)
  function up(): string {
    if (path === '/') return '/'
    if (path === '~' || path.endsWith('/..')) return clean(`${path}/..`)
    const i = path.lastIndexOf('/')
    return i <= 0 ? (path.startsWith('/') ? '/' : clean(`${path}/..`)) : path.slice(0, i)
  }

  async function go(next: string) {
    const n = ++asked
    busy = true
    error = ''
    try {
      const entries = await list(next)
      if (n !== asked) return
      path = next
      dirs = entries
        .filter((e) => (e.kind === 'dir' || e.kind === 'symlink') && e.name !== '.' && e.name !== '..')
        .map((e) => e.name)
        .sort((a, b) => Number(a.startsWith('.')) - Number(b.startsWith('.')) || a.localeCompare(b))
    } catch (e) {
      if (n === asked) error = errorText(e)
    } finally {
      if (n === asked) busy = false
    }
  }
  // Opened once at `start`; moving around is the picker's own.
  $effect(() => untrack(() => void go(clean(start.trim() || '~'))))

  $effect(() => registerBackHandler(() => (onclose(), true)))
  let el = $state<HTMLDialogElement>()
  $effect(() => {
    if (el && !el.open) el.showModal()
  })
</script>

<!-- A modal <dialog>: it stacks over another modal dialog (Sync's forms are ones). -->
<dialog
  bind:this={el}
  class="fp-dialog"
  aria-label={t('folder.title')}
  oncancel={(e) => (e.preventDefault(), onclose())}
>
  <div class="fp">
    <div class="fp-head">
      <strong>{t('folder.title')}</strong>
      <button type="button" class="btn ghost icon small" onclick={onclose} aria-label={t('dialog.close')}><X size={15} /></button>
    </div>
    <div class="fp-path">
      <button type="button" class="btn ghost icon small" onclick={() => go(up())} disabled={busy || path === '/'} aria-label={t('folder.up')} title={t('folder.up')}><ArrowUp size={14} /></button>
      <span class="mono" title={path}>{path.length > 52 ? `…${path.slice(-51)}` : path}</span>
      {#if busy}<LoaderCircle size={14} class="spin" />{/if}
    </div>
    <ul class="fp-list" aria-label={t('folder.subfolders')}>
      {#each dirs as d (d)}
        <li><button type="button" class="fp-dir" onclick={() => go(into(d))}><Folder size={14} /><span>{d}</span></button></li>
      {:else}
        {#if !busy && !error}<li class="muted fp-empty">{t('folder.none')}</li>{/if}
      {/each}
    </ul>
    {#if error}<p class="fp-err" role="alert">{error}</p>{/if}
    <div class="fp-foot">
      <button type="button" class="btn ghost" onclick={onclose}>{t('dialog.cancel')}</button>
      <button type="button" class="btn accent" disabled={busy || !!error} onclick={() => onpick(path)}><FolderCheck size={14} />{t('folder.choose')}</button>
    </div>
  </div>
</dialog>

<style>
  .fp-dialog {
    padding: 0;
    border: 0;
    background: transparent;
    max-width: calc(var(--app-w, 100vw) - 32px);
    overflow: visible;
  }
  .fp-dialog::backdrop {
    background: rgb(0 0 0 / 0.45);
  }
  .fp {
    width: min(480px, 100%);
    max-height: min(560px, calc(var(--app-h, 100dvh) * 0.9));
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
    box-shadow: 0 12px 40px rgb(0 0 0 / 0.35);
  }
  .fp-head,
  .fp-path,
  .fp-foot {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .fp-head strong {
    flex: 1;
  }
  .fp-path span {
    min-width: 0;
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fp-list {
    list-style: none;
    margin: 0;
    padding: 4px;
    min-height: 160px;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg);
  }
  .fp-dir {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 34px;
    padding: 4px 8px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .fp-dir:hover {
    background: var(--surface-2);
  }
  .fp-empty {
    padding: 10px;
  }
  .fp-err {
    margin: 0;
    color: var(--danger);
    font-size: var(--font-size-sm);
  }
  .fp-foot {
    justify-content: flex-end;
  }
</style>
