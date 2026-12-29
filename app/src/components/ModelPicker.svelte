<script module lang="ts">
  import type { ModelOption as Level } from '../api'
  import { t as tr } from '../i18n'

  const KNOWN_EFFORTS = ['minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'default']
  /** An agent's effort level as the interface names it (the usual ones translated). */
  export function effortName(level: Level): string {
    return KNOWN_EFFORTS.includes(level.id) ? tr(`agent.effort.${level.id}` as 'agent.effort.high') : level.label
  }
</script>

<script lang="ts">
  import { Check, ChevronDown, Cpu, Gauge, RefreshCw, Terminal } from '@lucide/svelte'
  import type { AgentKind, ModelOption, UsageMetrics } from '../api'
  import { t } from '../i18n'
  import { cssPx, registerBackHandler } from '../state.svelte'

  interface ModelPreset {
    id: string
    label: string
    command: string
    hint?: string
  }

  type EffortTier = 'minimal' | 'low' | 'medium' | 'high' | 'max'

  interface EffortVariant {
    tier: EffortTier
    preset: ModelPreset
  }

  interface ModelFamily {
    key: string
    baseLabel: string
    hint?: string
    variants: EffortVariant[]
    plain?: ModelPreset
  }

  interface Props {
    agent?: AgentKind
    usage: UsageMetrics | null
    liveModels?: ModelOption[]
    probing?: boolean
    disabled?: boolean
    selectedHint?: string
    onSelect: (command: string, label: string) => void
    onRefresh?: () => void
    /** No button of its own: opened by `open` (from the session's ⋯ menu). */
    bare?: boolean
    open?: boolean
    /** An ACP session: models are switched by id; there is no TUI with a /model menu. */
    acp?: boolean
    /** The agent's own effort levels (ACP `thought_level`, Claude's effort) and the one in use:
     *  chosen apart from the model, through `onEffort`. */
    efforts?: ModelOption[]
    effort?: string
    onEffort?: (level: string) => void | Promise<void>
  }

  let {
    agent = 'tmux',
    usage,
    liveModels = [],
    probing = false,
    disabled = false,
    selectedHint = '',
    onSelect,
    onRefresh,
    bare = false,
    open = $bindable(false),
    acp = false,
    efforts = [],
    effort = '',
    onEffort,
  }: Props = $props()

  // The agent's levels as a slider; «Auto» (the agent chooses) is no point of that scale and has
  // a button of its own.
  const scale = $derived(efforts.filter((l) => l.id !== 'default'))
  const auto = $derived(efforts.find((l) => l.id === 'default'))
  let dragAt = $state<number | null>(null)
  /** Chosen, on its way to the agent: shown at once, back to the old one if it is refused. */
  let sending = $state('')
  const shownEffort = $derived(sending || effort)
  const effortAt = $derived(dragAt ?? scale.findIndex((l) => l.id === shownEffort))
  const shownLevel = $derived(effortAt >= 0 ? scale[effortAt] : efforts.find((l) => l.id === shownEffort))

  async function chooseLevel(id: string | undefined) {
    dragAt = null
    if (!id || id === shownEffort) return
    sending = id
    try {
      await onEffort?.(id)
    } finally {
      if (sending === id) sending = ''
    }
  }
  const sliderAt = (e: Event) => Number((e.currentTarget as HTMLInputElement).value)

  let customModel = $state('')
  let wrapEl = $state<HTMLDivElement | null>(null)
  let popTop = $state(148)
  let preferredEffort = $state<EffortTier | null>(null)

  const EFFORT_ORDER: EffortTier[] = ['minimal', 'low', 'medium', 'high', 'max']

  const FALLBACK_PRESETS: Record<AgentKind, ModelPreset[]> = {
    antigravity: [
      { id: 'gemini-4-neon-low', label: 'Gemini 4 Neon (Low)', command: '/model gemini-4-neon-low' },
      { id: 'gemini-4-neon-medium', label: 'Gemini 4 Neon (Medium)', command: '/model gemini-4-neon-medium' },
      { id: 'gemini-4-neon-high', label: 'Gemini 4 Neon (High)', command: '/model gemini-4-neon-high' },
      { id: 'gemini-4-carbon-low', label: 'Gemini 4 Carbon (Low)', command: '/model gemini-4-carbon-low' },
      { id: 'gemini-4-carbon-medium', label: 'Gemini 4 Carbon (Medium)', command: '/model gemini-4-carbon-medium' },
      { id: 'gemini-4-carbon-high', label: 'Gemini 4 Carbon (High)', command: '/model gemini-4-carbon-high' },
      { id: 'claude-opus-5-5-medium', label: 'Claude Opus 5.5 (Medium)', command: '/model claude-opus-5-5-medium' },
      { id: 'claude-opus-5-5-high', label: 'Claude Opus 5.5 (High)', command: '/model claude-opus-5-5-high' },
      { id: 'claude-sonnet-5-5-medium', label: 'Claude Sonnet 5.5 (Medium)', command: '/model claude-sonnet-5-5-medium' },
      { id: 'claude-sonnet-5-5-high', label: 'Claude Sonnet 5.5 (High)', command: '/model claude-sonnet-5-5-high' },
    ],
    claude: [
      { id: 'opus', label: 'Claude Opus', command: '/model opus', hint: 'deep' },
      { id: 'sonnet', label: 'Claude Sonnet', command: '/model sonnet', hint: 'balanced' },
      { id: 'haiku', label: 'Claude Haiku', command: '/model haiku', hint: 'fast' },
    ],
    codex: [
      { id: 'gpt-5.3-codex', label: 'GPT-5.3 Codex', command: '/model gpt-5.3-codex' },
      { id: 'gpt-5', label: 'GPT-5', command: '/model gpt-5' },
      { id: 'o3', label: 'o3', command: '/model o3' },
      { id: 'o4-mini', label: 'o4-mini', command: '/model o4-mini' },
    ],
    gemini: [
      { id: 'gemini-2.5-pro', label: 'Gemini 2.5 Pro', command: '/model gemini-2.5-pro' },
      { id: 'gemini-2.5-flash', label: 'Gemini 2.5 Flash', command: '/model gemini-2.5-flash' },
    ],
    opencode: [
      { id: 'claude-sonnet', label: 'Claude Sonnet', command: '/models' },
      { id: 'gpt-5', label: 'GPT-5', command: '/models' },
    ],
    aider: [
      { id: 'sonnet', label: 'Claude Sonnet', command: '/model sonnet' },
      { id: 'opus', label: 'Claude Opus', command: '/model opus' },
      { id: 'gpt-5', label: 'GPT-5', command: '/model gpt-5' },
    ],
    goose: [],
    // ACP agents list their own models (session/new); nothing to guess.
    copilot: [],
    qwen: [],
    kimi: [],
    cline: [],
    auggie: [],
    grok: [],
    kilo: [],
    vibe: [],
    tmux: [],
  }

  function parseEffortToken(raw: string): EffortTier | null {
    const t = raw.trim().toLowerCase()
    if (t === 'minimal' || t === 'min' || t === 'fast' || t === 'none') return 'minimal'
    if (t === 'low') return 'low'
    if (t === 'medium' || t === 'med' || t === 'balanced') return 'medium'
    if (t === 'high') return 'high'
    if (t === 'max' || t === 'xhigh' || t === 'extra high' || t === 'extra-high' || t === 'very high' || t === 'ultra') return 'max'
    return null
  }

  function splitEffort(preset: ModelPreset): { baseLabel: string; tier: EffortTier | null } {
    const mLbl = preset.label.match(/^(.+?)\s*(?:\(([^)]+)\)|[·|—-]\s*(minimal|min|fast|low|medium|med|high|xhigh|extra[\s-]high|max))\s*$/i)
    if (mLbl) {
      const tier = parseEffortToken(mLbl[2] || mLbl[3] || '')
      if (tier) return { baseLabel: mLbl[1].trim(), tier }
    }
    const mId = preset.id.match(/^.+?[-_](minimal|low|medium|high|xhigh|extra[-_]high|max)$/i)
    if (mId) {
      const tier = parseEffortToken(mId[1])
      if (tier) {
        const cleaned = preset.label
          .replace(/\s*\((?:minimal|low|medium|high|xhigh|extra[\s-]high|max)\)\s*$/i, '')
          .replace(/\s*[·|]\s*(?:minimal|low|medium|high|xhigh|extra[\s-]high|max)\s*$/i, '')
          .trim()
        return { baseLabel: cleaned || preset.label, tier }
      }
    }
    return { baseLabel: preset.label, tier: null }
  }

  const presets = $derived<ModelPreset[]>(
    liveModels.length > 0
      ? liveModels.map((m) => ({ id: m.id, label: m.label, command: `/model ${m.id}` }))
      : (FALLBACK_PRESETS[agent] ?? []),
  )

  const families = $derived.by<ModelFamily[]>(() => {
    const map = new Map<string, ModelFamily>()
    const order: ModelFamily[] = []
    for (const p of presets) {
      const { baseLabel, tier } = splitEffort(p)
      const key = baseLabel.toLowerCase()
      let fam = map.get(key)
      if (!fam) {
        fam = { key, baseLabel, hint: p.hint, variants: [] }
        map.set(key, fam)
        order.push(fam)
      }
      if (tier) {
        if (!fam.variants.some((v) => v.tier === tier)) {
          fam.variants.push({ tier, preset: p })
        }
      } else {
        fam.plain = p
      }
    }
    for (const fam of order) {
      fam.variants.sort((a, b) => EFFORT_ORDER.indexOf(a.tier) - EFFORT_ORDER.indexOf(b.tier))
    }
    return order
  })

  const currentModel = $derived(usage?.model?.trim() || selectedHint.trim() || '')

  const detectedEffort = $derived.by<EffortTier | null>(() => {
    if (!currentModel) return null
    const m = currentModel.match(/(?:\(([^)]+)\)|[·|]\s*([a-zA-Z -]+)|[-_](minimal|low|medium|high|xhigh|max))\s*$/i)
    return m ? parseEffortToken(m[1] || m[2] || m[3] || '') : null
  })

  function isPresetCurrent(preset: ModelPreset): boolean {
    if (!currentModel) return false
    const c = currentModel.toLowerCase().replace(/[()·]/g, ' ').replace(/\s+/g, ' ').trim()
    const lbl = preset.label.toLowerCase().replace(/[()·]/g, ' ').replace(/\s+/g, ' ').trim()
    const idNorm = preset.id.toLowerCase().replace(/-/g, ' ')
    return c === lbl || c === idNorm || c.includes(preset.id.toLowerCase()) || lbl.includes(c)
  }

  function isFamilyCurrent(fam: ModelFamily): boolean {
    if (!currentModel) return false
    if (fam.plain && isPresetCurrent(fam.plain)) return true
    if (fam.variants.some((v) => isPresetCurrent(v.preset))) return true
    const cBase = currentModel.split(/\s*[·|(]\s*/)[0].trim().toLowerCase()
    return cBase === fam.key || cBase.includes(fam.key) || fam.key.includes(cBase)
  }

  // The model in use by its id or full label first: «6.3 Astra» and «6.3 Astra (persistent)» are
  // both near «6.3 Astra», and only one of them is the model in use.
  function isPresetExact(preset: ModelPreset): boolean {
    const c = currentModel.toLowerCase().trim()
    return !!c && (c === preset.id.toLowerCase() || c === preset.label.toLowerCase().trim())
  }
  const activeFamily = $derived(
    families.find((f) => (f.plain && isPresetExact(f.plain)) || f.variants.some((v) => isPresetExact(v.preset))) ??
      families.find((f) => isFamilyCurrent(f)) ??
      null,
  )

  const availableTiers = $derived.by<EffortTier[]>(() => {
    const src = activeFamily && activeFamily.variants.length > 1
      ? activeFamily.variants.map((v) => v.tier)
      : families.flatMap((f) => f.variants.map((v) => v.tier))
    const unique = Array.from(new Set(src))
    unique.sort((a, b) => EFFORT_ORDER.indexOf(a) - EFFORT_ORDER.indexOf(b))
    return unique
  })

  const hasEffortSlider = $derived(availableTiers.length > 1)

  const currentEffort = $derived.by<EffortTier>(() => {
    if (preferredEffort && availableTiers.includes(preferredEffort)) return preferredEffort
    if (detectedEffort && availableTiers.includes(detectedEffort)) return detectedEffort
    if (availableTiers.includes('high')) return 'high'
    return availableTiers[availableTiers.length - 1] ?? 'high'
  })

  const effortIndex = $derived(Math.max(0, availableTiers.indexOf(currentEffort)))

  function effortLabel(tier: EffortTier): string {
    return t(`agent.effort.${tier}` as 'agent.effort.high')
  }

  function resolveVariant(fam: ModelFamily, target: EffortTier): ModelPreset {
    if (fam.variants.length === 0) return fam.plain!
    const exact = fam.variants.find((v) => v.tier === target)
    if (exact) return exact.preset
    const idx = EFFORT_ORDER.indexOf(target)
    let best = fam.variants[0]
    let bestDist = Math.abs(EFFORT_ORDER.indexOf(best.tier) - idx)
    for (const v of fam.variants) {
      const d = Math.abs(EFFORT_ORDER.indexOf(v.tier) - idx)
      if (d < bestDist) {
        best = v
        bestDist = d
      }
    }
    return best.preset
  }

  const shortLabel = $derived.by(() => {
    const raw = currentModel
    if (!raw) return t('agent.model')
    const clean = raw.split(/\s*[·|(]\s*/)[0].trim()
    return clean.length > 18 ? clean.slice(0, 17) + '…' : clean
  })

  function pick(command: string, label: string) {
    open = false
    onSelect(command, label)
  }

  function pickFamily(fam: ModelFamily) {
    const chosen = resolveVariant(fam, currentEffort)
    pick(chosen.command, chosen.label)
  }

  function setEffort(tier: EffortTier, applyNow = true) {
    preferredEffort = tier
    if (applyNow && activeFamily && activeFamily.variants.length > 1) {
      const chosen = resolveVariant(activeFamily, tier)
      if (!isPresetCurrent(chosen)) {
        onSelect(chosen.command, chosen.label)
      }
    }
  }

  function onSliderInput(e: Event) {
    const val = Number((e.currentTarget as HTMLInputElement).value)
    const tier = availableTiers[val]
    if (tier) setEffort(tier, false)
  }

  function onSliderChange(e: Event) {
    const val = Number((e.currentTarget as HTMLInputElement).value)
    const tier = availableTiers[val]
    if (tier) setEffort(tier, true)
  }

  function submitCustom() {
    const val = customModel.trim()
    if (!val) return
    const cmd = val.startsWith('/') ? val : `/model ${val}`
    customModel = ''
    pick(cmd, val.replace(/^\/model\s+/i, ''))
  }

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
</script>

<div class="model-wrap" bind:this={wrapEl}>
  {#if !bare}
  <button
    type="button"
    class="model-btn"
    class:open
    aria-label={t('agent.modelTitle')}
    title={currentModel || t('agent.modelTitle')}
    {disabled}
    onclick={() => {
      if (!open && wrapEl) {
        const r = wrapEl.getBoundingClientRect()
        popTop = Math.min(Math.max(56, r.bottom + 6), Math.max(56, window.innerHeight - 360))
      }
      open = !open
    }}
  >
    <Cpu size={13} />
    <span class="m-lbl">{shortLabel}</span>
    {#if detectedEffort}
      <span class="m-eff">{effortLabel(detectedEffort)}</span>
    {/if}
    <ChevronDown size={12} />
  </button>
  {/if}

  {#if open}
    <div class="model-pop" style:top={cssPx(bare ? Math.max(56, Math.round((window.innerHeight - 440) / 2)) : popTop)} role="menu" aria-label={t('agent.modelTitle')}>
      <div class="mp-head">
        <span>{t('agent.modelTitle')}</span>
        {#if onRefresh}
          <button
            type="button"
            class="mp-ref"
            disabled={probing}
            onclick={() => onRefresh?.()}
            aria-label={t('files.refresh')}
          >
            <RefreshCw size={12} class={probing ? 'spin' : ''} />
          </button>
        {/if}
      </div>

      {#if efforts.length > 0 && onEffort}
        <div class="effort-box">
          <div class="effort-head">
            <span class="effort-title"><Gauge size={13} /> {t('agent.effortTitle')}</span>
            <span class="effort-right">
              {#if auto}
                <button
                  type="button"
                  class="effort-auto"
                  class:active={shownEffort === auto.id && dragAt === null}
                  aria-pressed={shownEffort === auto.id}
                  onclick={() => void chooseLevel(auto.id)}>{effortName(auto)}</button
                >
              {/if}
              {#if shownLevel && shownLevel !== auto}<span class="effort-val">{effortName(shownLevel)}</span>{/if}
            </span>
          </div>
          {#if scale.length > 1}
            <!-- A click too: with «Auto» in use the level under the thumb is chosen with no change of value. -->
            <input
              type="range"
              class="effort-slider level-slider"
              class:off={effortAt < 0}
              style:--n={scale.length}
              min="0"
              max={scale.length - 1}
              step="1"
              value={effortAt < 0 ? Math.floor((scale.length - 1) / 2) : effortAt}
              aria-label={t('agent.effortTitle')}
              aria-valuetext={shownLevel ? effortName(shownLevel) : undefined}
              oninput={(e) => (dragAt = sliderAt(e))}
              onchange={(e) => void chooseLevel(scale[sliderAt(e)]?.id)}
              onclick={(e) => void chooseLevel(scale[sliderAt(e)]?.id)}
            />
          {/if}
          <div class="effort-ticks levels" class:many={scale.length > 5}>
            {#each scale as level, i (level.id)}
              <button
                type="button"
                class="effort-tick"
                class:active={effortAt === i}
                aria-pressed={effortAt === i}
                aria-label={effortName(level)}
                title={effortName(level)}
                onclick={() => void chooseLevel(level.id)}><span>{effortName(level)}</span></button
              >
            {/each}
          </div>
        </div>
      {:else if hasEffortSlider}
        <div class="effort-box">
          <div class="effort-head">
            <span class="effort-title"><Gauge size={13} /> {t('agent.effortTitle')}</span>
            <span class="effort-val">{effortLabel(currentEffort)}</span>
          </div>
          <input
            type="range"
            class="effort-slider"
            min="0"
            max={availableTiers.length - 1}
            step="1"
            value={effortIndex}
            aria-label={t('agent.effortTitle')}
            oninput={onSliderInput}
            onchange={onSliderChange}
          />
          <div class="effort-ticks">
            {#each availableTiers as tier (tier)}
              <button
                type="button"
                class="effort-tick"
                class:active={currentEffort === tier}
                onclick={() => setEffort(tier, true)}
              >
                {effortLabel(tier)}
              </button>
            {/each}
          </div>
        </div>
      {/if}

      <div class="mp-list">
        {#if families.length > 0}
          {#each families as fam (fam.key)}
            {@const active = fam === activeFamily}
            {@const target = resolveVariant(fam, currentEffort)}
            <button
              type="button"
              class="mp-item pop-item"
              class:active
              role="menuitem"
              onclick={() => pickFamily(fam)}
            >
              <span class="mi-name">{fam.baseLabel}</span>
              <span class="mi-right">
                {#if fam.variants.length > 1}
                  <span class="mi-hint">{fam.variants.map((v) => effortLabel(v.tier).slice(0, 1)).join('·')}</span>
                {:else if fam.hint}
                  <span class="mi-hint">{fam.hint}</span>
                {:else if target.id !== fam.baseLabel}
                  <span class="mi-hint">{target.id.slice(0, 14)}</span>
                {/if}
                {#if active}
                  <Check size={13} />
                {/if}
              </span>
            </button>
          {/each}
        {/if}
      </div>

      {#if !acp}
        <button
          type="button"
          class="mp-item mp-tui"
          role="menuitem"
          onclick={() => pick('/model', '/model')}
        >
          <Terminal size={13} />
          <span class="mi-name">{t('agent.modelOpenMenu')}</span>
        </button>
      {/if}

      <form
        class="mp-custom"
        onsubmit={(e) => {
          e.preventDefault()
          submitCustom()
        }}
      >
        <input
          type="text"
          class="mp-input"
          bind:value={customModel}
          placeholder={t('agent.modelCustomPlaceholder')}
        />
        <button type="submit" class="mp-go" disabled={!customModel.trim()}>OK</button>
      </form>
    </div>
  {/if}
</div>

<style>
  .model-wrap {
    position: relative;
    display: inline-flex;
    align-items: center;
    min-width: 0;
  }
  .model-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 30px;
    max-width: 175px;
    padding: 0 9px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text);
    font-size: 12px;
    cursor: pointer;
  }
  .model-btn:hover,
  .model-btn.open {
    border-color: var(--accent);
    color: var(--accent);
  }
  .m-lbl {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .m-eff {
    flex: none;
    padding: 1px 5px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
    font-size: 10px;
    font-weight: 600;
  }
  .model-pop {
    position: fixed;
    left: 50%;
    transform: translateX(-50%);
    width: min(320px, calc(var(--app-w, 100vw) - 24px));
    max-height: min(440px, calc(var(--app-h, 100dvh) - 140px));
    z-index: 60;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px;
    border-radius: 14px;
    border: 1px solid var(--border);
    background: var(--surface);
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.42);
  }
  .mp-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
    padding: 0 2px;
  }
  .mp-ref {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 6px;
    border: 0;
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .mp-ref:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  .effort-box {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 10px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg);
  }
  .effort-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 11.5px;
  }
  .effort-title {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--text-2);
    font-weight: 500;
  }
  .effort-val {
    color: var(--accent);
    font-weight: 600;
    font-size: 11.5px;
  }
  .effort-slider {
    width: 100%;
    height: 20px;
    margin: 0;
    accent-color: var(--accent);
    cursor: pointer;
  }
  .effort-ticks {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
  }
  .effort-tick {
    flex: 1;
    padding: 3px 4px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--text-3);
    font-size: 10.8px;
    cursor: pointer;
    text-align: center;
  }
  .effort-right {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .effort-auto {
    padding: 2px 9px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: transparent;
    color: var(--text-2);
    font-size: 11px;
    cursor: pointer;
  }
  .effort-auto.active {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
    font-weight: 600;
  }
  /* Each stop of the thumb over the middle of its label. */
  .level-slider {
    width: calc(100% - 100% / var(--n) + 16px);
    margin: 0 calc(50% / var(--n) - 8px);
  }
  .level-slider.off {
    opacity: 0.45;
  }
  .effort-ticks.levels {
    align-items: flex-start;
    gap: 0;
  }
  .effort-ticks.levels .effort-tick {
    flex: 1 1 0;
    min-width: 0;
    padding: 3px 1px;
    line-height: 1.15;
  }
  /* Seven levels (Codex) do not fit by name: the ends and the one in use. */
  .effort-ticks.many .effort-tick:not(:first-child, :last-child, .active) span {
    display: none;
  }
  .effort-ticks.many .effort-tick:not(:first-child, :last-child, .active)::before {
    content: '·';
  }
  .effort-ticks.many .effort-tick span {
    font-size: 10px;
  }
  .effort-tick.active {
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
    font-weight: 600;
  }
  .mp-list {
    display: flex;
    flex-direction: column;
    gap: 3px;
    overflow-y: auto;
    max-height: 210px;
  }
  .mp-item {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 9px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text);
    font-size: 12.5px;
    text-align: left;
    cursor: pointer;
  }
  .mp-item:hover {
    background: var(--surface-2);
  }
  .mp-item.active {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    color: var(--accent);
    font-weight: 600;
  }
  .mi-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .mi-right {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex: none;
  }
  .mi-hint {
    font-size: 10.5px;
    color: var(--text-3);
  }
  .mp-tui {
    border-top: 1px solid var(--border);
    border-radius: 0 0 8px 8px;
    padding-top: 8px;
    color: var(--text-2);
    font-size: 12px;
  }
  .mp-custom {
    display: flex;
    gap: 5px;
    padding-top: 2px;
  }
  .mp-input {
    flex: 1;
    min-width: 0;
    height: 30px;
    padding: 0 8px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: 12px;
  }
  .mp-go {
    height: 30px;
    padding: 0 10px;
    border: 0;
    border-radius: 8px;
    background: var(--accent);
    color: var(--on-accent);
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
  }
  .mp-go:disabled {
    opacity: 0.45;
    cursor: default;
  }
  :global(.spin) {
    animation: mp-spin 0.9s linear infinite;
  }
  @keyframes mp-spin {
    to { transform: rotate(360deg); }
  }
</style>
