<!-- «Start the limit on a schedule»: the times of day (the host's clock) a request goes to the
     agent's CLI, and that request's text (the text can be changed). -->
<script lang="ts">
  import { errorText } from '../api'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let {
    agent,
    tz,
    times,
    prompt,
    defaultPrompt,
    onclose,
    onsave,
  }: {
    /** The agent's name, for the title. */
    agent: string
    /** The host's offset, as «UTC+3». */
    tz: string
    times: string[]
    prompt: string
    defaultPrompt: string
    onclose: () => void
    /** The times (none: off) and the text (empty: the default one). */
    onsave: (times: string[], prompt: string) => Promise<void>
  } = $props()

  // svelte-ignore state_referenced_locally
  let when = $state(times.join(', ') || '07:00')
  // svelte-ignore state_referenced_locally
  let text = $state(prompt || defaultPrompt)
  let error = $state('')
  let busy = $state(false)

  async function save() {
    const list = when.split(/[\s,;]+/).filter(Boolean)
    const bad = list.find((x) => !/^([01]?\d|2[0-3]):[0-5]\d$/.test(x))
    if (bad) return void (error = t('nudge.badTime', { time: bad }))
    if (/[\r\n]/.test(text)) return void (error = t('nudge.oneLine'))
    busy = true
    error = ''
    try {
      await onsave(list, text.trim() === defaultPrompt ? '' : text.trim())
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }
</script>

<Dialog title={t('nudge.title', { agent })} {onclose} onsubmit={save} submit={t('nudge.save')} {error} {busy} width={440} dirty>
  <label class="wide">{t('nudge.label', { tz })}<input class="input mono" bind:value={when} placeholder="07:00, 12:00" inputmode="numeric" /></label>
  <p class="wide hint">{t('nudge.timesHint')}</p>
  <label class="wide">{t('nudge.text')}<input class="input" bind:value={text} placeholder={defaultPrompt} maxlength="500" /></label>
  <p class="wide hint">{t('nudge.textHint')}</p>
</Dialog>

<style>
  .hint {
    margin: 0;
    font-size: var(--font-size-xs, 12px);
    color: var(--text-3);
  }
</style>
