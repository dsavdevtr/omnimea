<script lang="ts">
  import Secret from '../components/Secret.svelte'
  import { Check, Cloud, CloudCog, FolderOpen, Database, FolderSync, Globe, HardDrive, Laptop, Monitor, RefreshCw, Server, Share2, ShieldCheck, Smartphone, SquareTerminal, TriangleAlert } from '@lucide/svelte'
  import { api, errorText, ios, mobile, type DeviceView, type DocumentInput, type HostView, type Keyfile, type SftpCopyInput, type SyncView, type WebDavInput } from '../api'
  import Dialog from '../components/Dialog.svelte'
  import KeyfileField from '../components/KeyfileField.svelte'
  import PasswordMeter from '../components/PasswordMeter.svelte'
  import Words from '../components/Words.svelte'
  import PromoteDialog from '../components/PromoteDialog.svelte'
  import WebDavFields, { type DavPreset } from '../components/WebDavFields.svelte'
  import { since, t } from '../i18n'
  import { ask, trusting } from '../trust.svelte'
  import { confirm } from '../confirm.svelte'
  import FolderPicker from '../components/FolderPicker.svelte'
  import { quickHint, quickTitle } from '../quick'

  let view = $state<SyncView | null>(null)
  let at = $state(0)
  let error = $state('')
  let shareNotice = $state('')
  let busy = $state(false)

  async function sync() {
    busy = true
    error = ''
    try {
      view = await api.sync()
      at = Date.now()
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }

  // Render local vault/cloud configuration immediately so the screen is NEVER blank, then sync in background.
  // A Quick Start vault (no master password yet): no copy may leave this device (Rust refuses too).
  let quickStart = $state(false)
  let promoting = $state(false)
  async function init() {
    api.status().then((s) => (quickStart = !!s.quick_start)).catch(() => {})
    try {
      view = await api.syncStatus()
      at = Date.now()
    } catch (e) {
      error = errorText(e)
    }
    void sync()
  }
  init()

  async function shareVault() {
    error = ''
    shareNotice = ''
    try {
      const path = await api.shareVault()
      shareNotice = `${t('sync.shared')}: ${path}`
      setTimeout(() => (shareNotice = ''), 5000)
    } catch (e) {
      error = errorText(e)
    }
  }

  // Revoking a device, or only changing the master password ('password'): a new password, then the
  // new recovery phrase, shown once. The dialog does not close on the phrase until it is marked as
  // written down.
  let revoking = $state<DeviceView | 'password' | null>(null)
  let newStrong = $state(false)
  let newPassword = $state('')
  let newRepeat = $state('')
  let newKeyfile = $state<Keyfile | undefined>()
  let words = $state<string[]>([])
  let written = $state(false)
  let revokeError = $state('')
  function startRevoke(d: DeviceView | 'password') {
    revoking = d
    newStrong = !!view?.strong_kdf
    newPassword = newRepeat = revokeError = ''
    newKeyfile = undefined
    words = []
    written = false
  }
  function closeRevoke() {
    if (words.length && !written) return
    revoking = null
    words = []
  }
  async function revoke() {
    if (words.length) return closeRevoke()
    if (newPassword !== newRepeat) return void (revokeError = t('unlock.mismatch'))
    busy = true
    revokeError = ''
    try {
      words = (await api.rekey(revoking === 'password' ? [] : [revoking!.id], newPassword, newKeyfile, newStrong)).split(' ')
      newPassword = newRepeat = ''
    } catch (e) {
      revokeError = errorText(e)
    } finally {
      busy = false
    }
    if (words.length) sync()
  }

  // The vault got a new key on another device: its new password, once.
  let reopenPassword = $state('')
  let reopenKeyfile = $state<Keyfile | undefined>()
  let reopenError = $state('')
  async function reopen(e: SubmitEvent) {
    e.preventDefault()
    busy = true
    reopenError = ''
    try {
      await api.reopen(reopenPassword, reopenKeyfile)
      reopenPassword = ''
      reopenKeyfile = undefined
    } catch (e) {
      reopenError = errorText(e)
    } finally {
      busy = false
    }
    if (!reopenError) sync()
  }

  // …or it did not: whoever can write to the sync folder can put such a file there.
  async function notMine() {
    if (!(await confirm(t('rekeyed.notMine'), t('rekeyed.notMineAsk'), t('rekeyed.notMine')))) return
    busy = true
    reopenError = ''
    try {
      view = await api.notMine()
      at = Date.now()
    } catch (e) {
      reopenError = errorText(e)
    } finally {
      busy = false
    }
  }

  // The WebDAV form: open while editing (the password is never shown back, so it is asked again).
  let dav = $state<WebDavInput | null>(null)
  let preset = $state<DavPreset>('webdav')
  // The ways to keep a copy, as a list; the ones not built yet say why.
  const methods: { id: DavPreset | 'sftp' | 's3' | 'oauth'; icon: typeof Cloud; name: () => string; note: () => string }[] = [
    { id: 'nextcloud', icon: Cloud, name: () => 'Nextcloud', note: () => 'WebDAV' },
    { id: 'yandex', icon: HardDrive, name: () => t('sync.yandex'), note: () => 'WebDAV' },
    { id: 'webdav', icon: Globe, name: () => t('sync.otherDav'), note: () => 'ownCloud, Synology, rclone…' },
    { id: 'sftp', icon: Server, name: () => t('sync.sftp'), note: () => t('sync.sftpNote') },
    { id: 's3', icon: Database, name: () => t('sync.s3'), note: () => 'AWS, MinIO, Yandex Object Storage, R2…' },
    { id: 'oauth', icon: CloudCog, name: () => 'Google Drive, Dropbox, OneDrive', note: () => t('sync.oauth') },
  ]
  const fileName = () => view?.path.split(/[\\/]/).pop() || 'personal.omnimea'
  let davError = $state('')
  // The SFTP copy: a host of this vault and the file's path there.
  // Setting the PIN: asked twice (a typo would lock the user out of the PIN at once).
  let pinForm = $state<{ pin: string; repeat: string; error: string } | null>(null)
  async function togglePin() {
    if (!view) return
    if (!view.pin) return void (pinForm = { pin: '', repeat: '', error: '' })
    try {
      await api.setPin(null)
      view.pin = false
    } catch (e) {
      error = errorText(e)
    }
  }
  async function savePin(f: { pin: string; repeat: string; error: string }) {
    if (f.pin !== f.repeat) return void (f.error = t('pin.mismatch'))
    try {
      await api.setPin(f.pin)
      if (view) view.pin = true
      pinForm = null
    } catch (e) {
      f.error = errorText(e)
    }
  }
  let sftpForm = $state<SftpCopyInput | null>(null)
  // The copy's folder picked on the host (its own SFTP connection while the picker is open).
  let browsing = $state<{ conn: number; home: string } | null>(null)
  async function browseSftp() {
    if (!sftpForm?.host) return
    sftpError = ''
    try {
      const host = sftpForm.host
      const { id, home } = await trusting((accept) => api.openFiles(host, accept))
      browsing = { conn: id, home }
    } catch (e) {
      sftpError = errorText(e)
    }
  }
  function closeBrowse() {
    if (browsing) api.closeFiles(browsing.conn).catch(() => {})
    browsing = null
  }
  function sftpStart(home: string): string {
    const p = sftpForm?.path.trim() ?? ''
    const dir = p.includes('/') ? p.slice(0, p.lastIndexOf('/')) || '/' : ''
    return dir.startsWith('/') ? dir : dir ? `${home}/${dir}` : home
  }
  let sftpError = $state('')
  let hostList = $state<HostView[]>([])
  async function editSftp() {
    sftpError = ''
    hostList = await api.hosts().catch(() => [])
    sftpForm = view?.sftp ? { host: view.sftp.host, path: view.sftp.path } : { host: hostList[0]?.id ?? '', path: fileName() }
  }
  async function saveSftp(input: SftpCopyInput | null) {
    busy = true
    sftpError = ''
    try {
      view = await api.setSftpCopy(input)
      at = Date.now()
      sftpForm = null
    } catch (e) {
      sftpError = errorText(e)
    } finally {
      busy = false
    }
  }
  async function saveDav(input: WebDavInput | null) {
    busy = true
    davError = ''
    try {
      view = await api.setWebdav(input)
      at = Date.now()
      dav = null
    } catch (e) {
      davError = errorText(e)
    } finally {
      busy = false
    }
  }

  // A self-signed server: its certificate is shown to be checked, and trusted by its fingerprint.
  async function checkCert(url: string, fingerprint: string, changed: boolean) {
    if (!(await ask(new URL(url).host, fingerprint, changed ? 'certChanged' : 'cert'))) return
    busy = true
    try {
      view = await api.trustWebdavCert(fingerprint)
      at = Date.now()
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }

  // Android: the vault file another app keeps (Nextcloud, Syncthing), picked once and synced in place.
  async function setDoc(input: DocumentInput | null) {
    busy = true
    error = ''
    try {
      view = await api.setDocument(input)
      at = Date.now()
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }
  async function pickDoc() {
    const d = await api.pickDocument().catch((e) => void (error = errorText(e)))
    if (d) await setDoc(d)
  }

  async function toggleQuick() {
    if (view?.quick_unlock == null) return
    try {
      await api.setQuickUnlock(!view.quick_unlock)
      view.quick_unlock = !view.quick_unlock
    } catch (e) {
      error = errorText(e)
    }
  }

  const platforms: Record<string, [string, typeof Laptop]> = {
    macos: ['macOS', Laptop],
    windows: ['Windows', Monitor],
    linux: ['Linux', SquareTerminal],
    android: ['Android', Smartphone],
    ios: ['iOS', Smartphone],
  }
  const seen = (ms: number) => (Date.now() - ms < 60_000 ? t('now') : t('host.seen', { t: since(ms) }))
</script>

<div class="page narrow">
  <div class="page-head">
    <h1>{t('sync.title')}</h1>
    <span class="spacer"></span>
    {#if !quickStart}
      <button type="button" class="btn" onclick={shareVault} disabled={!view}>
        <Share2 size={15} />{t('sync.share')}
      </button>
    {/if}
    <button type="button" class="btn accent" onclick={sync} disabled={busy}>
      <RefreshCw size={16} class={busy ? 'spin' : ''} />{busy ? t('sync.loading') : t('sync.test')}
    </button>
  </div>

  {#if error}<p class="alert" role="alert"><TriangleAlert size={15} />{error}</p>{/if}
  {#if shareNotice}<p class="ok-note" role="status"><Check size={15} />{shareNotice}</p>{/if}

  {#if view?.rekeyed}
    <form class="card rekeyed" onsubmit={reopen}>
      <strong><TriangleAlert size={16} />{t('rekeyed.title')}</strong>
      <p class="muted">{t('rekeyed.hint')}</p>
      {#if view.rekeyed_files.length}
        <ul class="muted" aria-label={t('rekeyed.files')}>
          {#each view.rekeyed_files as f (f)}<li class="mono">{f}</li>{/each}
        </ul>
      {/if}
      <label class="pw">{t('revoke.password')}<Secret autocomplete="current-password" bind:value={reopenPassword} required /></label>
      <KeyfileField bind:value={reopenKeyfile} />
      {#if reopenError}<p class="error" role="alert">{reopenError}</p>{/if}
      <div class="acts">
        <button class="btn accent" disabled={busy}>{t('rekeyed.open')}</button>
        <button type="button" class="btn" onclick={notMine} disabled={busy}>{t('rekeyed.notMine')}</button>
      </div>
      <p class="muted">{t('rekeyed.notMineHint')}</p>
    </form>
  {/if}

  {#if view}
    <div class="card file">
      <span class="big-icon"><Cloud size={22} /></span>
      <div class="what">
        <div class="muted label">{t('sync.file')}</div>
        <div class="mono">{view.path}</div>
        <div class="stats">
          <span><span class="dot" class:ok={!view.main_error}></span>{t('sync.last')}: {seen(at)} · {view.wrote ? t('sync.wrote') : t('sync.unchanged')}</span>
          {#if view.merged}<span>{t('sync.merged')}: {view.merged}</span>{/if}
          {#if view.removed}<span>{t('sync.removed')}: {view.removed}</span>{/if}
        </div>
      </div>
      {#if !quickStart}
        <div class="dav-actions">
          <button type="button" class="btn" onclick={shareVault}><Share2 size={14} />{t('sync.share')}</button>
        </div>
      {/if}
    </div>
    {#if quickStart}
      <div class="card file quick-start" role="status">
        <span class="big-icon"><ShieldCheck size={22} /></span>
        <div class="what">
          <div class="muted label">{t('quickStart.title')}</div>
          <div>{t('quickStart.noCopies')}</div>
        </div>
        <div class="dav-actions">
          <button type="button" class="btn accent" onclick={() => (promoting = true)}>{t('quickStart.setup')}</button>
        </div>
      </div>
    {/if}
    {#if view.main_error}<p class="alert" role="alert"><TriangleAlert size={15} />{t('sync.mainError')}: {view.main_error}</p>{/if}
    {#if view.kept.length}
      <div class="kept">
        <strong>{t('sync.kept')}</strong>
        {#each view.kept as k}<div class="mono">{k}</div>{/each}
      </div>
    {/if}
    {#if view.webdav}
      <div class="card file">
        <span class="big-icon"><Globe size={22} /></span>
        <div class="what">
          <div class="muted label">{view.webdav.region ? `S3 · ${view.webdav.region}` : t('webdav.title')}</div>
          <div class="mono">{view.webdav.url}</div>
          <div class="stats">
            <span><span class="dot" class:ok={!view.webdav.error}></span>{view.webdav.user} · {view.webdav.cert_changed ? t('webdav.changed') : view.webdav.refused_cert ? t('webdav.untrusted') : view.webdav.error ? view.webdav.error : view.webdav.wrote ? t('sync.wrote') : t('webdav.ok')}</span>
            {#if view.webdav.cert}<span>{t('webdav.pinned')}</span>{/if}
          </div>
        </div>
        <div class="dav-actions">
          {#if view.webdav.refused_cert}
            {@const { url, refused_cert, cert_changed } = view.webdav}
            <button class={cert_changed ? 'btn' : 'btn accent'} onclick={() => checkCert(url, refused_cert, cert_changed)} disabled={busy}>{t('webdav.check')}</button>
          {/if}
          <button class="btn" onclick={() => ((preset = view!.webdav!.region ? 's3' : 'webdav'), (dav = { url: view!.webdav!.url, user: view!.webdav!.user, password: '', cert: view!.webdav!.cert, region: view!.webdav!.region }))}>{t('webdav.edit')}</button>
          <button class="btn ghost" onclick={() => saveDav(null)} disabled={busy}>{t('webdav.off')}</button>
        </div>
      </div>
    {/if}
    {#if view.sftp}
      <div class="card file">
        <span class="big-icon"><Server size={22} /></span>
        <div class="what">
          <div class="muted label">{t('sync.sftp')}</div>
          <div class="mono">{view.sftp.host_name}:{view.sftp.path}</div>
          <div class="stats">
            <span><span class="dot" class:ok={!view.sftp.error}></span>{view.sftp.error ?? (view.sftp.wrote ? t('sync.wrote') : t('webdav.ok'))}</span>
          </div>
          {#if view.sftp.error?.includes('not a known host')}<div class="muted">{t('sftpCopy.knownFirst')}</div>{/if}
        </div>
        <div class="dav-actions">
          <button class="btn" onclick={() => editSftp()}>{t('webdav.edit')}</button>
          <button class="btn ghost" onclick={() => saveSftp(null)} disabled={busy}>{t('webdav.off')}</button>
        </div>
      </div>
    {/if}
    {#if !quickStart && (!view.webdav || !view.sftp)}
      <div class="card file">
        <span class="big-icon"><Cloud size={22} /></span>
        <div class="what">
          <div class="muted label">{t('sync.methods')}</div>
          <div class="muted">{t('webdav.hint')}</div>
          <ul class="methods" aria-label={t('sync.methods')}>
            {#each methods.filter((m) => (m.id === 'sftp' ? !view!.sftp : !(view!.webdav && (m.id === 'nextcloud' || m.id === 'yandex' || m.id === 'webdav' || m.id === 's3')))) as m (m.id)}
              {@const ready = m.id !== 'oauth'}
              <li><button class="method" disabled={!ready} onclick={() => (m.id === 'sftp' ? editSftp() : ((preset = m.id as DavPreset), (dav = { url: '', user: '', password: '', region: m.id === 's3' ? '' : null })))}>
                <m.icon size={20} />
                <span><strong>{m.name()}</strong><span class="muted">{m.note()}</span></span>
              </button></li>
            {/each}
          </ul>
        </div>
      </div>
    {/if}
    {#if mobile && !ios && !quickStart}
      <div class="card file">
        <span class="big-icon"><FolderSync size={22} /></span>
        <div class="what">
          <div class="muted label">{t('doc.title')}</div>
          {#if view.document}
            <div class="mono">{view.document.name}</div>
            <div class="stats">
              <span><span class="dot" class:ok={!view.document.error}></span>{view.document.error ?? (view.document.wrote ? t('sync.wrote') : t('webdav.ok'))}</span>
            </div>
          {:else}
            <div class="muted">{t('doc.hint')}</div>
          {/if}
        </div>
        <div class="dav-actions">
          <button class="btn" onclick={pickDoc} disabled={busy}>{view.document ? t('doc.other') : t('doc.pick')}</button>
          {#if view.document}<button class="btn ghost" onclick={() => setDoc(null)} disabled={busy}>{t('webdav.off')}</button>{/if}
        </div>
      </div>
    {/if}
    <p class="note"><ShieldCheck size={15} />{t('sync.encrypted')}</p>

    <h2>{t('sync.devices')}</h2>
    <div class="card list">
      {#each [...view.devices].sort((a, b) => b.last_write - a.last_write) as d (d.id)}
        {@const [platform, Icon] = platforms[d.platform] ?? [d.platform, Laptop]}
        <div class="row">
          <Icon size={18} class="muted" />
          <strong>{d.name}</strong>
          {#if d.this_device}<span class="badge accent">{t('sync.thisDevice')}</span>{/if}
          <span class="spacer"></span>
          <span class="muted">{platform}</span>
          <span class="muted seen">{seen(d.last_write)}</span>
          {#if !d.this_device}<button class="btn ghost" onclick={() => startRevoke(d)} disabled={busy}>{t('sync.revoke')}</button>{/if}
        </div>
      {/each}
    </div>

    {#if !quickStart}
      <div class="card quick">
        <div>
          <strong>{t('pass.card')}</strong>
          <div class="muted">
            {view.password_level ? t(`pass.${view.password_level}`) : t('pass.unknown')}{view.strong_kdf ? ` · ${t('pass.cardStrong')}` : ''}
          </div>
          {#if view.password_level === 'weak'}<div class="weak-pass">{t('pass.weakAdvice')}</div>{/if}
        </div>
        <button class="btn" onclick={() => startRevoke('password')} disabled={busy || view.rekeyed}>{t('pass.change')}</button>
      </div>
    {/if}
    <div class="card quick">
      <div>
        <strong>{quickTitle()}</strong>
        <div class="muted">{quickHint(view.quick_unlock !== null)}</div>
      </div>
      <button
        class="switch"
        class:on={view.quick_unlock}
        role="switch"
        aria-checked={!!view.quick_unlock}
        disabled={view.quick_unlock === null}
        onclick={toggleQuick}
        aria-label={quickTitle()}
      ></button>
    </div>
    <div class="card quick">
      <div>
        <strong>{t('pin.title')}</strong>
        <div class="muted">{t('pin.hint')}</div>
      </div>
      <button class="switch" class:on={view.pin} role="switch" aria-checked={view.pin} onclick={togglePin} aria-label={t('pin.title')}></button>
    </div>
  {/if}
</div>
{#if pinForm}
  {@const f = pinForm}
  <Dialog title={t('pin.set')} onclose={() => (pinForm = null)} onsubmit={() => savePin(f)} error={f.error} submit={t('pin.on')} width={420}>
    <label class="wide">{t('pin.field')}<input class="input mono" type="password" inputmode="numeric" autocomplete="new-password" maxlength="12" pattern={'[0-9]{6,12}'} bind:value={f.pin} required /></label>
    <label class="wide">{t('pin.repeat')}<input class="input mono" type="password" inputmode="numeric" autocomplete="new-password" maxlength="12" bind:value={f.repeat} required /></label>
  </Dialog>
{/if}
{#if dav}
  <Dialog title={preset === 's3' ? 'S3' : t('webdav.title')} onclose={() => (dav = null)} onsubmit={() => saveDav(dav)} error={davError} {busy} submit={t('webdav.save')} width={560}>
    <WebDavFields bind:value={dav} {preset} file={fileName()} />
  </Dialog>
{/if}
{#if promoting}
  <PromoteDialog onclose={() => (promoting = false)} ondone={() => ((quickStart = false), void sync())} />
{/if}
{#if revoking}
  <Dialog
    title={words.length ? t('revoke.phraseTitle') : revoking === 'password' ? t('pass.changeTitle') : t('revoke.title', { name: revoking.name })}
    onclose={closeRevoke}
    onsubmit={revoke}
    error={revokeError}
    busy={busy || (words.length > 0 && !written)}
    submit={words.length ? t('revoke.done') : revoking === 'password' ? t('pass.changeSubmit') : t('revoke.submit')}
    danger={!words.length && revoking !== 'password'}
    width={600}
  >
    {#if words.length}
      <p class="wide lead"><TriangleAlert size={16} />{t('revoke.phraseLead')}</p>
      <div class="wide"><Words {words} /></div>
      <label class="check wide"><input type="checkbox" bind:checked={written} />{t('create.check')}</label>
    {:else}
      <p class="wide">{revoking === 'password' ? t('pass.changeLead') : t('revoke.lead', { name: revoking.name })}</p>
      <label class="wide">{t('revoke.password')}
        <Secret autocomplete="new-password" bind:value={newPassword} required />
      </label>
      <label class="wide">{t('unlock.repeat')}
        <Secret autocomplete="new-password" bind:value={newRepeat} required />
        <span class="hint">{t('revoke.passwordHint')}</span>
      </label>
      <PasswordMeter bind:password={newPassword} bind:repeat={newRepeat} bind:strong={newStrong} />
      <div class="wide"><KeyfileField bind:value={newKeyfile} /></div>
    {/if}
  </Dialog>
{/if}
{#if browsing && sftpForm}
  {@const conn = browsing.conn}
  <FolderPicker
    start={sftpStart(browsing.home)}
    list={(dir) => api.listFiles(conn, dir)}
    onpick={(dir) => {
      const file = sftpForm!.path.trim().split('/').pop() || fileName()
      sftpForm!.path = `${dir === '/' ? '' : dir}/${file}`
      closeBrowse()
    }}
    onclose={closeBrowse}
  />
{/if}
{#if sftpForm}
  <Dialog title={t('sync.sftp')} onclose={() => (sftpForm = null)} onsubmit={() => saveSftp(sftpForm)} error={sftpError} {busy} submit={t('webdav.save')} width={560}>
    <label class="wide">{t('sftpCopy.host')}
      <select class="input" bind:value={sftpForm.host} required>
        {#each hostList as h (h.id)}<option value={h.id}>{h.name}{h.address ? ` (${h.address})` : ''}</option>{/each}
      </select>
    </label>
    <label class="wide">{t('sftpCopy.path')}
      <div class="path-row">
        <input class="input mono" bind:value={sftpForm.path} required autocapitalize="none" spellcheck="false" />
        <button type="button" class="btn ghost small" onclick={browseSftp} disabled={!sftpForm.host}><FolderOpen size={14} />{t('folder.browse')}</button>
      </div>
      <span class="hint">{t('sftpCopy.pathHint')}</span>
    </label>
  </Dialog>
{/if}

<style>
  .methods {
    list-style: none;
    padding: 0;
    margin-bottom: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
  .method {
    width: 100%;
    height: 100%;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .method:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .method:disabled {
    cursor: default;
    opacity: 0.6;
  }
  .method > span {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .method .muted {
    font-size: var(--font-size-xs);
  }
  .narrow {
    max-width: 860px;
  }
  .what {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .dav-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--space-2);
  }
  @media (max-width: 720px) {
    .file {
      flex-wrap: wrap;
    }
    /* The buttons go under the text, which keeps the width. */
    .dav-actions {
      width: 100%;
    }
  }
  .file {
    display: flex;
    gap: var(--space-4);
    padding: var(--space-4);
  }
  .big-icon {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--radius-md);
    background: color-mix(in srgb, var(--accent) 15%, transparent);
    color: var(--accent);
  }
  .label {
    font-size: var(--font-size-sm);
  }
  .stats {
    display: flex;
    gap: var(--space-5);
    margin-top: var(--space-2);
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
  .stats span {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .alert,
  .kept {
    display: flex;
    gap: var(--space-2);
    margin: var(--space-3) 0 0;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  .alert {
    align-items: center;
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger);
  }
  .weak-pass {
    color: var(--danger);
  }
  .rekeyed {
    display: grid;
    gap: var(--space-3);
    padding: var(--space-4) var(--space-5);
    margin-bottom: var(--space-4);
    border-color: var(--warning);
  }
  .rekeyed strong {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .rekeyed p {
    margin: 0;
  }
  .rekeyed .pw {
    display: grid;
    gap: var(--space-1);
    max-width: 360px;
    font-size: var(--font-size-sm);
  }
  .rekeyed ul {
    margin: 0;
    padding-left: var(--space-5);
    overflow-wrap: anywhere;
  }
  .rekeyed .acts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .lead {
    display: flex;
    gap: var(--space-2);
    margin: 0;
  }
  .lead :global(svg) {
    flex: none;
    color: var(--warning);
    margin-top: 2px;
  }
  .kept {
    flex-direction: column;
    background: color-mix(in srgb, var(--warning) 12%, transparent);
  }
  .note {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-2);
    font-size: var(--font-size-sm);
  }
  h2 {
    margin: var(--space-5) 0 var(--space-3);
    font-size: var(--font-size-sm);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-2);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid var(--border);
  }
  .row:last-child {
    border-bottom: 0;
  }
  .row strong {
    font-weight: 500;
  }
  .spacer {
    flex: 1;
  }
  .seen {
    width: 110px;
    text-align: right;
  }
  .quick {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    margin-top: var(--space-5);
    padding: var(--space-4);
  }
  .quick .muted {
    font-size: var(--font-size-sm);
    margin-top: 2px;
  }

  .ok-note {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: var(--space-3) 0 0;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    font-size: var(--font-size-sm);
    background: color-mix(in srgb, var(--success) 14%, transparent);
    color: var(--success);
    overflow-wrap: anywhere;
  }
  :global(.spin) {
    animation: sync-spin 0.9s linear infinite;
  }
  @keyframes sync-spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }
  .path-row {
    display: flex;
    gap: var(--space-2);
  }
  .path-row .input {
    flex: 1;
    min-width: 0;
  }
</style>
