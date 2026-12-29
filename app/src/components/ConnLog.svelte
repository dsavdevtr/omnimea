<!-- The connection log of a host: each step of its last connections (the address looked up, TCP,
     the server's key, each sign-in method and what the server said), to see why one does not work.
     Follows a connection being made; copied as text for a bug report. -->
<script lang="ts">
  import { CircleAlert, CircleCheck } from '@lucide/svelte'
  import { api, errorText } from '../api'
  import type { ConnStep } from '../api/types'
  import { stepText } from '../connlog'
  import { t } from '../i18n'
  import { ui } from '../state.svelte'
  import { whileVisible } from '../visible'
  import Dialog from './Dialog.svelte'

  let { id, name }: { id: string; name: string } = $props()
  let steps = $state<ConnStep[]>([])
  let error = $state('')

  $effect(() => {
    let live = true
    const load = async () => {
      const got = await api.connectionLog(id).catch(() => null)
      if (live && got) steps = got
    }
    void load()
    const stop = whileVisible(load, 1000)
    return () => {
      live = false
      stop()
    }
  })

  const BAD = ['failed', 'key_changed', 'key_unknown', 'auth_no', 'auth_unusable', 'auth_none']
  const GOOD = ['ready', 'auth_ok', 'key_known', 'key_new']
  const time = (ms: number) => {
    const d = new Date(ms)
    return `${d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' })}.${String(d.getMilliseconds()).padStart(3, '0')}`
  }
  const hop = (s: ConnStep) => (s.host && s.host !== name ? `${s.host}: ` : '')

  async function copy() {
    try {
      await api.writeClipboard(steps.map((s) => `${time(s.at)}  ${hop(s)}${stepText(s)}`).join('\n'))
      ui.notice = t('connlog.copied')
    } catch (e) {
      error = errorText(e)
    }
  }
</script>

<Dialog title={t('connlog.title', { host: name })} onclose={() => (ui.connLog = null)} onsubmit={copy} submit={t('connlog.copy')} cancel={t('dialog.close')} {error} width={720}>
  {#if steps.length === 0}
    <p class="muted wide">{t('connlog.empty')}</p>
  {:else}
    <ol class="log wide" aria-label={t('connlog.menu')}>
      {#each steps as s, i (i)}
        <li class:start={s.step === 'start' && i > 0} class:bad={BAD.includes(s.step)} class:good={GOOD.includes(s.step)}>
          <span class="time mono">{time(s.at)}</span>
          <span class="mark">
            {#if BAD.includes(s.step)}<CircleAlert size={13} />{:else if GOOD.includes(s.step)}<CircleCheck size={13} />{/if}
          </span>
          <span class="text">{hop(s)}{stepText(s)}</span>
        </li>
      {/each}
    </ol>
  {/if}
</Dialog>

<style>
  .log {
    list-style: none;
    margin: 0;
    padding: 0;
    font-size: var(--font-size-sm);
  }
  li {
    display: grid;
    grid-template-columns: auto 16px 1fr;
    gap: 8px;
    align-items: baseline;
    padding: 3px 0;
  }
  /* Each attempt apart. */
  li.start {
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px solid var(--border);
  }
  .time {
    color: var(--text-3);
    font-size: var(--font-size-xs);
  }
  .text {
    overflow-wrap: anywhere;
  }
  li.bad {
    color: var(--danger);
  }
  li.good .mark {
    color: var(--success, var(--accent));
  }
</style>
