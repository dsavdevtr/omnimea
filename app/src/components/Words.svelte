<!-- The 24 words of a recovery phrase, numbered; printing shows only them. -->
<script lang="ts">
  import { holdSecureScreen } from '../secure'

  let { words }: { words: string[] } = $props()
  $effect(holdSecureScreen)
</script>

<ol class="words">
  {#each words as w}
    <li><span class="mono">{w}</span></li>
  {/each}
</ol>

<style>
  .words {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
    counter-reset: w;
  }
  @media (max-width: 480px) {
    .words {
      grid-template-columns: repeat(2, 1fr);
    }
  }
  .words li {
    counter-increment: w;
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 7px var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }
  .words li::before {
    content: counter(w);
    width: 18px;
    color: var(--text-3);
    font-size: var(--font-size-xs);
    text-align: right;
  }
  /* Printing shows only the words. */
  @media print {
    :global(body *) {
      visibility: hidden;
    }
    .words,
    .words * {
      visibility: visible;
    }
    .words {
      position: absolute;
      inset: 0 auto auto 0;
    }
  }
</style>
