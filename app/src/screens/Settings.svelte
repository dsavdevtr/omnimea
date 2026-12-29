<script lang="ts">
  import { KeyRound, Lock, Minus, Monitor, Moon, Plus, ShieldCheck, Sun, SunDim } from '@lucide/svelte'
  import tokens from '../design/tokens.json'
  import { accents, family } from '../design/tokens'
  import { t } from '../i18n'
  import { autoLocks, autoSize, ui, type AgentHistory, type AlertKind, type UiSize } from '../state.svelte'
  import { confirm } from '../confirm.svelte'
  import { clearAgentStore } from '../agent/vaultstore'
  import { api, errorText, ios, mobile } from '../api'
  import { quickHint, quickTitle } from '../quick'
  import { rowKeys } from '../components/KeyRow.svelte'
  import Dialog from '../components/Dialog.svelte'
  import SchemePicker from '../components/SchemePicker.svelte'
  import Secret from '../components/Secret.svelte'
  import PromoteDialog from '../components/PromoteDialog.svelte'
  import { openLink } from '../remotefile.svelte'

  const repo = 'https://github.com/dsavdevtr/omnimea'
  // The licence texts are half a megabyte: loaded only when asked for.
  let licenses = $state('')
  const closeLicenses = () => void (licenses = '')
  async function showLicenses() {
    licenses = (await import('../licenses.txt?raw')).default
  }

  const toggleKey = (id: string) =>
    (ui.keyRow = ui.keyRow.includes(id) ? ui.keyRow.filter((k) => k !== id) : rowKeys.map((k) => k.id).filter((k) => k === id || ui.keyRow.includes(k)))

  let quickUnlock = $state<boolean | null>(null)
  let quickLoaded = $state(false)
  let quickBusy = $state(false)
  let quickError = $state('')

  let pinOn = $state<boolean | null>(null)
  let pinBusy = $state(false)
  let pinError = $state('')
  let pinDialog = $state(false)
  let pinA = $state('')
  let pinB = $state('')

  let isQuickStart = $state(false)
  let promoteDialog = $state(false)

  async function loadSecurity() {
    try {
      const [sv, st] = await Promise.all([api.syncStatus(), api.status()])
      quickUnlock = sv.quick_unlock
      pinOn = sv.pin
      isQuickStart = !!st.quick_start
    } catch (e) {
      quickError = errorText(e)
    } finally {
      quickLoaded = true
    }
  }
  loadSecurity()

  // Every agent chat kept on this device (the encrypted file and memory), after asking.
  let historyCleared = $state(false)
  async function clearHistory() {
    if (!(await confirm(t('settings.clearHistory'), t('settings.clearHistoryAsk'), t('settings.clearHistory')))) return
    await clearAgentStore()
    historyCleared = true
  }

  async function toggleQuick() {
    if (quickUnlock === null || quickBusy) return
    quickError = ''
    quickBusy = true
    try {
      await api.setQuickUnlock(!quickUnlock)
      quickUnlock = !quickUnlock
    } catch (e) {
      quickError = errorText(e)
    } finally {
      quickBusy = false
    }
  }

  async function togglePin() {
    if (pinBusy) return
    pinError = ''
    if (pinOn) {
      pinBusy = true
      try {
        await api.setPin(null)
        pinOn = false
      } catch (e) {
        pinError = errorText(e)
      } finally {
        pinBusy = false
      }
      return
    }
    pinA = ''
    pinB = ''
    pinError = ''
    pinDialog = true
  }

  async function savePin() {
    pinError = ''
    if (pinA !== pinB) {
      pinError = t('pin.mismatch')
      return
    }
    pinBusy = true
    try {
      await api.setPin(pinA)
      pinOn = true
      pinDialog = false
      pinA = ''
      pinB = ''
    } catch (e) {
      pinError = errorText(e)
    } finally {
      pinBusy = false
    }
  }

</script>

