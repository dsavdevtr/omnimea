<!-- Terminal colour schemes as cards with a preview (settings, host and group dialogs).
     `inherit`: the label of the first card, "no scheme of its own" (value ''); none in settings.
     `compact`: one line with the chosen scheme, the cards open under it (dialogs on short screens). -->
<script lang="ts">
  import { schemeColors, schemes } from '../design/schemes'
  import { ChevronDown } from '@lucide/svelte'
  import { ui } from '../state.svelte'

  let { value = $bindable(), label, inherit, compact = false }: { value: string; label: string; inherit?: string; compact?: boolean } = $props()
  let open = $state(false)
  const keys = ['red', 'green', 'yellow', 'blue', 'magenta', 'cyan'] as const
  const cards = $derived([...(inherit === undefined ? [] : [['', inherit]]), ...Object.entries(schemes).map(([id, sc]) => [id, sc.name])])
</script>

{#snippet preview(id: string)}
  {@const c = schemeColors(id || null, ui.theme, ui.accent)}
  <span class="preview" class:inherit={!id} style:background={c.background} style:color={c.foreground}>
    <span class="mono">$_</span>
    {#each keys as k}<i style:background={c[k]}></i>{/each}
  </span>
{/snippet}

{#snippet grid()}
  <div class="schemes" role="radiogroup" aria-label={label}>
    {#each cards as [id, name] (id)}
      <button type="button" class="scheme" class:on={value === id} role="radio" aria-checked={value === id} onclick={() => ((value = id), (open = false))}>
        {@render preview(id)}
        <span class="name">{name}</span>
      </button>
    {/each}
  </div>
{/snippet}

{#if compact}
  <details class="pick" bind:open>
    <summary class="input">
      {@render preview(value)}
      <span class="name">{cards.find(([id]) => id === value)?.[1] ?? value}</span>
      <ChevronDown size={16} class="muted" />
    </summary>
    {@render grid()}
  </details>
{:else}
  {@render grid()}
{/if}

<style>
  .pick summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    cursor: pointer;
    list-style: none;
  }
  .pick summary::-webkit-details-marker {
    display: none;
  }
  .pick summary .preview {
    width: 112px;
    flex: none;
  }
  .pick summary .name {
    flex: 1;
    color: var(--text);
  }
  .pick[open] summary {
    margin-bottom: var(--space-2);
  }
  .schemes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(112px, 1fr));
    gap: var(--space-2);
    width: 100%;
  }
  .scheme {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 6px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    font-size: var(--font-size-xs);
    cursor: pointer;
    text-align: left;
  }
  .scheme.on {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
    color: var(--text);
  }
  .preview {
    display: flex;
    align-items: center;
    gap: 3px;
    height: 24px;
    padding: 0 8px;
    border-radius: 4px;
  }
  .preview.inherit {
    outline: 1px dashed var(--border);
  }
  .preview .mono {
    margin-right: auto;
    font-size: var(--font-size-sm);
  }
  .preview i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
