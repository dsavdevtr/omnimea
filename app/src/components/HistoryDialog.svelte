<!-- A file's local history: what earlier saves replaced. Restoring puts it in the editor as an
     edit, to be saved like any other (with the same checks). -->
<script lang="ts">
  import { api, errorText, type FileVersionView } from '../api'
  import { baseName, type EditorFile } from '../files.svelte'
  import { bytes, since, t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let { file, onclose }: { file: EditorFile; onclose: () => void } = $props()

  let versions = $state<FileVersionView[] | null>(null)
  let picked = $state('')
  let preview = $state('')
  let error = $state('')
  // svelte-ignore state_referenced_locally
  api.fileVersions(file.hostId, file.path).then((v) => (versions = v)).catch((e) => (error = errorText(e)))

  async function pick(id: string) {
    picked = id
    try {
      preview = await api.fileVersion(id)
    } catch (e) {
      error = errorText(e)
    }
  }

  function restore() {
    if (!picked) return
    file.content = preview
    onclose()
  }
</script>

<Dialog title={t('history.title', { name: baseName(file.path) })} onclose={onclose} onsubmit={restore} submit={t('history.restore')} busy={!picked} {error} width={760}>
  {#if versions && !versions.length}
    <p class="hint wide">{t('history.empty')}</p>
  {:else}
    <ul class="wide list">
      {#each versions ?? [] as v (v.id)}
        <li>
          <button type="button" class:on={v.id === picked} onclick={() => pick(v.id)}>
            <span>{t('host.seen', { t: since(v.saved_at) })}</span>
            <span class="muted">{new Date(v.saved_at).toLocaleString()}</span>
            <span class="muted size">{bytes(v.size)}</span>
          </button>
        </li>
      {/each}
    </ul>
    {#if picked}<pre class="wide preview mono">{preview}</pre>{/if}
    <p class="hint wide">{t('history.hint')}</p>
  {/if}
</Dialog>

<style>
  .list {
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 180px;
    overflow: auto;
  }
  .list button {
    display: flex;
    gap: var(--space-3);
    width: 100%;
    padding: var(--space-2) var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    cursor: pointer;
    text-align: left;
  }
  .list button:hover,
  .list button.on {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .size {
    margin-left: auto;
  }
  .preview {
    margin: 0;
    max-height: 280px;
    overflow: auto;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface);
    font-size: var(--font-size-sm);
    white-space: pre;
  }
</style>
