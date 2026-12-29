<!-- Quick Actions: snippets tagged `quick` as one-tap buttons above the agent composer. Each run gets
     its own window of the host's `omnimea-actions` tmux session, or its own hc terminal next to an hc
     agent (Windows hosts without tmux); either survives a dropped connection;
     the sheet follows its output and exit status and can hand the result to the agent. -->
<script lang="ts">
  import { CircleCheck, CircleX, LoaderCircle, Play, Send, Square, SquareTerminal, X, Zap } from '@lucide/svelte'
  import { onDestroy } from 'svelte'
  import { api, errorText, type QuickRun, type SnippetView } from '../api'
  import { confirm } from '../confirm.svelte'
  import { t } from '../i18n'
  import { fill, snippetsChanged, variables } from '../snippets.svelte'
  import { fenced, isQuickAction, outputOf, outputTail } from '../quickactions'

  let {
    termId,
    cwd,
    canRun,
    herdr = false,
    onToAgent,
    onOpenCli,
  }: {
    termId: number | undefined
    cwd: string
    canRun: boolean
    /** The agent is an hc terminal: actions run as hc terminals too (no tmux there). */
    herdr?: boolean
    onToAgent: (text: string) => void
    onOpenCli?: (paneId: string) => void
  } = $props()

  interface Active {
    snippet: SnippetView
    command: string
    run: QuickRun | null
    output: string
    exit: number | null
    gone: boolean
    error: string
  }

  let actions = $state<SnippetView[]>([])
  let pending = $state<SnippetView | null>(null)
  let values = $state<Record<string, string>>({})
  let active = $state<Active | null>(null)
  let open = $state(false)
  let timer: ReturnType<typeof setTimeout> | undefined

  async function load() {
    try {
      actions = (await api.snippets()).filter(isQuickAction)
    } catch {
      actions = []
    }
  }
  // Reload after a snippet is edited here, and on return to the app (a sync may have changed them).
  $effect(() => {
    void snippetsChanged.version
    void load()
  })
  const onVisible = () => document.visibilityState === 'visible' && void load()
  document.addEventListener('visibilitychange', onVisible)
  onDestroy(() => {
    clearTimeout(timer)
    document.removeEventListener('visibilitychange', onVisible)
  })

  function pick(s: SnippetView) {
    const names = variables(s.command)
    if (names.length) {
      values = Object.fromEntries(names.map((n) => [n, '']))
      pending = s
    } else {
      void start(s, s.command)
    }
  }

  async function start(s: SnippetView, command: string) {
    if (termId === undefined || !canRun) return
    // One tap on a phone is easy to miss-hit: a dangerous action always asks first.
    if (s.dangerous && !(await confirm(t('snippets.dangerTitle'), t('quick.danger', { command }), t('snippets.run')))) return
    pending = null
    clearTimeout(timer)
    active = { snippet: s, command, run: null, output: '', exit: null, gone: false, error: '' }
    open = true
    try {
      const run = await api.quickRun(termId, { dir: cwd || '~', label: s.name, command, herdr })
      if (active?.snippet !== s) return
      active.run = run
      void poll()
    } catch (e) {
      if (active) active.error = errorText(e)
    }
  }

  async function poll() {
    const a = active
    if (!a?.run || termId === undefined) return
    try {
      const cap = await api.tmuxCapture(termId, a.run.pane_id, 400)
      if (active !== a) return
      const { text, exit } = outputOf(cap.content)
      a.output = text
      a.exit = exit
    } catch {
      if (active !== a) return
      a.gone = true
    }
    if (active === a && a.exit === null && !a.gone) timer = setTimeout(poll, 1500)
  }

  async function stop() {
    if (!active?.run || termId === undefined) return
    try {
      await api.tmuxSendKey(termId, active.run.pane_id, 'C-c')
    } catch (e) {
      active.error = errorText(e)
    }
  }

  async function closeRun() {
    const a = active
    clearTimeout(timer)
    active = null
    open = false
    if (a?.run && termId !== undefined) {
      try {
        await api.quickClose(termId, a.run.pane_id)
      } catch {
        // already gone
      }
    }
  }

  function toAgent() {
    if (!active) return
    const { exit } = active
    const status = exit === null ? t('quick.promptUnfinished') : exit === 0 ? t('quick.promptOk') : t('quick.promptFail', { code: exit })
    const head = t('quick.prompt', { name: active.snippet.name, command: active.command, status })
    onToAgent(`${head}\n${fenced(outputTail(active.output))}${exit === 0 ? '' : '\n\n' + t('quick.promptFix')}`)
    open = false
  }

  const statusKeys = { running: 'quick.status.running', ok: 'quick.status.ok', fail: 'quick.status.fail', error: 'quick.status.error', gone: 'quick.status.gone' } as const
  const status = $derived(
    !active ? '' : active.error ? 'error' : active.gone ? 'gone' : active.exit === null ? 'running' : active.exit === 0 ? 'ok' : 'fail',
  )
  const statusText = $derived(status ? t(statusKeys[status as keyof typeof statusKeys], { code: active?.exit ?? '' }) : '')
</script>

