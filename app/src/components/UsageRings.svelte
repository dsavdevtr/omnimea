<script lang="ts">
  import { RefreshCw } from '@lucide/svelte'
  import type { UsageMetrics } from '../api'
  import { limitNow } from '../agent/limits.svelte'
  import { since, t } from '../i18n'
  import { cssPx, registerBackHandler } from '../state.svelte'
  import { whileVisible } from '../visible'

  interface Props {
    usage: UsageMetrics | null
    probing?: boolean
    onRefresh?: () => void
  }

  let { usage, probing = false, onRefresh }: Props = $props()
  let open = $state(false)
  let wrapEl = $state<HTMLDivElement | null>(null)
  let popTop = $state(148)
  let now = $state(Date.now())
  $effect(() => {
    void usage
    now = Date.now()
    return whileVisible(() => (now = Date.now()), 30_000)
  })

  $effect(() => {
    if (!open) return
    const onDocClick = (e: MouseEvent) => {
      if (wrapEl && !wrapEl.contains(e.target as Node)) open = false
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') open = false
    }
    const offBack = registerBackHandler(() => {
      if (!open) return false
      open = false
      return true
    })
    document.addEventListener('pointerdown', onDocClick)
    document.addEventListener('keydown', onKey)
    return () => {
      offBack()
      document.removeEventListener('pointerdown', onDocClick)
      document.removeEventListener('keydown', onKey)
    }
  })

  const clamp = (v: number | null | undefined) => (v == null ? null : Math.max(0, Math.min(100, v)))
  const ctx = $derived(clamp(usage?.context_pct))
  const now5h = $derived(limitNow(usage?.limit_5h_pct ?? null, usage?.limit_5h_detail ?? null, usage?.limit_5h_resets_at, now))
  const nowW = $derived(limitNow(usage?.limit_weekly_pct ?? null, usage?.limit_weekly_detail ?? null, usage?.limit_weekly_resets_at, now))
  const lim5h = $derived(clamp(now5h.pct))
  const limW = $derived(clamp(nowW.pct))
  /** Kept limits of a while ago say so. */
  const age = $derived(usage?.limits_at && now - usage.limits_at > 120_000 ? since(usage.limits_at) : '')

  /** Context fills up with constant neutral-blue color (never changes color). */
  function contextColor(pct: number | null): string {
    return pct === null ? 'var(--border)' : '#38bdf8'
  }

  /** Quotas drain down from 100% (green) toward 0% (red). */
  function quotaColor(remainingPct: number | null): string {
    if (remainingPct === null) return 'var(--border)'
    if (remainingPct <= 20) return '#ef4444'
    if (remainingPct <= 50) return '#f59e0b'
    return '#22c55e'
  }

  function dash(r: number, pct: number | null): string {
    const c = 2 * Math.PI * r
    if (pct === null) return `0 ${c}`
    const filled = (c * pct) / 100
    return `${filled.toFixed(2)} ${c.toFixed(2)}`
  }

  const rows = $derived([
    {
      label: t('agent.usageContext'),
      pct: ctx,
      detail: usage?.context_detail,
      color: contextColor(ctx),
    },
    {
      label: t('agent.usage5h'),
      pct: lim5h,
      detail: now5h.detail,
      color: quotaColor(lim5h),
    },
    {
      label: t('agent.usageWeekly'),
      pct: limW,
      detail: nowW.detail,
      color: quotaColor(limW),
    },
  ])
</script>

