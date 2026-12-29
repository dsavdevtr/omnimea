<!-- Search the terminal's output and scrollback (Enter: next, Shift+Enter: previous), and switch the
     grey suggestions from history on or off. -->
<script lang="ts">
  import { ChevronDown, ChevronUp, Search } from '@lucide/svelte'
  import { onDestroy } from 'svelte'
  import { t } from '../i18n'
  import { endFind, findIn } from '../sessions.svelte'
  import { ui } from '../state.svelte'

  let { tabKey }: { tabKey: number } = $props()
  let text = $state('')
  let missed = $state(false)
  const find = (back = false) => (missed = !!text && !findIn(tabKey, text, back))
  onDestroy(() => endFind(tabKey))
</script>

<aside class="side-panel" aria-label={t('find.title')}>
  <div class="field">
    <Search size={16} class="muted" />
    <!-- svelte-ignore a11y_autofocus -->
    <input
      class="input"
      type="search"
      autofocus
      placeholder={t('find.placeholder')}
      aria-label={t('find.placeholder')}
      bind:value={text}
      oninput={() => find()}
      onkeydown={(e) => e.key === 'Enter' && (e.preventDefault(), find(e.shiftKey))}
    />
    <button class="btn ghost icon" onclick={() => find(true)} disabled={!text} aria-label={t('find.prev')}><ChevronUp size={15} /></button>
    <button class="btn ghost icon" onclick={() => find()} disabled={!text} aria-label={t('find.next')}><ChevronDown size={15} /></button>
  </div>
  {#if missed}<p class="muted note" role="status">{t('find.none')}</p>{/if}
  <hr />
  <div class="row">
    <span>
      <strong>{t('find.hints')}</strong>
      <span class="muted note">{t('find.hintsHint')}</span>
    </span>
    <button class="switch" class:on={ui.hints} role="switch" aria-checked={ui.hints} aria-label={t('find.hints')} onclick={() => (ui.hints = !ui.hints)}></button>
  </div>
  <div class="row">
    <span>
      <strong>{t('find.colors')}</strong>
      <span class="muted note">{t('find.colorsHint')}</span>
    </span>
    <button class="switch" class:on={ui.termColors} role="switch" aria-checked={ui.termColors} aria-label={t('find.colors')} onclick={() => (ui.termColors = !ui.termColors)}></button>
  </div>
  <div class="row">
    <span>
      <strong>{t('find.pasteAsk')}</strong>
      <span class="muted note">{t('find.pasteAskHint')}</span>
    </span>
    <button class="switch" class:on={ui.pasteAsk} role="switch" aria-checked={ui.pasteAsk} aria-label={t('find.pasteAsk')} onclick={() => (ui.pasteAsk = !ui.pasteAsk)}></button>
  </div>
</aside>

<style>
  .field {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .field .input {
    flex: 1;
    min-width: 0;
  }
  .field .btn {
    width: 30px;
    height: 30px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .row > span {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: var(--font-size-sm);
  }
  .note {
    margin: 0;
    font-size: var(--font-size-xs);
  }
  hr {
    width: 100%;
    margin: 0;
    border: 0;
    border-top: 1px solid var(--border);
  }
</style>
