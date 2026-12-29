<!-- New vault: file and password, then the recovery phrase that cannot be skipped (
     forgotten password), then optional import and quick unlock. -->
<script lang="ts">
  import Secret from '../components/Secret.svelte'
  import { AppWindow, ArrowLeft, FileCode, HardDrive, Monitor, Printer, SquareTerminal, TriangleAlert } from '@lucide/svelte'
  import { api, errorText, mobile, type Client, type Imported } from '../api'
  import PasswordMeter from '../components/PasswordMeter.svelte'
  import KeyfileField from '../components/KeyfileField.svelte'
  import Words from '../components/Words.svelte'
  import Logo from '../components/Logo.svelte'
  import { t } from '../i18n'
  import { ui } from '../state.svelte'
  import { quickHint, quickTitle } from '../quick'

  let step = $state(1)
  let path = $state('')
  // Phones: a name; the file goes to the app's folder (no file dialog gives a path there).
  let name = $state('personal')
  let password = $state('')
  let repeat = $state('')
  let keyfile = $state<string>()
  let strong = $state(false)
  let words = $state<string[]>([])
  let written = $state(false)
  let quick = $state(false)
  let quickAvailable = $state(true)
  // Step 3: where to bring hosts from; each source's result (or why it had nothing).
  type Source = 'ssh' | Client
  const sources: { id: Source; label: string; icon: typeof Monitor }[] = [
    { id: 'ssh', label: '~/.ssh/config', icon: FileCode },
    { id: 'putty', label: 'PuTTY', icon: SquareTerminal },
    { id: 'mobaxterm', label: 'MobaXterm', icon: AppWindow },
    { id: 'securecrt', label: 'SecureCRT', icon: Monitor },
  ]
  let imported = $state<Partial<Record<Source, Imported | string>>>({})
  let importing = $state<Source | null>(null)
  async function importFrom(s: Source) {
    importing = s
    try {
      imported[s] = await (s === 'ssh' ? api.importSshConfig() : api.importClient(s))
    } catch (e) {
      imported[s] = errorText(e)
    } finally {
      importing = null
    }
  }
  let error = $state('')
  let busy = $state(false)

  async function run(action: () => Promise<void>) {
    busy = true
    error = ''
    try {
      await action()
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }

  const create = (e: SubmitEvent) => {
    e.preventDefault()
    if (password !== repeat) return void (error = t('unlock.mismatch'))
    run(async () => {
      if (mobile) path = await api.appVaultPath(name)
      words = (await api.create(path, password, keyfile, strong)).split(' ')
      password = repeat = ''
      step = 2
    })
  }

  // Shown once: leaving step 2 drops the words from memory.
  function phraseWritten() {
    words = []
    step = 3
    // A phone without a fingerprint enrolled cannot turn it on: the switch says so instead.
    api.sync().then((v) => (quickAvailable = v.quick_unlock !== null)).catch(() => {})
  }
</script>

<div class="center">
  <div class="card box">
    <div class="head">
      <Logo size={32} />
      <span class="muted">{t(step === 1 ? 'create.step1' : step === 2 ? 'create.step' : 'create.step3')}</span>
      <span class="steps">{#each [1, 2, 3] as i}<span class:done={i < step} class:now={i === step}></span>{/each}</span>
    </div>

    {#if step === 1}
      <h1>{t('create.newTitle')}</h1>
      <form onsubmit={create}>
        {#if mobile}
          <label class="field">
            <span>{t('create.name')}</span>
            <input class="input" bind:value={name} required autocapitalize="none" />
            <span class="muted hint">{t('create.nameHint')}</span>
          </label>
        {:else}
          <div class="field">
            <span>{t('create.where')}</span>
            <button type="button" class="vault-file" onclick={async () => (path = (await api.pickVault('create')) ?? path)}>
              <HardDrive size={18} class="muted" />
              <span class="mono">{path || t('unlock.choose')}</span>
            </button>
            <span class="muted hint">{t('create.whereHint')}</span>
          </div>
        {/if}
        <label class="field"><span>{t('unlock.password')}</span><Secret autocomplete="new-password" bind:value={password} required /></label>
        <label class="field">
          <span>{t('unlock.repeat')}</span>
          <Secret autocomplete="new-password" bind:value={repeat} required />
          <span class="muted hint">{t('create.passwordHint')}</span>
        </label>
        <PasswordMeter bind:password bind:repeat bind:strong />
        <KeyfileField bind:value={keyfile} />
        {#if error}<p class="error" role="alert">{error}</p>{/if}
        <div class="actions">
          <button type="button" class="btn ghost" onclick={() => (ui.screen = 'unlock')}><ArrowLeft size={16} />{t('create.back')}</button>
          <span class="spacer"></span>
          <button class="btn accent" disabled={busy || (!mobile && !path)}>{t('create.create')}</button>
        </div>
      </form>
    {:else if step === 2}
      <h1>{t('create.title')}</h1>
      <p class="lead"><TriangleAlert size={18} />{t('create.lead')}</p>
      <Words {words} />
      <!-- No copy button: the clipboard is shared with other apps and often synced. -->
      <div class="actions">
        <button class="btn" onclick={() => window.print()}><Printer size={16} />{t('create.print')}</button>
      </div>
      <label class="check"><input type="checkbox" bind:checked={written} />{t('create.check')}</label>
      <button class="btn accent wide" disabled={!written} onclick={phraseWritten}>{t('create.continue')}</button>
    {:else}
      <h1>{t('create.doneTitle')}</h1>
      {#if !mobile}
        <section class="from" aria-labelledby="from-title">
          <h2 id="from-title">{t('create.from')}</h2>
          <p class="muted hint">{t('create.fromHint')}</p>
          <div class="sources">
            {#each sources as s (s.id)}
              {@const r = imported[s.id]}
              <button class="btn source" class:ok={typeof r === 'object'} disabled={importing !== null || typeof r === 'object'} onclick={() => importFrom(s.id)}>
                <s.icon size={18} />{s.label}
              </button>
            {/each}
          </div>
          {#each sources as s (s.id)}
            {@const r = imported[s.id]}
            {#if typeof r === 'string'}<p class="hint bad">{s.label}: {r}</p>
            {:else if r}
              <p class="done">{s.label}: {t('create.imported', { h: r.hosts, k: r.keys, t: r.tunnels })}</p>
              {#each r.warnings as w}<p class="muted hint">{w}</p>{/each}
            {/if}
          {/each}
          <p class="muted hint">{t('create.termius')}</p>
          <p class="muted hint">{t('create.later')}</p>
        </section>
      {/if}
      <div class="quick">
        <div>
          <strong>{quickTitle()}</strong>
          <div class="muted hint">{quickHint(quickAvailable)}</div>
        </div>
        <button
          class="switch"
          class:on={quick}
          role="switch"
          aria-checked={quick}
          disabled={!quickAvailable}
          aria-label={quickTitle()}
          onclick={() =>
            run(async () => {
              await api.setQuickUnlock(!quick)
              quick = !quick
            })}
        ></button>
      </div>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <button class="btn accent wide" onclick={() => (ui.screen = 'hosts')}>{t('create.open')}</button>
    {/if}
  </div>
</div>

<style>
  .from {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .from h2 {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: 600;
  }
  .sources {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-2);
  }
  .source {
    justify-content: flex-start;
    gap: var(--space-2);
    height: 44px;
  }
  .source.ok {
    border-color: var(--success);
  }
  .bad {
    color: var(--danger);
  }
  .center {
    flex: 1;
    height: 100%;
    display: grid;
    place-items: center;
    background: var(--bg);
    overflow: auto;
  }
  .box {
    width: 620px;
    max-width: calc(var(--app-w, 100vw) - 32px);
    padding: var(--space-6);
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    box-shadow: var(--shadow);
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .steps {
    display: flex;
    gap: 6px;
    margin-left: auto;
  }
  .steps span {
    width: 28px;
    height: 4px;
    border-radius: 2px;
    background: var(--border-strong);
  }
  .steps .done,
  .steps .now {
    background: var(--accent);
  }
  h1 {
    margin: 0;
    font-size: var(--font-size-xl);
    font-weight: 600;
  }
  .lead {
    display: flex;
    gap: var(--space-3);
    margin: 0;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--warning) 12%, transparent);
    color: var(--text);
  }
  .lead :global(svg) {
    flex: none;
    color: var(--warning);
    margin-top: 2px;
  }
  .actions {
    display: flex;
    gap: var(--space-2);
  }
  .spacer {
    flex: 1;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-weight: 500;
  }
  .hint {
    font-size: var(--font-size-sm);
    font-weight: 400;
    margin: 0;
  }
  .vault-file {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    cursor: pointer;
    font-size: var(--font-size-sm);
    text-align: left;
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: var(--font-size-sm);
  }
  .done {
    margin: 0;
    color: var(--success);
  }
  .quick {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
  }
  .check {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    cursor: pointer;
  }
  .check input {
    width: 16px;
    height: 16px;
    accent-color: var(--accent);
  }
  .wide {
    height: 40px;
    justify-content: center;
  }
  .wide:disabled {
    opacity: 0.45;
    cursor: not-allowed;
    filter: none;
  }
</style>
