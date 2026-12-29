<!-- A session's appearance: its terminal scheme (the whole window takes it while the tab is in
     front), the font size; the scheme can be kept for the host or made this device's default. -->
<script lang="ts">
  import { Minus, Plus } from '@lucide/svelte'
  import { api, errorText } from '../api'
  import { schemes } from '../design/schemes'
  import { t } from '../i18n'
  import { LOCAL, saveHostView, schemeOf, sessions, setTabScheme, type Tab } from '../sessions.svelte'
  import { ui } from '../state.svelte'
  import SchemePicker from './SchemePicker.svelte'

  let { tab }: { tab: Tab } = $props()
  let note = $state('')
  const current = $derived(schemeOf(tab.key))
  const name = $derived(schemes[current]?.name ?? current)

  async function forHost() {
    note = ''
    try {
      await api.setHostTheme(tab.host.id, current)
      // Every open tab of this host takes it (theirs is now the host's own).
      for (const x of sessions.tabs) if (x.host.id === tab.host.id) x.host = { ...x.host, theme: current, own_theme: current }
      saveHostView(tab.host.id, { scheme: current, schemeBase: current })
      // In the window's notice: the panel may redraw as the host changes, losing its own line.
      ui.notice = t('theme.keptForHost', { host: tab.host.name, scheme: name })
    } catch (e) {
      note = errorText(e)
    }
  }
  function asDefault() {
    ui.termScheme = current
    ui.notice = t('theme.keptDefault', { scheme: name })
  }
</script>

<aside class="side-panel" aria-label={t('theme.title')}>
  <h3>{t('theme.title')}</h3>
  <div class="row">
    <span>{t('settings.font')}</span>
    <span class="font">
      <button class="btn ghost icon" onclick={() => (ui.fontSize = Math.max(10, ui.fontSize - 1))} disabled={ui.fontSize <= 10} aria-label={t('settings.smaller')}><Minus size={14} /></button>
      <span class="mono">{ui.fontSize}</span>
      <button class="btn ghost icon" onclick={() => (ui.fontSize = Math.min(20, ui.fontSize + 1))} disabled={ui.fontSize >= 20} aria-label={t('settings.bigger')}><Plus size={14} /></button>
    </span>
  </div>
  <p class="muted hint">{t('theme.thisTab')}</p>
  <SchemePicker bind:value={() => current, (v) => setTabScheme(tab.key, v)} label={t('theme.schemes')} />
  <div class="keep">
    {#if tab.host.id !== LOCAL}<button class="btn" onclick={forHost} disabled={tab.host.own_theme === current}>{t('theme.forHost', { host: tab.host.name })}</button>{/if}
    <button class="btn ghost" onclick={asDefault} disabled={ui.termScheme === current}>{t('theme.asDefault')}</button>
  </div>
  {#if note}<p class="muted hint" role="status">{note}</p>{/if}
</aside>

<style>
  h3 {
    margin: 0;
    font-size: var(--font-size-md);
    font-weight: 600;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
  .font {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .font .btn {
    width: 28px;
    height: 28px;
  }
  .hint {
    margin: 0;
    font-size: var(--font-size-xs);
  }
  .keep {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .keep .btn {
    justify-content: center;
  }
</style>