<div class="rings-wrap" bind:this={wrapEl}>
  <button
    type="button"
    class="rings-btn"
    class:active={open}
    title={t('agent.usageTitle')}
    aria-label={t('agent.usageTitle')}
    aria-expanded={open}
    onclick={() => {
      if (!open && wrapEl) popTop = Math.round(wrapEl.getBoundingClientRect().bottom + 6)
      open = !open
      if (open && (lim5h === null || limW === null || Date.now() - (usage?.limits_at ?? 0) > 60_000)) onRefresh?.()
    }}
  >
    <svg viewBox="0 0 36 36" width="26" height="26" aria-hidden="true">
      <g transform="rotate(-90 18 18)">
        <circle cx="18" cy="18" r="14.5" class="track" stroke-width="2.7" />
        <circle cx="18" cy="18" r="14.5" fill="none" stroke={contextColor(ctx)} stroke-width="2.7" stroke-linecap="round" stroke-dasharray={dash(14.5, ctx)} />

        <circle cx="18" cy="18" r="10.2" class="track" stroke-width="2.6" />
        <circle cx="18" cy="18" r="10.2" fill="none" stroke={quotaColor(lim5h)} stroke-width="2.6" stroke-linecap="round" stroke-dasharray={dash(10.2, lim5h)} />

        <circle cx="18" cy="18" r="6.1" class="track" stroke-width="2.5" />
        <circle cx="18" cy="18" r="6.1" fill="none" stroke={quotaColor(limW)} stroke-width="2.5" stroke-linecap="round" stroke-dasharray={dash(6.1, limW)} />
      </g>
    </svg>
  </button>

  {#if open}
    <div class="rings-pop" style:--pop-top={cssPx(popTop)} role="dialog" aria-label={t('agent.usageTitle')}>
      <div class="pop-head">
        <div class="pop-head-row">
          <strong>{t('agent.usageTitle')}</strong>
          {#if onRefresh}
            <button
              type="button"
              class="refresh-mini"
              title={t('files.refresh')}
              disabled={probing}
              onclick={() => onRefresh?.()}
            >
              <RefreshCw size={12} class={probing ? 'spin' : ''} />
            </button>
          {/if}
        </div>
        {#if usage?.model}
          <span class="model mono">{usage.model}</span>
        {/if}
      </div>

      <div class="rows">
        {#each rows as row}
          <div class="metric">
            <div class="m-top">
              <span class="m-dot" style:background={row.color}></span>
              <span class="m-lbl">{row.label}</span>
              <span class="m-val mono">{row.pct === null ? '—' : `${row.pct}%`}</span>
            </div>
            <div class="bar"><span style:width="{row.pct ?? 0}%" style:background={row.color}></span></div>
            <div class="m-sub muted">{row.detail ?? (row.pct === null ? t(probing ? 'agent.usageLoading' : 'agent.usageUnavailable') : '')}</div>
          </div>
        {/each}
      </div>
      {#if age}<div class="age muted">{t('agent.usageAge', { t: age })}</div>{/if}
    </div>
  {/if}
</div>

<style>
  .rings-wrap {
    position: relative;
    display: inline-flex;
    align-items: center;
  }
  .rings-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 30px;
    height: 30px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface-2);
    cursor: pointer;
    flex-shrink: 0;
  }
  .rings-btn:hover,
  .rings-btn.active {
    border-color: var(--accent);
    background: var(--surface);
  }
  .track {
    fill: none;
    stroke: color-mix(in srgb, var(--text-3) 22%, transparent);
  }
  .rings-pop {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    z-index: 60;
    width: min(290px, calc(var(--app-w, 100vw) - 24px));
    padding: 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.55);
  }
  .pop-head {
    display: flex;
    flex-direction: column;
    gap: 3px;
    margin-bottom: 10px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--border);
  }
  .pop-head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .pop-head strong {
    font-size: 12.5px;
    color: var(--text);
  }
  .refresh-mini {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text-2);
    cursor: pointer;
  }
  .refresh-mini:hover:not(:disabled) {
    color: var(--text);
    border-color: var(--accent);
  }
  .model {
    font-size: 11px;
    color: var(--accent);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .metric {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .m-top {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
  }
  .m-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    flex-shrink: 0;
  }
  .m-lbl {
    flex: 1;
    color: var(--text);
  }
  .m-val {
    font-size: 12px;
    font-weight: 600;
  }
  .bar {
    height: 4px;
    border-radius: 999px;
    background: var(--surface-2);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    border-radius: 999px;
    transition: width 180ms ease;
  }
  .m-sub {
    font-size: 11px;
  }
  .age {
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px solid var(--border);
    font-size: 11px;
  }

  @media (max-width: 560px) {
    .rings-pop {
      position: fixed;
      top: var(--pop-top, 148px);
      left: 12px;
      right: 12px;
      width: auto;
    }
  }
</style>