<div class="page narrow">
  <div class="page-head"><h1>{t('settings.title')}</h1></div>

  <div class="card group">
    <div class="row">
      <span>{t('settings.theme')}</span>
      <div class="seg">
        <button class:on={ui.themeMode === 'dark'} onclick={() => (ui.themeMode = 'dark')}><Moon size={15} />{t('settings.dark')}</button>
        <button class:on={ui.themeMode === 'white'} onclick={() => (ui.themeMode = 'white')}><Sun size={15} />{t('settings.white')}</button>
        <button class:on={ui.themeMode === 'light'} onclick={() => (ui.themeMode = 'light')}><SunDim size={15} />{t('settings.light')}</button>
        <button class:on={ui.themeMode === 'system'} onclick={() => (ui.themeMode = 'system')}><Monitor size={15} />{t('settings.system')}</button>
      </div>
    </div>
    <div class="row">
      <span>{t('settings.accent')}</span>
      <div class="swatches">
        {#each accents as a}
          <button
            class="swatch"
            class:on={ui.accent === a}
            style:background={tokens.accents[a][family(ui.theme)]}
            onclick={() => (ui.accent = a)}
            aria-label={a}
          ></button>
        {/each}
      </div>
    </div>
    <div class="row">
      <span>{t('settings.uiSize')}</span>
      <div class="seg" role="radiogroup" aria-label={t('settings.uiSize')}>
        {#each [['auto', t('settings.sizeAuto')], ['compact', t('settings.sizeCompact')], ['normal', t('settings.sizeNormal')], ['large', t('settings.sizeLarge')]] as [size, label] (size)}
          <button role="radio" aria-checked={ui.uiSize === size} class:on={ui.uiSize === size} onclick={() => (ui.uiSize = size as UiSize)}>{label}</button>
        {/each}
      </div>
    </div>
    <p class="hint">{t('settings.uiSizeHint', { now: t(autoSize() === 'normal' ? 'settings.sizeNormal' : 'settings.sizeCompact') })}</p>
    <div class="row">
      <span>{t('settings.lang')}</span>
      <div class="seg">
        <button class:on={ui.lang === 'ru'} onclick={() => (ui.lang = 'ru')}>Русский</button>
        <button class:on={ui.lang === 'en'} onclick={() => (ui.lang = 'en')}>English</button>
      </div>
    </div>
  </div>

  <h2>{t('settings.terminal')}</h2>
  <div class="card group">
    <div class="row">
      <span>{t('settings.font')}</span>
      <div class="font">
        <button class="btn ghost icon" onclick={() => (ui.fontSize = Math.max(10, ui.fontSize - 1))} disabled={ui.fontSize <= 10} aria-label={t('settings.smaller')}><Minus size={15} /></button>
        <span class="mono secondary" aria-live="polite">JetBrains Mono · {ui.fontSize}</span>
        <button class="btn ghost icon" onclick={() => (ui.fontSize = Math.min(20, ui.fontSize + 1))} disabled={ui.fontSize >= 20} aria-label={t('settings.bigger')}><Plus size={15} /></button>
      </div>
    </div>
    <div class="row top">
      <span>{t('settings.scheme')}</span>
      <SchemePicker bind:value={ui.termScheme} label={t('settings.scheme')} />
    </div>
    <p class="hint">{t('settings.schemeHint')}</p>
    <div class="row top">
      <span>{t('settings.keyRow')}</span>
      <div class="keys">
        {#each rowKeys as k (k.id)}
          <button class="chip mono" class:active={ui.keyRow.includes(k.id)} aria-pressed={ui.keyRow.includes(k.id)} onclick={() => toggleKey(k.id)}>{k.paste ? t('session.paste') : k.select ? t('term.selectText') : k.label}</button>
        {/each}
      </div>
    </div>
    <p class="hint">{t('settings.keyRowHint')}</p>
  </div>

  <h2>{t('nav.inbox')}</h2>
  <div class="card group">
    <div class="row">
      <span>{t('settings.agentAlerts')}</span>
      <button
        type="button"
        class="switch"
        class:on={ui.agentAlerts}
        role="switch"
        aria-checked={ui.agentAlerts}
        onclick={() => {
          ui.agentAlerts = !ui.agentAlerts
          if (ui.agentAlerts && typeof Notification !== 'undefined' && Notification.permission === 'default') {
            Notification.requestPermission().catch(() => {})
          }
        }}
        aria-label={t('settings.agentAlerts')}
      ></button>
    </div>
    <p class="hint">{t('settings.agentAlertsDesc')}</p>
    {#if ui.agentAlerts}
      <div class="row top">
        <span>{t('settings.alertKinds')}</span>
        <div class="keys">
          {#each [['blocked', t('settings.alertBlocked')], ['error', t('settings.alertError')], ['done', t('settings.alertDone')]] as [kind, label] (kind)}
            {@const k = kind as AlertKind}
            <button class="chip" class:active={ui.alertKinds[k]} aria-pressed={ui.alertKinds[k]} onclick={() => (ui.alertKinds[k] = !ui.alertKinds[k])}>{label}</button>
          {/each}
        </div>
      </div>
    {/if}
    <div class="row">
      <span>{t('settings.agentHistory')}</span>
      <div class="seg" role="radiogroup" aria-label={t('settings.agentHistory')}>
        {#each [['off', t('settings.historyOff')], ['days', t('settings.historyDays')], ['all', t('settings.historyAll')]] as [mode, label] (mode)}
          <button role="radio" aria-checked={ui.agentHistory === mode} class:on={ui.agentHistory === mode} onclick={() => (ui.agentHistory = mode as AgentHistory)}>{label}</button>
        {/each}
      </div>
    </div>
    <p class="hint">{t('settings.agentHistoryDesc')}</p>
    <div class="row">
      <span>{historyCleared ? t('settings.historyCleared') : ''}</span>
      <button type="button" class="btn small" onclick={clearHistory}>{t('settings.clearHistory')}</button>
    </div>
  </div>

  <h2>{t('settings.security')}</h2>
  <div class="card group">
    {#if isQuickStart}
      <div class="row">
        <span class="sec-label"><ShieldCheck size={15} />{t('quickStart.title')}</span>
        <button
          type="button"
          class="btn accent small"
          onclick={() => {
            promoteDialog = true
          }}
        >
          <KeyRound size={14} />{t('quickStart.setup')}
        </button>
      </div>
      <p class="hint">{t('quickStart.banner')}</p>
    {/if}

    {#if mobile || quickUnlock !== null}
      <div class="row">
        <span>{quickTitle()}</span>
        <button
          type="button"
          class="switch"
          class:on={!!quickUnlock}
          role="switch"
          aria-checked={!!quickUnlock}
          disabled={!quickLoaded || quickUnlock === null || quickBusy}
          onclick={toggleQuick}
          aria-label={quickTitle()}
        ></button>
      </div>
      <p class="hint">{quickLoaded ? quickHint(quickUnlock !== null) : t('sync.loading')}</p>
      {#if quickError}<p class="hint err" role="alert">{quickError}</p>{/if}
    {/if}

    <div class="row">
      <span class="sec-label"><Lock size={15} />{t('pin.title')}</span>
      <button
        type="button"
        class="switch"
        class:on={!!pinOn}
        role="switch"
        aria-checked={!!pinOn}
        disabled={!quickLoaded || pinBusy}
        onclick={togglePin}
        aria-label={t('pin.title')}
      ></button>
    </div>
    <p class="hint">{t('pin.hint')}</p>
    {#if pinError && !pinDialog}<p class="hint err" role="alert">{pinError}</p>{/if}

    {#if mobile && !ios}
      <div class="row">
        <span>{t('settings.autoLock')}</span>
        <select class="input auto-lock" aria-label={t('settings.autoLock')} bind:value={ui.autoLock}>
          {#each autoLocks as m}<option value={m}>{m === 0 ? t('settings.autoLockNow') : m === 60 ? t('settings.autoLockHour') : t('settings.autoLockMin', { m })}</option>{/each}
          <option value={null}>{t('settings.autoLockNever')}</option>
        </select>
      </div>
      <p class="hint">{t('settings.autoLockHint')}</p>
    {/if}
  </div>

  <p class="muted note">{t('settings.device')}</p>

  <h2>{t('settings.about')}</h2>
  <div class="card about">
    <strong class="build">{t('settings.build', { version: __OMNIMEA_VERSION__, build: __OMNIMEA_BUILD__ })}</strong>
    <p class="muted">{t('settings.free')}</p>
    <div class="acts">
      <button type="button" class="btn" onclick={() => void openLink(repo)}>{t('settings.source')}</button>
      <button type="button" class="btn" onclick={() => void openLink(`${repo}/issues`)}>{t('settings.report')}</button>
      <button type="button" class="btn" onclick={showLicenses}>{t('settings.licenses')}</button>
    </div>
  </div>
</div>

{#if licenses}
  <Dialog title={t('settings.licenses')} onclose={closeLicenses} onsubmit={closeLicenses} submit={t('dialog.close')} width={860}>
    <!-- Focusable, so the keys scroll it. -->
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <pre class="licenses" tabindex="0">{licenses}</pre>
  </Dialog>
{/if}

{#if pinDialog}
  <Dialog
    title={t('pin.set')}
    onclose={() => (pinDialog = false)}
    onsubmit={savePin}
    error={pinError}
    busy={pinBusy}
    submit={t('pin.on')}
    width={400}
  >
    <label class="wide">
      {t('pin.field')}
      <input
        class="input mono pin-in"
        type="password"
        inputmode="numeric"
        pattern={'[0-9]{6,12}'}
        minlength="6"
        maxlength="12"
        autocomplete="off"
        bind:value={pinA}
        required
      />
    </label>
    <label class="wide">
      {t('pin.repeat')}
      <input
        class="input mono pin-in"
        type="password"
        inputmode="numeric"
        pattern={'[0-9]{6,12}'}
        minlength="6"
        maxlength="12"
        autocomplete="off"
        bind:value={pinB}
        required
      />
    </label>
  </Dialog>
{/if}

{#if promoteDialog}
  <PromoteDialog onclose={() => (promoteDialog = false)} ondone={() => (isQuickStart = false)} />
{/if}

<style>
  .narrow {
    max-width: 860px;
  }
  .group .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-3) var(--space-4);
    border-bottom: 1px solid var(--border);
  }
  .group .row:last-child {
    border-bottom: 0;
  }
  .sec-label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  h2 {
    margin: var(--space-5) 0 var(--space-3);
    font-size: var(--font-size-sm);
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-2);
  }
  .seg {
    display: flex;
    flex-wrap: wrap;
    padding: 2px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }
  .seg button {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 var(--space-3);
    border: 0;
    border-radius: 4px;
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
  }
  .seg button.on {
    background: var(--surface);
    color: var(--text);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.2);
  }
  .swatches {
    display: flex;
    gap: var(--space-2);
  }
  .swatch {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    border: 0;
    cursor: pointer;
  }
  .swatch.on {
    box-shadow:
      0 0 0 2px var(--surface),
      0 0 0 4px var(--text);
  }
  .row.top {
    align-items: flex-start;
  }
  .hint {
    margin: 0;
    padding: 0 var(--space-4) var(--space-3);
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
  .hint.err {
    color: var(--danger);
  }
  .font {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .note {
    margin-top: var(--space-4);
    font-size: var(--font-size-sm);
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
    max-width: 420px;
  }
  .keys .chip {
    border: 1px solid var(--border);
    background: transparent;
    color: var(--text-3);
    cursor: pointer;
  }
  .keys .chip.active {
    border-color: var(--accent);
    color: var(--text);
  }
  .about {
    display: grid;
    gap: var(--space-3);
    padding: var(--space-4);
  }
  .about p {
    margin: 0;
  }
  .about .acts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .licenses {
    max-height: 60vh;
    margin: 0;
    overflow: auto;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-family: var(--font-mono);
    font-size: 12px;
    line-height: 1.45;
    user-select: text;
  }
  .pin-in {
    letter-spacing: 0.3em;
  }
</style>
