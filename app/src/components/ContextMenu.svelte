<!-- A right-click (or long-press) menu at a point: items with an icon, a key hint and one level of
     submenu. Arrows move, Enter or → opens, Esc or ← goes back; a click outside closes it.
     On a phone it is a sheet from the bottom with finger-sized rows, a title and a second line
     under an item (`hint`); a submenu replaces the list there, with a way back. -->
<script lang="ts" module>
  import type { Component } from 'svelte'

  export type MenuItem =
    | 'separator'
    | {
        label: string
        /** A second, smaller line (in the phone sheet and under the label elsewhere). */
        hint?: string
        icon?: Component<{ size?: number }>
        keys?: string
        danger?: boolean
        disabled?: boolean
        run?: () => void
        items?: MenuItem[]
      }
</script>

<script lang="ts">
  import { ChevronLeft, ChevronRight } from '@lucide/svelte'
  import { onMount, tick } from 'svelte'
  import { cssPx, registerBackHandler } from '../state.svelte'

  let {
    x,
    y,
    items,
    label,
    title,
    subtitle,
    onclose,
  }: { x: number; y: number; items: MenuItem[]; label: string; title?: string; subtitle?: string; onclose: () => void } = $props()
  // A phone: a sheet from the bottom instead of a small box at the finger.
  const sheet = matchMedia('(pointer: coarse) and (max-width: 720px)').matches
  // The open submenu, shown in place of the list in the sheet.
  const subParent = $derived.by(() => {
    const it = sheet && open !== null ? items[open] : undefined
    return it && it !== 'separator' && it.items ? it : null
  })
  $effect(() => registerBackHandler(() => (open !== null && sheet ? (open = null) : onclose(), true)))

  let root = $state<HTMLElement>()
  let pos = $state({ left: 0, top: 0 })
  let open = $state<number | null>(null)
  let subPos = $state({ left: 0, top: 0 })

  // Inside the window: flipped to the left or up when there is no room.
  function place(el: HTMLElement, px: number, py: number, alt = px) {
    const w = el.offsetWidth
    const h = el.offsetHeight
    return {
      left: px + w > innerWidth - 4 ? Math.max(4, alt - w) : px,
      top: py + h > innerHeight - 4 ? Math.max(4, innerHeight - h - 4) : py,
    }
  }
  onMount(async () => {
    await tick()
    if (root && !sheet) pos = place(root, x, y)
    root?.querySelector<HTMLElement>('[role=menuitem]:not([disabled])')?.focus()
  })

  async function openSub(i: number, button: HTMLElement) {
    open = i
    await tick()
    if (sheet) return void root?.querySelector<HTMLElement>('[role=menuitem]:not([disabled])')?.focus()
    const sub = root?.querySelector<HTMLElement>('.sub')
    const b = button.getBoundingClientRect()
    if (sub) subPos = place(sub, b.right - 2, b.top - 4, b.left + 2)
    sub?.querySelector<HTMLElement>('[role=menuitem]:not([disabled])')?.focus()
  }

  function choose(item: Exclude<MenuItem, 'separator'>, i: number, e: Event) {
    if (item.disabled) return
    if (item.items) return void openSub(i, e.currentTarget as HTMLElement)
    onclose()
    item.run?.()
  }

  function keydown(e: KeyboardEvent) {
    const list = (e.target as HTMLElement).closest('[role=menu]')
    const buttons = [...(list?.querySelectorAll<HTMLElement>(':scope > [role=menuitem]:not([disabled])') ?? [])]
    const at = buttons.indexOf(e.target as HTMLElement)
    if (e.key === 'Escape' || (e.key === 'ArrowLeft' && list?.classList.contains('sub'))) {
      e.preventDefault()
      if (open !== null && list?.classList.contains('sub')) {
        // Back to the item that opened the submenu.
        const opener = root?.querySelector<HTMLElement>(':scope > [aria-expanded=true]')
        open = null
        opener?.focus()
      } else onclose()
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      const n = buttons.length
      buttons[(at + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n]?.focus()
    } else if (e.key === 'ArrowRight' && (e.target as HTMLElement).dataset.sub) {
      e.preventDefault()
      ;(e.target as HTMLElement).click()
    }
  }
</script>

<svelte:window onblur={onclose} onresize={onclose} />
<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="scrim" class:dim={sheet} onpointerdown={onclose} oncontextmenu={(e) => (e.preventDefault(), onclose())}></div>
{#snippet row(item: Exclude<MenuItem, 'separator'>, i: number)}
  <button
    type="button"
    role="menuitem"
    class:danger={item.danger}
    class:open={open === i}
    disabled={item.disabled}
    aria-haspopup={item.items ? 'menu' : undefined}
    aria-expanded={item.items ? open === i : undefined}
    data-sub={item.items ? '1' : undefined}
    onclick={(e) => choose(item, i, e)}
    onpointerenter={(e) => (sheet || i < 0 ? undefined : item.items ? openSub(i, e.currentTarget) : (open = null))}
  >
    {#if item.icon}<item.icon size={sheet ? 20 : 15} />{:else}<span class="no-icon"></span>{/if}
    <span class="label">{item.label}{#if item.hint}<small>{item.hint}</small>{/if}</span>
    {#if item.keys}<kbd>{item.keys}</kbd>{/if}
    {#if item.items && !item.disabled}<ChevronRight size={14} class="chev" />{/if}
  </button>
{/snippet}
<div
  class="menu"
  class:sheet
  role="menu"
  aria-label={label}
  tabindex="-1"
  bind:this={root}
  style:left={sheet ? undefined : cssPx(pos.left)}
  style:top={sheet ? undefined : cssPx(pos.top)}
  onkeydown={keydown}
>
  {#if sheet}<div class="grab"></div>{/if}
  {#if subParent}
    {@const parent = subParent}
    <button type="button" role="menuitem" class="back" onclick={() => (open = null)}><ChevronLeft size={20} /><span class="label">{parent.label}</span></button>
    <hr />
    {#each parent.items ?? [] as s}
      {#if s === 'separator'}<hr />{:else}{@render row(s, -1)}{/if}
    {/each}
  {:else}
    {#if title}
      <div class="head"><b>{title}</b>{#if subtitle}<span class="mono">{subtitle}</span>{/if}</div>
    {/if}
    {#each items as item, i}
      {#if item === 'separator'}
        <hr />
      {:else}
        {@render row(item, i)}
        {#if !sheet && open === i && item.items}
          <div class="menu sub" role="menu" aria-label={item.label} tabindex="-1" style:left={cssPx(subPos.left)} style:top={cssPx(subPos.top)}>
            {#each item.items as s}
              {#if s === 'separator'}<hr />{:else}{@render row(s, -1)}{/if}
            {/each}
          </div>
        {/if}
      {/if}
    {/each}
  {/if}
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 90;
  }
  .menu {
    position: fixed;
    z-index: 91;
    min-width: 220px;
    max-width: min(320px, calc(var(--app-w, 100vw) - 8px));
    padding: 4px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--elevated);
    box-shadow: 0 10px 30px rgb(0 0 0 / 35%);
    outline: none;
  }
  button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 34px;
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text);
    font-size: var(--font-size-sm);
    text-align: left;
    cursor: pointer;
  }
  button:hover:not(:disabled),
  button:focus-visible,
  button.open {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
    outline: none;
  }
  button:disabled {
    color: var(--text-3);
    cursor: default;
  }
  button :global(svg) {
    flex: none;
    color: var(--text-2);
  }
  .danger,
  .danger :global(svg) {
    color: var(--danger);
  }
  .no-icon {
    width: 15px;
    flex: none;
  }
  .label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .label small {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-3);
    font-size: var(--font-size-xs);
    line-height: 1.3;
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px 10px 8px;
    border-bottom: 1px solid var(--border);
    margin-bottom: 4px;
  }
  .head b {
    font-weight: 600;
  }
  .head span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-3);
    font-size: var(--font-size-xs);
  }
  kbd {
    padding: 1px 6px;
    border: 1px solid var(--border);
    border-radius: 4px;
    color: var(--text-3);
    font: 11px/1.4 var(--font-mono);
  }
  hr {
    height: 1px;
    margin: 4px 2px;
    border: 0;
    background: var(--border);
  }
  @media (pointer: coarse) {
    button {
      min-height: 44px;
    }
  }
  /* The phone sheet: full width at the bottom, rows a finger tall, text at reading size. */
  .scrim.dim {
    background: var(--overlay, rgb(20 24 31 / 35%));
  }
  .menu.sheet {
    left: 0;
    right: 0;
    bottom: 0;
    max-width: none;
    max-height: calc(var(--app-h, 100dvh) * 0.85);
    overflow-y: auto;
    padding: 4px 8px calc(12px + env(safe-area-inset-bottom));
    border-radius: 18px 18px 0 0;
    border-width: 1px 0 0;
  }
  .sheet .grab {
    width: 40px;
    height: 5px;
    margin: 6px auto 8px;
    border-radius: 3px;
    background: var(--border-strong);
  }
  .sheet button {
    gap: 16px;
    min-height: 52px;
    padding: 0 12px;
    font-size: 16px;
  }
  .sheet .label small {
    font-size: 13px;
    white-space: normal;
  }
  .sheet .head {
    padding: 4px 12px 12px;
  }
  .sheet .head b {
    font-size: 18px;
  }
  .sheet .head span {
    font-size: 13px;
  }
  .sheet kbd {
    display: none;
  }
</style>
