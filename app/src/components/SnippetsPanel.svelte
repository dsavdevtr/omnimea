<!-- The vault's snippets beside a terminal: filter, run one in this session (its {{variables}}
     are asked first; dangerous ones on a production host ask again). -->
<script lang="ts">
  import { Play, TriangleAlert } from '@lucide/svelte'
  import { api, errorText, type SnippetView } from '../api'
  import { t } from '../i18n'
  import { runSnippet } from '../snippets.svelte'
  import { ui } from '../state.svelte'

  let all = $state<SnippetView[]>([])
  let filter = $state('')
  let error = $state('')
  $effect(() => {
    void ui.changes
    api.snippets().then((s) => (all = s)).catch((e) => (error = errorText(e)))
  })
  const shown = $derived.by(() => {
    const f = filter.trim().toLowerCase()
    return f ? all.filter((s) => `${s.name} ${s.command} ${s.tags.join(' ')}`.toLowerCase().includes(f)) : all
  })
</script>

<aside class="side-panel" aria-label={t('session.snippets')}>
  <input class="input" type="search" placeholder={t('panel.filter')} aria-label={t('panel.filter')} bind:value={filter} />
  {#if error}<p class="err" role="alert">{error}</p>{/if}
  <ul class="items">
    {#each shown as s (s.id)}
      <li>
        <button class="item" onclick={() => runSnippet(s)} title={s.command}>
          <span class="text">
            <strong>{s.name}{#if s.dangerous}&nbsp;<TriangleAlert size={12} class="danger" />{/if}</strong>
            <span class="mono muted">{s.command}</span>
          </span>
          <Play size={14} class="muted" />
        </button>
      </li>
    {:else}
      <li class="muted empty">{all.length ? t('panel.nothing') : t('panel.noSnippets')}</li>
    {/each}
  </ul>
  <button class="btn ghost" onclick={() => (ui.screen = 'snippets')}>{t('panel.allSnippets')}</button>
</aside>

<style>
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .text strong {
    font-size: var(--font-size-sm);
    font-weight: 600;
  }
  .text .mono {
    font-size: var(--font-size-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .text :global(.danger) {
    color: var(--danger);
    vertical-align: -1px;
  }
</style>