{#if actions.length > 0}
  <div class="qa-bar" role="toolbar" aria-label={t('quick.title')}>
    <Zap size={13} class="qa-icon" />
    {#if active && !open}
      <button type="button" class="qa-chip current {status}" onclick={() => (open = true)}>
        {#if status === 'running'}<LoaderCircle size={12} class="spin" />{:else if status === 'ok'}<CircleCheck size={12} />{:else}<CircleX size={12} />{/if}
        {active.snippet.name}
      </button>
    {/if}
    {#each actions as s (s.id)}
      <button type="button" class="qa-chip" class:danger={s.dangerous} disabled={!canRun || status === 'running'} title={s.command} onclick={() => pick(s)}>
        <Play size={11} />{s.name}
      </button>
    {/each}
  </div>
{/if}

{#if pending}
  {@const p = pending}
  <form class="qa-sheet" onsubmit={(e) => (e.preventDefault(), void start(p, fill(p.command, values)))}>
    <div class="qa-head">
      <strong>{p.name}</strong>
      <button type="button" class="btn ghost icon small" aria-label={t('dialog.close')} onclick={() => (pending = null)}><X size={14} /></button>
    </div>
    {#each Object.keys(values) as n}
      <label class="qa-var">{n}<input class="input mono" bind:value={values[n]} required /></label>
    {/each}
    <pre class="qa-out mono">{fill(p.command, values)}</pre>
    <div class="qa-actions"><button type="submit" class="btn primary small" class:danger={p.dangerous}><Play size={13} />{t('snippets.run')}</button></div>
  </form>
{:else if active && open}
  <div class="qa-sheet" role="region" aria-label={active.snippet.name}>
    <div class="qa-head">
      <span class="qa-status {status}">
        {#if status === 'running'}<LoaderCircle size={13} class="spin" />{:else if status === 'ok'}<CircleCheck size={13} />{:else}<CircleX size={13} />{/if}
        {statusText}
      </span>
      <strong class="qa-name">{active.snippet.name}</strong>
      <button type="button" class="btn ghost icon small" aria-label={t('quick.hide')} title={t('quick.hide')} onclick={() => (open = false)}><X size={14} /></button>
    </div>
    <code class="qa-cmd mono">$ {active.command}</code>
    {#if active.error}<p class="qa-err">{active.error}</p>{/if}
    <pre class="qa-out mono">{active.output || (status === 'running' ? '…' : '')}</pre>
    <div class="qa-actions">
      {#if status === 'running'}
        <button type="button" class="btn ghost small" onclick={stop}><Square size={13} />{t('quick.stop')}</button>
      {/if}
      {#if onOpenCli && active.run && !active.gone}
        {@const id = active.run.pane_id}
        <button type="button" class="btn ghost small" onclick={() => onOpenCli?.(id)}><SquareTerminal size={13} />{t('quick.openCli')}</button>
      {/if}
      <button type="button" class="btn ghost small" onclick={closeRun}><X size={13} />{t('quick.close')}</button>
      {#if status === 'ok' || status === 'fail' || status === 'gone'}
        <button type="button" class="btn primary small" onclick={toAgent}><Send size={13} />{t('quick.toAgent')}</button>
      {/if}
    </div>
  </div>
{/if}

<style>
  /* Same column as the composer (AgentChat .composer-box). */
  .qa-bar,
  .qa-sheet {
    box-sizing: border-box;
    width: 100%;
    max-width: 780px;
    margin-left: auto;
    margin-right: auto;
  }
  .qa-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    overflow-x: auto;
    scrollbar-width: none;
    padding: 2px 2px 6px;
  }
  .qa-bar::-webkit-scrollbar {
    display: none;
  }
  .qa-bar :global(.qa-icon) {
    flex: none;
    color: var(--accent);
  }
  .qa-chip {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface);
    color: var(--text);
    font-size: 12px;
    white-space: nowrap;
    cursor: pointer;
  }
  .qa-chip:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .qa-chip.danger {
    border-color: color-mix(in srgb, var(--danger) 55%, var(--border));
  }
  .qa-chip.current.running {
    border-color: var(--accent);
  }
  .qa-chip.current.ok {
    border-color: color-mix(in srgb, var(--accent) 60%, var(--border));
  }
  .qa-chip.current.fail,
  .qa-chip.current.error {
    border-color: var(--danger);
    color: var(--danger);
  }
  .qa-sheet {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 8px;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-2);
  }
  .qa-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .qa-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
  }
  .qa-head > strong:first-child {
    flex: 1;
  }
  .qa-status {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    color: var(--text-2);
    white-space: nowrap;
  }
  .qa-status.ok {
    color: var(--accent);
  }
  .qa-status.fail,
  .qa-status.error {
    color: var(--danger);
  }
  .qa-cmd {
    font-size: 11px;
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .qa-err {
    margin: 0;
    font-size: 12px;
    color: var(--danger);
  }
  .qa-out {
    margin: 0;
    max-height: calc(var(--app-h, 100dvh) * 0.32);
    overflow: auto;
    padding: 6px 8px;
    border-radius: var(--radius-sm);
    background: var(--bg);
    font-size: 11px;
    line-height: 1.35;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .qa-var {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 12px;
  }
  .qa-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
  }
  .qa-actions .btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
</style>
