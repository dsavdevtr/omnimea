<!-- Asked by trusting(): trust this host's key? Or a WebDAV server's certificate (kind 'cert'). -->
<script lang="ts">
  import { ShieldQuestion } from '@lucide/svelte'
  import { t } from '../i18n'
  import type { trust } from '../trust.svelte'
  import Dialog from './Dialog.svelte'

  let { ask }: { ask: NonNullable<typeof trust.ask> } = $props()
  const [title, text, check, accept] = $derived(
    ask.kind === 'cert'
      ? (['trust.certTitle', 'trust.certText', 'trust.certCheck', 'trust.certAccept'] as const)
      : ask.kind === 'certChanged'
        ? (['trust.certChangedTitle', 'trust.certChangedText', 'trust.certCheck', 'trust.certChangedAccept'] as const)
        : (['trust.title', 'trust.text', 'trust.check', 'trust.accept'] as const),
  )
</script>

<Dialog title={t(title, { host: ask.host })} onclose={() => ask.answer(false)} onsubmit={() => ask.answer(true)} submit={t(accept)} width={520}>
  <p class="hint wide"><ShieldQuestion size={16} /> {t(text)}</p>
  <code class="fp wide mono">{ask.fingerprint}</code>
  <p class="hint wide">{t(check)}</p>
</Dialog>

<style>
  .fp {
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  p :global(svg) {
    vertical-align: -3px;
    color: var(--warning);
  }
</style>
