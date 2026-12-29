<script lang="ts">
  import type { question } from '../confirm.svelte'
  import Dialog from './Dialog.svelte'

  let { ask }: { ask: NonNullable<typeof question.ask> } = $props()
  // svelte-ignore state_referenced_locally
  let value = $state(ask.input?.value ?? '')
</script>

<Dialog title={ask.title} onclose={() => ask.answer(false)} onsubmit={() => ask.answer(true, value)} submit={ask.ok} danger={!ask.input} width={480}>
  {#if ask.text}<p class="hint wide">{ask.text}</p>{/if}
  {#if ask.input}
    <label class="field wide">
      <span>{ask.input.label}</span>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="input" bind:value autofocus autocomplete="off" spellcheck="false" />
    </label>
  {/if}
</Dialog>
