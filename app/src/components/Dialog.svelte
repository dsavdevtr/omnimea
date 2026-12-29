<!-- Modal form: title, fields (children), error, and a footer with an optional delete that asks twice. -->
<script lang="ts">
  import { Trash2, X } from '@lucide/svelte'
  import type { Snippet } from 'svelte'
  import { t } from '../i18n'

  let {
    title,
    onclose,
    onsubmit,
    ondelete,
    error = '',
    busy = false,
    submit = t('dialog.save'),
    cancel = t('dialog.cancel'),
    danger = false,
    width = 640,
    dirty = false,
    children,
  }: {
    title: string
    onclose: () => void
    onsubmit: () => void | Promise<void>
    ondelete?: () => void | Promise<void>
    error?: string
    busy?: boolean
    submit?: string
    /** The other button: «Close» where nothing is being edited. */
    cancel?: string
    /** The submit button in the danger colour (deleting, replacing, dropping edits). */
    danger?: boolean
    width?: number
    /** Something was typed: a click beside the form does not close it (a click that brings the
     *  window back after Alt+Tab lands there too). The close button, Cancel and Esc still do. */
    dirty?: boolean
    children: Snippet
  } = $props()

  // Deleting leaves a final tombstone in the vault: the first click only asks.
  let confirming = $state(false)
  let el: HTMLDialogElement
  // A modal <dialog> keeps focus inside, closes on Escape and makes the page behind inert.
  $effect(() => el.showModal())

  function submitForm(e: SubmitEvent) {
    e.preventDefault()
    onsubmit()
  }
</script>

<dialog
  bind:this={el}
  class="dialog card"
  style:width="{width}px"
  aria-labelledby="dlg-title"
  oncancel={(e) => (e.preventDefault(), onclose())}
  onclick={(e) => e.target === el && !dirty && onclose()}
>
  <!-- Hosts, users, keys, addresses: no capital first letter from phone keyboards. -->
  <form onsubmit={submitForm} autocapitalize="none">
    <header>
      <h2 id="dlg-title">{title}</h2>
      <button type="button" class="btn ghost icon" onclick={onclose} aria-label={t('dialog.close')}><X size={18} /></button>
    </header>

    <!-- Only the fields scroll: the title and the buttons stay in sight on any screen. -->
    <div class="body"><div class="grid">{@render children()}</div></div>

    {#if error}<p class="error" role="alert">{error}</p>{/if}

    <footer>
      {#if ondelete}
        <button type="button" class="btn ghost danger" onclick={() => (confirming ? ondelete() : (confirming = true))}>
          <Trash2 size={16} />{confirming ? t('dialog.deleteSure') : t('dialog.delete')}
        </button>
      {/if}
      <span class="spacer"></span>
      <button type="button" class="btn" onclick={onclose}>{cancel}</button>
      <button type="submit" class="btn {danger ? 'destroy' : 'accent'}" disabled={busy}>{submit}</button>
    </footer>
  </form>
</dialog>

<style>
  .dialog {
    max-width: calc(var(--app-w, 100vw) - 32px);
    /* dvh: the height left above a phone's keyboard. */
    max-height: calc(var(--app-h, 100dvh) * 0.9);
    overflow: hidden;
    padding: 0;
    border: 1px solid var(--border);
    background: var(--elevated);
    color: var(--text);
    box-shadow: var(--shadow);
  }
  .dialog::backdrop {
    background: var(--overlay, rgb(0 0 0 / 0.55));
  }
  form {
    display: flex;
    flex-direction: column;
    max-height: inherit;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-5) var(--space-5) var(--space-4);
  }
  .body {
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    /* Room for focus rings at the edges of the scrolled area. */
    padding: 2px var(--space-5) var(--space-4);
  }
  h2 {
    margin: 0;
    font-size: var(--font-size-xl);
    font-weight: 600;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr 1fr;
    gap: var(--space-3) var(--space-4);
  }
  .grid :global(label) {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
  .grid :global(.wide) {
    grid-column: 1 / -1;
  }
  .grid :global(.wide2) {
    grid-column: span 2;
  }
  /* Phones: two columns, so fields stay wide enough to type in. */
  @media (max-width: 720px) {
    header {
      padding: var(--space-4) var(--space-4) var(--space-3);
    }
    .body {
      padding: 2px var(--space-4) var(--space-3);
    }

    .grid {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    }
  }
  .grid :global(textarea.input) {
    height: auto;
    padding: var(--space-2) var(--space-3);
    resize: vertical;
  }
  .grid :global(select.input) {
    appearance: auto;
  }
  .grid :global(label.check) {
    flex-direction: row;
    align-items: center;
    gap: var(--space-2);
    color: var(--text);
  }
  .grid :global(.check input) {
    accent-color: var(--accent);
  }
  .grid :global(.hint) {
    margin: 0;
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
  .error {
    margin: 0 var(--space-5) var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger);
    overflow-wrap: anywhere;
  }
  footer {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin: 0 var(--space-5);
    padding: var(--space-4) 0 var(--space-5);
    border-top: 1px solid var(--border);
  }
  .spacer {
    flex: 1;
  }
  @media (max-width: 720px) {
    footer,
    .error {
      margin-inline: var(--space-4);
    }
    footer {
      padding-block: var(--space-3);
    }
  }
</style>
