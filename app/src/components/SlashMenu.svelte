<!-- The agent's slash commands (and the app's own) over the composer while a `/word` is typed. -->
<script module lang="ts">
  export interface SlashItem {
    /** As it is typed: `/compact`, `$skill`. */
    text: string
    description: string
    hint: string
    /** The app's own: run here, not sent to the agent. */
    run?: () => void
  }

  /** The commands a typed `/word` means: by the start of the name, then its inside, then the
   *  description. Null: no command is being typed. */
  export function matchCommands(draft: string, all: SlashItem[]): SlashItem[] | null {
    const m = /^([/$])(\S*)$/.exec(draft)
    if (!m) return null
    const pool = m[1] === '$' ? all.filter((c) => c.text.startsWith('$')) : all
    const q = m[2].toLowerCase()
    if (!q) return pool
    const rank = (c: SlashItem) => {
      const name = c.text.slice(1).toLowerCase()
      if (name.startsWith(q)) return 0
      if (name.includes(q)) return 1
      return q.length > 2 && c.description.toLowerCase().includes(q) ? 2 : 3
    }
    return pool
      .map((c) => ({ c, r: rank(c) }))
      .filter((x) => x.r < 3)
      .sort((a, b) => a.r - b.r)
      .map((x) => x.c)
  }
</script>

<script lang="ts">
  import { t } from '../i18n'

  let { items, at, about, onpick }: { items: SlashItem[]; at: number; /** Whose list it is: the agent and its version. */ about?: string; onpick: (c: SlashItem) => void } = $props()
  let list = $state<HTMLElement>()
  $effect(() => {
    list?.children[at]?.scrollIntoView({ block: 'nearest' })
  })
</script>

<div class="slash">
<div class="slash-list" id="slash-menu" role="listbox" aria-label={t('agent.commands')} bind:this={list}>
  {#each items as c, i (c.text)}
    <!-- The press leaves the focus (and a phone's keyboard) with the composer. -->
    <button type="button" id="slash-{i}" role="option" tabindex="-1" aria-selected={i === at} class="slash-row" class:on={i === at} onpointerdown={(e) => e.preventDefault()} onclick={() => onpick(c)}>
      <span class="slash-name mono">{c.text}{#if c.hint}<span class="slash-arg">{c.hint}</span>{/if}</span>
      <span class="slash-desc">{#if c.run}<span class="slash-app">Omnimea</span>{/if}{c.description}</span>
    </button>
  {/each}
</div>
{#if about}<div class="slash-about">{about}</div>{/if}
</div>

<style>
  .slash {
    max-width: 780px;
    box-sizing: border-box;
    margin: 0 auto var(--space-2);
    padding: 5px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
  }
  .slash-list {
    max-height: min(280px, 36dvh);
    overflow-y: auto;
  }
  .slash-about {
    padding: 5px 8px 1px;
    border-top: 1px solid var(--border);
    font-size: 11px;
    color: var(--text-2);
  }
  .slash-row {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding: 6px 8px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .slash-row.on,
  .slash-row:hover {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .slash-name,
  .slash-desc {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .slash-name {
    font-size: 13px;
    font-weight: 600;
  }
  .slash-arg {
    margin-left: 8px;
    font-weight: 400;
    color: var(--text-3);
  }
  .slash-desc {
    font-size: 11.5px;
    color: var(--text-2);
  }
  .slash-app {
    margin-right: 6px;
    color: var(--accent);
    font-weight: 600;
  }
</style>
