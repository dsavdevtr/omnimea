<!-- Several lines pasted where each runs as it comes (the program did not ask for bracketed
     paste): shown first, to read and correct; then sent line by line (pasteInto). -->
<script lang="ts">
  import { t } from '../i18n'
  import { focusTerm, pasteAsk, pasteInto } from '../sessions.svelte'
  import { ui } from '../state.svelte'
  import Dialog from './Dialog.svelte'

  const key = pasteAsk.key
  let text = $state(pasteAsk.text)
  let always = $state(false)
  const coarse = matchMedia('(pointer: coarse)').matches
  const lines = $derived(text.replace(/\r\n?/g, '\n').replace(/\n+$/, '').split('\n').length)

  function close() {
    pasteAsk.key = -1
    pasteAsk.text = ''
    setTimeout(() => focusTerm(key))
  }
  function run() {
    if (always) ui.pasteAsk = false
    const edited = text
    close()
    pasteInto(key, edited, true)
  }
</script>

<Dialog title={t('paste.title', { n: lines })} submit={t('paste.run')} onclose={close} onsubmit={run} width={600}>
  <p class="wide note muted">{t('paste.note')}</p>
  <!-- Focused for a correction on a computer; a phone keyboard would cover the dialog. -->
  <!-- svelte-ignore a11y_autofocus -->
  <textarea class="wide input mono" bind:value={text} rows={Math.min(12, Math.max(3, lines + 1))} spellcheck="false" autocapitalize="off" autofocus={!coarse} aria-label={t('paste.text')}></textarea>
  <label class="wide check"><input type="checkbox" bind:checked={always} />{t('paste.always')}</label>
</Dialog>

<style>
  .note {
    margin: 0;
    font-size: var(--font-size-sm);
  }
  textarea {
    resize: vertical;
    min-height: 80px;
    white-space: pre;
    overflow: auto;
    font-family: var(--font-mono);
    font-size: 13px;
    line-height: 1.4;
  }
  .check {
    flex-direction: row !important;
    align-items: center;
    gap: 8px !important;
  }
</style>
