<script lang="ts">
  import PasswordMeter from '../components/PasswordMeter.svelte'
  import Secret from '../components/Secret.svelte'
  import { Fingerprint, FolderSync, Globe, HardDrive, KeyRound, Rocket, TriangleAlert, WifiOff } from '@lucide/svelte'
  import { api, errorCode, errorText, ios, mobile, type ApiError, type DocumentInput, type Opened, type PasswordLevel, type WebDavInput } from '../api'
  import KeyfileField from '../components/KeyfileField.svelte'
  import WebDavFields from '../components/WebDavFields.svelte'
  import Logo from '../components/Logo.svelte'
  import { t } from '../i18n'
  import { launch, ui } from '../state.svelte'
  import { ask } from '../trust.svelte'
  import { holdSecureScreen } from '../secure'

  let path = $state('')
  let mode = $state<'password' | 'recovery' | 'webdav' | 'document'>('password')
  // Android: the vault file another app keeps, for a new phone (it stays linked: Sync screen).
  let doc = $state<DocumentInput | null>(null)
  async function pickDoc() {
    error = ''
    doc = (await api.pickDocument().catch((e) => void (error = errorText(e)))) ?? doc
  }
  // A vault file another app handed over ("Open with", "Share"): App.svelte takes it in.
  $effect(() => {
    if (!ui.unlockPath) return
    path = ui.unlockPath
    ui.unlockPath = null
    mode = 'password'
    void tryQuickStart(path)
  })
  // Each Quick Start vault has its own device secret: whichever one is picked opens by itself.
  async function tryQuickStart(p: string) {
    if (!p) return
    const o = await api.unlockQuickStart(p).catch(() => null)
    if (o && p === path) done(o)
  }
  let dav = $state<WebDavInput>({ url: '', user: '', password: '' })
  let password = $state('')
  let keyfile = $state<string>()
  let phrase = $state('')
  // Typing the recovery phrase: kept off screenshots like the words themselves.
  $effect(() => (mode === 'recovery' ? holdSecureScreen() : undefined))
  let newPassword = $state('')
  let repeat = $state('')
  let error = $state('')
  let busy = $state(false)
  let problems = $state<Opened | null>(null)
  // Locked with a PIN set: the PIN opens the vault again (tries left), until the password is needed.
  let pin = $state('')
  let pinTries = $state<number | null>(null)

  // No vault on this device yet: first create or bring one, nothing to ask a password for.
  let loaded = $state(false)
  let isQuickStart = $state(false)
  let autoPrompted = $state(false)
  let pinInputEl = $state<HTMLInputElement | null>(null)
  const fresh = $derived(loaded && !path && mode === 'password')

  // Phones unlock by fingerprint (the system asks each time); auto-trigger on launch AND whenever
  // returning to the app from background (Point 7).
  let fingerprint = $state(false)

  async function tryAutoUnlock() {
    if (autoPrompted || busy || !loaded || problems || mode !== 'password') return
    if (document.visibilityState === 'hidden') return
    if (isQuickStart && path) {
      autoPrompted = true
      const o = await api.unlockQuickStart(path).catch(() => null)
      if (o) done(o)
      return
    }
    if (fingerprint && path) {
      autoPrompted = true
      await quick()
      return
    }
    if (pinTries !== null && pinInputEl) {
      autoPrompted = true
      pinInputEl.focus()
    }
  }

  api.status().then(async (s) => {
    path ||= s.pin?.path ?? s.recent[0] ?? ''
    pinTries = s.pin?.tries_left ?? null
    isQuickStart = !!s.quick_start
    if (mobile && path) {
      fingerprint = await api.quickUnlockOn(path).catch(() => false)
    }
    loaded = true
    if (path && launch.quickUnlock) {
      launch.quickUnlock = false
      if (s.quick_start) {
        autoPrompted = true
        const o = await api.unlockQuickStart(path).catch(() => null)
        if (o) return done(o)
      } else if (document.visibilityState !== 'hidden') {
        autoPrompted = true
        const o = await api.unlockQuick(path).catch(() => null)
        if (o) return done(o)
      }
    }
    if (pinTries !== null) {
      queueMicrotask(() => pinInputEl?.focus())
    }
  })

  $effect(() => {
    if (mobile && path) {
      api.quickUnlockOn(path).then((on) => {
        fingerprint = on
      }).catch(() => {})
    }
  })

  // Auto-pop quick unlock (biometric prompt or PIN focus) whenever the user switches back to Omnimea!
  $effect(() => {
    const onVis = () => {
      if (document.visibilityState === 'hidden') {
        autoPrompted = false
      } else if (document.visibilityState === 'visible') {
        void tryAutoUnlock()
      }
    }
    document.addEventListener('visibilitychange', onVis)
    return () => document.removeEventListener('visibilitychange', onVis)
  })

  async function startQuick() {
    if (busy) return
    busy = true
    error = ''
    try {
      await api.quickStart()
      ui.screen = 'hosts'
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }

  async function quick() {
    if (busy || !path) return
    busy = true
    error = ''
    try {
      const o = await api.unlockQuick(path)
      if (o) done(o)
      else {
        fingerprint = false
        error = t('unlock.fingerprintGone')
      }
    } catch (e) {
      if (errorCode(e) !== 'vault' || !/cancel/i.test(errorText(e))) error = errorText(e)
    } finally {
      busy = false
    }
  }

  // An older copy or a damaged file is shown before anything else: editing it could lose changes.
  function done(o: Opened) {
    password = phrase = newPassword = repeat = pin = ''
    // A phone syncs when the vault opens: the WebDAV copy (and the folder's) right away, in the
    // background; the lists refresh when it is done.
    api.sync().then((v) => (ui.changes++, adviseOnce(v.password_level))).catch(() => {})
    if (o.warnings.length || o.behind.length) problems = o
    else ui.screen = 'hosts'
  }

  // Said once on a device: a weak master password is what a stolen file falls to.
  function adviseOnce(level: PasswordLevel | null) {
    const KEY = 'omnimea.weakPasswordTold'
    if (level !== 'weak' || localStorage.getItem(KEY)) return
    localStorage.setItem(KEY, '1')
    ui.notice = t('pass.weakNotice')
  }

  async function submitPin(e: SubmitEvent) {
    e.preventDefault()
    error = ''
    busy = true
    try {
      done(await api.unlockPin(pin))
    } catch (err) {
      pin = ''
      pinTries = (await api.status()).pin?.tries_left ?? null
      error =
        pinTries === null ? t('unlock.pinGone') : errorCode(err) === 'wrong_secret' ? t('unlock.pinWrong', { n: pinTries }) : errorText(err)
    } finally {
      busy = false
    }
  }

  async function choose() {
    const picked = await api.pickVault('open')
    if (!picked) return
    path = picked
    void tryQuickStart(picked)
  }

  // A self-signed server is asked about once; trusted, its fingerprint goes with the settings.
  async function openWebdav(): Promise<Opened> {
    for (;;) {
      try {
        return await api.openWebdav(dav, password, keyfile)
      } catch (e) {
        const { host = '', fingerprint = '' } = e as ApiError
        const code = errorCode(e)
        if ((code !== 'cert_unknown' && code !== 'cert_changed') || !fingerprint || dav.cert === fingerprint) throw e
        if (!(await ask(host, fingerprint, code === 'cert_changed' ? 'certChanged' : 'cert'))) throw e
        dav.cert = fingerprint
      }
    }
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault()
    error = ''
    if (mode === 'recovery' && newPassword !== repeat) return (error = t('unlock.mismatch'))
    busy = true
    try {
      done(
        mode === 'password'
          ? await api.unlock(path, password, keyfile)
          : mode === 'webdav'
            ? await openWebdav()
            : mode === 'document'
              ? await api.openDocument(doc!, password, keyfile)
              : await api.recover(path, phrase, newPassword, keyfile),
      )
      dav.password = ''
    } catch (err) {
      error = errorText(err)
    } finally {
      busy = false
    }
  }
</script>

<div class="center">
  <div class="card box">
    <div class="brand">
      <Logo size={44} />
      <div>
        <div class="name">Omnimea</div>
        <div class="muted">{fresh ? t('unlock.welcome') : t('unlock.title')}</div>
      </div>
    </div>

    {#if problems}
      <div class="problems" role="alert">
        <strong><TriangleAlert size={16} />{t('unlock.problems')}</strong>
        {#if problems.behind.length}<p>{t('unlock.behind', { d: problems.behind.join(', ') })}</p>{/if}
        {#each problems.warnings as w}<p class="mono">{w}</p>{/each}
      </div>
      <button class="btn accent wide" onclick={() => (ui.screen = 'hosts')}>{t('unlock.continue')}</button>
    {:else if fresh}
      <p class="muted lead">{t('unlock.none')}</p>
      <button type="button" class="btn accent wide" onclick={startQuick} disabled={busy}>
        <Rocket size={16} />{t('unlock.quickStart')}
      </button>
      <p class="muted dav-hint">{t('unlock.quickStartHint')}</p>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <div class="sep"></div>
      <div class="links">
        <button type="button" class="btn ghost" onclick={() => ((mode = 'webdav'), (error = ''))}><Globe size={15} />{t('webdav.open')}</button>
        {#if !mobile}<button type="button" class="btn ghost" onclick={choose}><HardDrive size={15} />{t('unlock.choose')}</button>{/if}
        {#if mobile && !ios}
          <button type="button" class="btn ghost" onclick={() => ((mode = 'document'), (error = ''))}><FolderSync size={15} />{t('doc.open')}</button>
        {/if}
      </div>
      <button type="button" class="btn ghost create" onclick={() => (ui.screen = 'create')}>{t('unlock.create')}</button>
    {:else}
      {#if mode === 'webdav'}
        <p class="muted dav-hint">{t('webdav.openHint')}</p>
      {:else if mode === 'document'}
        <p class="muted dav-hint">{t('doc.openHint')}</p>
        <button type="button" class="vault-file" onclick={pickDoc}>
          <FolderSync size={18} class="muted" />
          <span class="mono">{doc?.name ?? t('doc.choose')}</span>
        </button>
      {:else if !mobile || path}
        <button type="button" class="vault-file" onclick={choose} disabled={mobile}>
          <HardDrive size={18} class="muted" />
          {#if path}
            <span class="mono" title={path}>{path}</span>
            {#if !mobile}<span class="muted other">{t('unlock.other')}</span>{/if}
          {:else}
            <span class="mono">{t('unlock.choose')}</span>
          {/if}
        </button>
      {/if}

      {#if pinTries !== null && mode === 'password'}
        <form onsubmit={submitPin}>
          <label class="field">
            <span>{t('unlock.pin')}</span>
            <!-- svelte-ignore a11y_autofocus -->
            <input bind:this={pinInputEl} class="input mono pin" type="password" inputmode="numeric" autocomplete="off" maxlength="12" bind:value={pin} required autofocus />
          </label>
          {#if error}<p class="error" role="alert">{error}</p>{/if}
          <button class="btn accent wide" disabled={busy}>{t('unlock.open')}</button>
          {#if fingerprint}
            <button type="button" class="btn wide" onclick={quick} disabled={busy}><Fingerprint size={16} />{ios ? 'Face ID / Touch ID' : t('unlock.fingerprint')}</button>
          {/if}
        </form>
        <div class="links">
          <button class="btn ghost" onclick={() => ((pinTries = null), (error = ''))}><KeyRound size={15} />{t('unlock.usePassword')}</button>
        </div>
      {:else}
      <form onsubmit={submit}>
        {#if mode === 'webdav'}
          <div class="dav"><WebDavFields bind:value={dav} /></div>
        {/if}
        {#if mode !== 'recovery'}
          <label class="field">
            <span>{t('unlock.password')}</span>
            <Secret autocomplete="current-password" bind:value={password} required />
          </label>
        {:else}
          <label class="field">
            <span>{t('unlock.phrase')}</span>
            <textarea class="input mono phrase" rows="3" autocomplete="off" spellcheck="false" bind:value={phrase} required></textarea>
          </label>
          <label class="field"><span>{t('unlock.newPassword')}</span><Secret autocomplete="new-password" bind:value={newPassword} required /></label>
          <label class="field"><span>{t('unlock.repeat')}</span><Secret autocomplete="new-password" bind:value={repeat} required /></label>
          <PasswordMeter bind:password={newPassword} bind:repeat />
        {/if}
        {#if error}<p class="error" role="alert">{error}</p>{/if}
        <button class="btn accent wide" disabled={busy || (mode === 'document' ? !doc : mode !== 'webdav' && !path)}>{mode === 'recovery' ? t('unlock.recover') : t('unlock.open')}</button>
        {#if fingerprint && mode === 'password'}
          <button type="button" class="btn wide" onclick={quick} disabled={busy}><Fingerprint size={16} />{ios ? 'Face ID / Touch ID' : t('unlock.fingerprint')}</button>
        {/if}
      </form>

      <div class="links">
        {#if mode === 'password'}
          <button class="btn ghost" onclick={() => ((mode = 'recovery'), (error = ''))}><KeyRound size={15} />{t('unlock.recovery')}</button>
          <button class="btn ghost" onclick={() => ((mode = 'webdav'), (error = ''))}><Globe size={15} />{t('webdav.open')}</button>
          {#if mobile && !ios}
            <button class="btn ghost" onclick={() => ((mode = 'document'), (error = ''))}><FolderSync size={15} />{t('doc.open')}</button>
          {/if}
        {:else}
          <button class="btn ghost" onclick={() => ((mode = 'password'), (error = ''))}><KeyRound size={15} />{t('unlock.back')}</button>
        {/if}
        <KeyfileField bind:value={keyfile} />
      </div>
      <div class="sep"></div>
      <button class="btn ghost create" onclick={() => (ui.screen = 'create')}>{t('unlock.create')}</button>
      {/if}
    {/if}
  </div>
  <p class="muted offline"><WifiOff size={14} />{t('unlock.offline')}</p>
</div>

<style>
  .dav {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
    font-size: var(--font-size-sm);
  }
  .dav :global(label) {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .dav :global(.wide) {
    grid-column: 1 / -1;
  }
  .lead {
    margin: 0;
  }
  .dav-hint {
    margin: 0;
    font-size: var(--font-size-sm);
  }
  .center {
    flex: 1;
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-4);
    background:
      radial-gradient(circle at 50% 30%, color-mix(in srgb, var(--accent) 10%, transparent), transparent 55%),
      var(--bg);
  }
  .box {
    width: 440px;
    max-width: calc(var(--app-w, 100vw) - 32px);
    padding: var(--space-6);
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    box-shadow: var(--shadow);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .name {
    font-size: var(--font-size-xl);
    font-weight: 600;
    letter-spacing: -0.01em;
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
  .vault-file .mono {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .other {
    font-size: var(--font-size-xs);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-weight: 500;
  }
  .wide {
    height: 40px;
    justify-content: center;
    font-size: var(--font-size-lg);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  .pin {
    letter-spacing: 0.3em;
  }
  .phrase {
    height: auto;
    padding: var(--space-2) var(--space-3);
    resize: none;
  }
  .error {
    margin: 0;
    color: var(--danger);
    font-size: var(--font-size-sm);
  }
  .problems {
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--warning) 14%, transparent);
  }
  .problems strong {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--warning);
  }
  .problems p {
    margin: var(--space-2) 0 0;
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  .links {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
  }
  .sep {
    height: 1px;
    background: var(--border);
  }
  .create {
    justify-content: center;
    color: var(--accent);
  }
  .offline {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--font-size-sm);
  }
</style>
