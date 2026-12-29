<script module lang="ts">
  import type { AcpOption, AcpOptionValue } from '../api'
  import { t as tr } from '../i18n'
  import { risky, SKIP_MODE } from '../agent/acpopen'

  const MODES = ['default', 'acceptEdits', 'accept-edits', 'plan', 'auto', 'dontAsk', 'bypassPermissions', 'read-only', 'workspace-write', 'agent', 'agent-full-access', 'build', SKIP_MODE]
  /** The usual permission modes in the interface's language, others in the agent's words. */
  const known = (o: AcpOption, v: AcpOptionValue) => o.category === 'mode' && MODES.includes(v.id)
  export function valueName(o: AcpOption, v: AcpOptionValue): string {
    if (known(o, v)) return tr(`agent.mode.${v.id}` as 'agent.mode.plan')
    if (v.id === 'on' || v.id === 'off') return tr(`agent.opt.${v.id}`)
    if (o.id === 'collaboration_mode' && (v.id === 'default' || v.id === 'plan')) return tr(`agent.opt.collab.${v.id}`)
    return v.label
  }
  export function valueHint(o: AcpOption, v: AcpOptionValue): string {
    if (known(o, v)) return tr(`agent.modeHint.${v.id}` as 'agent.modeHint.plan')
    if (o.id === 'fast-mode' && v.id === 'on') return tr('agent.opt.fastHint')
    if (o.id === 'collaboration_mode' && v.id === 'plan') return tr('agent.modeHint.plan')
    return o.id === 'fast-mode' ? '' : v.description
  }
  export function optionName(o: AcpOption): string {
    if (o.category === 'mode') return tr('agent.opt.mode')
    if (o.id === 'fast-mode') return tr('agent.opt.fast')
    if (o.id === 'collaboration_mode') return tr('agent.opt.collab')
    return o.name
  }

  /** What is in use, in a few words: the permission mode, and the other options not at their first value. */
  export function optionsSummary(options: AcpOption[]): string {
    const mode = options.find((o) => o.category === 'mode')
    const v = mode?.values.find((v) => v.id === mode.current)
    const rest = options.filter((o) => o !== mode && o.current && o.current !== o.values[0]?.id).map(optionName)
    return [...(mode && v ? [valueName(mode, v)] : []), ...rest].join(' · ')
  }
</script>

<!-- The agent's options over ACP: how it asks for permission, Codex's fast and plan modes. -->
<script lang="ts">
  import { Check, LoaderCircle, TriangleAlert, X } from '@lucide/svelte'
  import { t } from '../i18n'
  import { registerBackHandler } from '../state.svelte'

  let {
    options,
    open = $bindable(false),
    facts = [],
    onSelect,
  }: { options: AcpOption[]; /** How the chat was opened: its other folders, the sandbox. */ facts?: { text: string; risky?: boolean }[]; open?: boolean; onSelect: (o: AcpOption, value: string) => Promise<void> } = $props()

  let root = $state<HTMLElement>()
  let sending = $state('')

  async function choose(o: AcpOption, v: AcpOptionValue) {
    if (sending || v.id === o.current) return
    sending = `${o.id}=${v.id}`
    try {
      await onSelect(o, v.id)
    } finally {
      sending = ''
    }
  }

  $effect(() => {
    if (!open) return
    const outside = (e: PointerEvent) => {
      const at = e.target as Element
      // Its button closes it by itself; the warning dialog is over it.
      if (!root?.contains(at) && !at.closest?.('.opts-chip, dialog, [role=dialog], [role=alertdialog]')) open = false
    }
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') open = false
    }
    const offBack = registerBackHandler(() => (open ? ((open = false), true) : false))
    document.addEventListener('pointerdown', outside)
    document.addEventListener('keydown', key)
    return () => {
      offBack()
      document.removeEventListener('pointerdown', outside)
      document.removeEventListener('keydown', key)
    }
  })
</script>

{#if open}
  <section class="opts-card" bind:this={root} aria-label={t('agent.options')}>
    <div class="opts-top">
      <span>{t('agent.options')}</span>
      <button type="button" class="btn ghost icon small" onclick={() => (open = false)} aria-label={t('dialog.close')}><X size={14} /></button>
    </div>
    {#each options as o (o.id)}
      <div class="opts-name">{optionName(o)}</div>
      <div role="radiogroup" aria-label={optionName(o)}>
        {#each o.values as v (v.id)}
          {@const hint = valueHint(o, v)}
          <button type="button" role="radio" class="opts-row" class:on={o.current === v.id} class:risky={risky(v.id)} aria-checked={o.current === v.id} onclick={() => void choose(o, v)}>
            <span class="opts-text">
              <span class="opts-label">{#if risky(v.id)}<TriangleAlert size={13} />{/if}{valueName(o, v)}</span>
              {#if hint}<span class="opts-hint">{hint}</span>{/if}
            </span>
            {#if sending === `${o.id}=${v.id}`}<LoaderCircle size={15} class="spin" />{:else if o.current === v.id}<Check size={15} />{/if}
          </button>
        {/each}
      </div>
    {/each}
    {#each facts as f (f.text)}
      <p class="opts-fact" class:risky={f.risky}>{f.text}</p>
    {/each}
  </section>
{/if}

<style>
  .opts-card {
    max-width: 780px;
    max-height: min(420px, 52dvh);
    overflow-y: auto;
    box-sizing: border-box;
    margin: 0 auto var(--space-2);
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--surface);
  }
  .opts-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-left: 6px;
    font-size: 13px;
    font-weight: 600;
  }
  .opts-name {
    padding: 6px 6px 3px;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text-2);
  }
  .opts-row {
    width: 100%;
    min-height: 40px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 8px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .opts-row:hover {
    background: var(--surface-2);
  }
  .opts-row.on {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .opts-row.risky.on {
    background: color-mix(in srgb, var(--danger) 14%, transparent);
  }
  .opts-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .opts-label {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 13.5px;
    font-weight: 500;
  }
  .opts-fact {
    margin: 0;
    padding: 6px;
    font-size: 12px;
    line-height: 1.4;
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .opts-fact.risky,
  .risky .opts-label {
    color: var(--danger);
  }
  .opts-hint {
    font-size: 11.5px;
    line-height: 1.35;
    color: var(--text-2);
  }
</style>
