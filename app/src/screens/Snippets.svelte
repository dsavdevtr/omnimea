<!-- Saved commands with {{variables}}; run in the open session from here or from the palette. -->
<script lang="ts">
  import { Pencil, Play, Plus, TriangleAlert } from '@lucide/svelte'
  import { api, errorText, type SnippetView } from '../api'
  import SnippetDialog from '../components/SnippetDialog.svelte'
  import { t } from '../i18n'
  import { sessions } from '../sessions.svelte'
  import { runSnippet } from '../snippets.svelte'

  let snippets = $state<SnippetView[]>([])
  let tag = $state('')
  let error = $state('')
  let editing = $state<SnippetView | 'new' | null>(null)

  async function load() {
    try {
      snippets = await api.snippets()
    } catch (e) {
      error = errorText(e)
    }
  }
  load()

  const tags = $derived([...new Set(snippets.flatMap((s) => s.tags))].sort())
  const shown = $derived(tag ? snippets.filter((s) => s.tags.includes(tag)) : snippets)
  const session = $derived(sessions.tabs.find((x) => x.key === sessions.active && x.state === 'open'))
</script>

<div class="page">
  <div class="page-head">
    <h1>{t('nav.snippets')}</h1>
    <span class="spacer"></span>
    <button class="btn accent" onclick={() => (editing = 'new')}><Plus size={16} />{t('snippets.new')}</button>
  </div>
  {#if error}<p class="page-error" role="alert">{error}</p>{/if}
  {#if tags.length}
    <div class="filters">
      <button class="chip" class:active={!tag} onclick={() => (tag = '')}>{t('filter.all')}</button>
      {#each tags as tg}<button class="chip" class:active={tag === tg} onclick={() => (tag = tag === tg ? '' : tg)}>#{tg}</button>{/each}
    </div>
  {/if}
  <div class="list">
    {#each shown as s (s.id)}
      <div class="snippet card">
        <div class="top">
          <strong>{s.name}</strong>
          {#if s.dangerous}<span class="badge prod"><TriangleAlert size={11} />&nbsp;{t('snippets.dangerousShort')}</span>{/if}
          {#each s.tags as tg}<span class="muted tag">#{tg}</span>{/each}
          <span class="acts">
            <button class="btn ghost icon" onclick={() => (editing = s)} aria-label="{t('host.edit')} {s.name}"><Pencil size={15} /></button>
            <button class="btn" onclick={() => runSnippet(s)} disabled={!session} title={session ? t('snippets.into', { host: session.host.name }) : t('snippets.noSession')}>
              <Play size={15} />{t('snippets.use')}
            </button>
          </span>
        </div>
        <pre class="mono">{s.command}</pre>
      </div>
    {:else}
      <p class="muted">{t('snippets.empty')}</p>
    {/each}
  </div>
</div>

{#if editing}
  <SnippetDialog snippet={editing === 'new' ? undefined : editing} onclose={(changed) => ((editing = null), changed && load())} />
{/if}

<style>
  .filters {
    display: flex;
    gap: var(--space-2);
    margin-bottom: var(--space-4);
    flex-wrap: wrap;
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
  .list {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .snippet {
    padding: var(--space-3) var(--space-4);
  }
  .top {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .top strong {
    font-weight: 600;
  }
  .tag {
    font-size: var(--font-size-sm);
  }
  .spacer {
    flex: 1;
  }
  .acts {
    display: flex;
    gap: var(--space-2);
    margin-left: auto;
  }
  pre {
    margin: var(--space-2) 0 0;
    font-size: var(--font-size-sm);
    color: var(--text-2);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
