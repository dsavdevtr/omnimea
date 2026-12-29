<!-- Find where something is set: grep in a folder on the server; a result opens at its line. -->
<script lang="ts">
  import { api, errorText, type SearchView } from '../api'
  import { openEditor, panes } from '../files.svelte'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let { tabKey, dir, onclose }: { tabKey: number; dir: string; onclose: () => void } = $props()

  let pattern = $state('')
  let regex = $state(false)
  let found = $state<SearchView | null>(null)
  let error = $state('')
  let busy = $state(false)

  async function search() {
    const conn = panes[tabKey]?.conn
    if (conn === undefined) return
    busy = true
    error = ''
    try {
      found = await api.searchFiles(conn, dir, pattern, regex)
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }

  const rel = (p: string) => (p.startsWith(dir) ? p.slice(dir.length).replace(/^\//, '') : p)
  function open(path: string, line: number) {
    onclose()
    openEditor(tabKey, path, undefined, line)
  }
</script>

<Dialog title={t('search.title')} onclose={onclose} onsubmit={search} submit={t('search.find')} {error} {busy} width={760}>
  <p class="hint wide mono">{dir}</p>
  <label class="wide2">{t('search.pattern')}<input class="input mono" bind:value={pattern} required /></label>
  <label class="check">{t('search.regex')}<input type="checkbox" bind:checked={regex} /></label>
  {#if found}
    {#if found.matches.length}
      <ul class="wide results">
        {#each found.matches as m}
          <li>
            <button type="button" onclick={() => open(m.path, m.line)}>
              <span class="mono where">{rel(m.path)}:{m.line}</span>
              <span class="mono text">{m.text}</span>
            </button>
          </li>
        {/each}
      </ul>
      {#if found.truncated}<p class="hint wide">{t('search.more')}</p>{/if}
    {:else}
      <p class="hint wide">{t('search.none')}</p>
    {/if}
  {/if}
</Dialog>

<style>
  .check {
    align-self: end;
    height: 36px;
  }
  .results {
    margin: 0;
    padding: 0;
    list-style: none;
    max-height: 360px;
    overflow: auto;
  }
  .results button {
    display: flex;
    gap: var(--space-3);
    width: 100%;
    padding: 4px 8px;
    border: 0;
    border-radius: 4px;
    background: none;
    color: inherit;
    font-size: var(--font-size-sm);
    text-align: left;
    cursor: pointer;
  }
  .results button:hover {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .where {
    flex: none;
    color: var(--accent);
  }
  .text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: pre;
  }
</style>
