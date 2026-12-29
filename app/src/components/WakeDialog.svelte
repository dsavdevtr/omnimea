<!-- «Wake later»: a message to the agent at a chosen day and time (a time of
     day, not «in N minutes»; the text can be changed and is kept as the next default). -->
<script lang="ts">
  import { t } from '../i18n'
  import { ui } from '../state.svelte'
  import Dialog from './Dialog.svelte'

  let {
    suggested,
    onclose,
    onset,
  }: {
    /** When the limit comes back, if known: offered as a choice. */
    suggested?: number
    onclose: () => void
    onset: (at: number, text: string) => void
  } = $props()

  const pad = (n: number) => String(n).padStart(2, '0')
  const dayOf = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
  const timeOf = (d: Date) => `${pad(d.getHours())}:${pad(d.getMinutes())}`

  // An hour from now (or the limit's return), to the next whole quarter.
  // svelte-ignore state_referenced_locally
  const start = new Date(suggested ?? Math.ceil((Date.now() + 3_600_000) / 900_000) * 900_000)
  let time = $state(timeOf(start))
  let day = $state(dayOf(start))
  /** The day follows the time (today, else tomorrow) until one is picked. */
  let dayPicked = $state(false)
  let text = $state(ui.wakePrompt.trim() || t('wake.prompt'))
  let error = $state('')

  const at = $derived.by(() => {
    const [h, m] = time.split(':').map(Number)
    const [y, mo, d] = day.split('-').map(Number)
    if (![h, m, y, mo, d].every(Number.isFinite)) return NaN
    return new Date(y, mo - 1, d, h, m).getTime()
  })

  function timeChanged() {
    if (dayPicked) return
    const [h, m] = time.split(':').map(Number)
    if (!Number.isFinite(h) || !Number.isFinite(m)) return
    const next = new Date()
    next.setHours(h, m, 0, 0)
    if (next.getTime() <= Date.now()) next.setDate(next.getDate() + 1)
    day = dayOf(next)
  }

  const when = $derived.by(() => {
    if (!Number.isFinite(at)) return ''
    const d = new Date(at)
    const today = new Date()
    const tomorrow = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 1)
    const name =
      d.toDateString() === today.toDateString()
        ? t('wake.today')
        : d.toDateString() === tomorrow.toDateString()
          ? t('wake.tomorrow')
          : d.toLocaleDateString([], { weekday: 'short', day: 'numeric', month: 'short' })
    return `${name}, ${d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`
  })

  function pickSuggested() {
    if (!suggested) return
    const d = new Date(suggested)
    time = timeOf(d)
    day = dayOf(d)
    dayPicked = true
  }

  function save() {
    error = ''
    const msg = text.trim()
    if (!Number.isFinite(at)) return void (error = t('wake.badTime'))
    if (at <= Date.now()) return void (error = t('wake.past'))
    if (!msg) return void (error = t('wake.noText'))
    // The text is the next wake-up's too (none kept when it is the usual one).
    ui.wakePrompt = msg === t('wake.prompt') ? '' : msg
    onset(at, msg)
  }
</script>

<Dialog title={t('wake.title')} {onclose} onsubmit={save} submit={t('wake.save')} {error} width={420} dirty>
  <label>{t('wake.time')}<input class="input mono" type="time" bind:value={time} oninput={timeChanged} required /></label>
  <label class="wide2">{t('wake.day')}<input class="input" type="date" bind:value={day} min={dayOf(new Date())} oninput={() => (dayPicked = true)} required /></label>
  <p class="wide when" aria-live="polite">{when ? t('wake.willSend', { when }) : ''}</p>
  {#if suggested}
    <div class="wide">
      <button type="button" class="btn small" onclick={pickSuggested}>
        {t('wake.atReset', { when: new Date(suggested).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) })}
      </button>
    </div>
  {/if}
  <label class="wide">{t('wake.text')}<textarea class="input" bind:value={text} rows="3" autocapitalize="sentences" maxlength="4000"></textarea></label>
  <p class="wide hint">{t('wake.textHint')}</p>
</Dialog>

<style>
  .when {
    margin: 0;
    font-size: var(--font-size-sm);
    color: var(--accent);
    font-weight: 600;
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs, 12px);
    color: var(--text-3);
  }
</style>
