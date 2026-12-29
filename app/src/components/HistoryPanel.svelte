<!-- This host's command history, newest first: paste a command into the terminal (not run), or
     keep it as a snippet of the vault. -->
<script lang="ts">
  import { api, errorText, type HostView } from '../api'
  import { t } from '../i18n'
  import { historyKept } from '../hints.svelte'
  import { loadShellHistory, pasteInto, shellHistoryOf } from '../sessions.svelte'

  let { tabKey, host }: { tabKey: number; host: HostView } = $props()
  let commands = $state<string[]>([])
  let filter = $state('')
  let note = $state('')
  // svelte-ignore state_referenced_locally
  // Typed in Omnimea first (newest first), then the shell's own history file.
  const load = () =>
    api
      .history(host.id)
      .then((c) => (commands = [...new Set([...c.reverse(), ...[...shellHistoryOf(tabKey)].reverse()])]))
      .catch((e) => (note = errorText(e)))
  // svelte-ignore state_referenced_locally
  void loadShellHistory(tabKey)
  $effect(() => {
    void historyKept.n
    load()
  })
  const shown = $derived(filter.trim() ? commands.filter((c) => c.toLowerCase().includes(filter.trim().toLowerCase())) : commands)

  async function keep(command: string) {
    note = ''
    try {
      const name = command.length > 40 ? `${command.slice(0, 39)}…` : command
      await api.saveSnippet({ name, command, tags: [], dangerous: false })
      note = t('panel.saved', { name })
    } catch (e) {
      note = errorText(e)
    }
  }
</script>

<aside class="side-panel" aria-label={t('panel.history')}>
  <input class="input" type="search" placeholder={t('panel.filter')} aria-label={t('panel.filter')} bind:value={filter} onfocus={load} />
  {#if note}<p class="muted note" role="status">{note}</p>{/if}
  <ul class="items">
    {#each shown as c (c)}
      <li class="cmd">
        <span class="mono" title={c}>{c}</span>
        <span class="acts">
          <button class="btn ghost small" onclick={() => keep(c)}>{t('panel.toSnippet')}</button>
          <button class="btn ghost small" onclick={() => pasteInto(tabKey, c)}>{t('panel.paste')}</button>
        </span>
      </li>
    {:else}
      <li class="muted empty">{commands.length ? t('panel.nothing') : t('panel.noHistory')}</li>
    {/each}
  </ul>
</aside>

<style>
  .note {
    margin: 0;
    font-size: var(--font-size-xs);
  }
  .cmd {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px 8px;
    border-radius: var(--radius-sm);
  }
  .cmd:hover,
  .cmd:focus-within {
    background: var(--surface-2);
  }
  .cmd .mono {
    font-size: var(--font-size-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .acts {
    display: flex;
    gap: 4px;
  }
  .small {
    height: 24px;
    padding: 0 8px;
    font-size: var(--font-size-xs);
  }
</style>
