<script lang="ts">
  import { X } from '@lucide/svelte'
  import MockBar from './components/MockBar.svelte'
  import Palette from './components/Palette.svelte'
  import Sidebar from './components/Sidebar.svelte'
  import Tabs from './components/Tabs.svelte'
  import ConfirmDialog from './components/ConfirmDialog.svelte'
  import ConnLog from './components/ConnLog.svelte'
  import PasteAsk from './components/PasteAsk.svelte'
  import ContextMenu from './components/ContextMenu.svelte'
  import { ctx, onClickCapture, onContextMenu, onContextMenuCapture, onPointerOver, onTouchEnd, onTouchMove, onTouchStart } from './ctxmenu.svelte'
  import EncodingDialog from './components/EncodingDialog.svelte'
  import SnippetRun from './components/SnippetRun.svelte'
  import TrustPrompt from './components/TrustPrompt.svelte'
  import { applyScheme, applyTheme } from './design/tokens'
  import { schemes } from './design/schemes'
  import Create from './screens/Create.svelte'
  import Editor from './screens/Editor.svelte'
  import Files from './screens/Files.svelte'
  import Hosts from './screens/Hosts.svelte'
  import Inbox from './screens/Inbox.svelte'
  import Keys from './screens/Keys.svelte'
  import Known from './screens/Known.svelte'
  import Snippets from './screens/Snippets.svelte'
  import Session from './screens/Session.svelte'
  import Settings from './screens/Settings.svelte'
  import Sync from './screens/Sync.svelte'
  import Tunnels from './screens/Tunnels.svelte'
  import Unlock from './screens/Unlock.svelte'
  import { handleHardwareBack, loadPrefs, readLocation, recordNavigation, savePrefs, ui, uiZoom, writeLocation } from './state.svelte'
  import { confirm, question } from './confirm.svelte'
  import { askEncoding, panes, unsaved } from './files.svelte'
  import { followPace } from './pace.svelte'
  import { running } from './snippets.svelte'
  import { trust } from './trust.svelte'
  import { colorsFor, disconnectedByCore, LOCAL, lockedByCore, openAgentTarget, pasteAsk, saveWaitingChats, schemeOf, sessions, sweepDrafts } from './sessions.svelte'
  import { agentHistoryChanged, applyAgentHistory, flushAgentStore, loadAgentStore } from './agent/vaultstore'
  import { untrack } from 'svelte'
  import { api, errorText, inTauri, mobile } from './api'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { t } from './i18n'

  loadPrefs()
  readLocation()
  applyTheme(ui.theme, ui.accent)
  $effect(savePrefs)
  // The interface's size: the whole page scaled (pinch zoom is off); the terminal undoes it
  // (Terminal.svelte), it has its own font size.
  //   The page's zoom multiplies viewport units too: --app-w and --app-h (app.css) undo it.
  $effect(() => {
    const z = uiZoom()
    const root = document.documentElement
    root.style.zoom = z === 1 ? '' : String(z)
    root.style.setProperty('--ui-zoom', String(z))
  })
  // "System": follow the OS light/dark setting, also when it changes.
  $effect(() => {
    if (ui.themeMode !== 'system') return void (ui.theme = ui.themeMode)
    const q = matchMedia('(prefers-color-scheme: dark)')
    const follow = () => (ui.theme = q.matches ? 'dark' : 'white')
    follow()
    q.addEventListener('change', follow)
    return () => q.removeEventListener('change', follow)
  })
  // A locked vault (always so when the app starts) opens on the open screen, whatever the address.
  api.status().then((s) => {
    if (!s.open && ui.screen !== 'create') ui.screen = 'unlock'
  })
  // Closing the window asks first about unsaved edits, as locking and closing a tab do.
  if (inTauri)
    getCurrentWindow().onCloseRequested(async (e) => {
      const u = unsaved()
      if (u.length && !(await confirm(t('quit.unsavedTitle'), t('lock.unsaved', { files: u.join(', ') }), t('quit')))) return e.preventDefault()
      saveWaitingChats()
      await flushAgentStore()
    })
  // Going to a screen closes the menu it was picked from.
  $effect(() => {
    recordNavigation(ui.screen)
    ui.drawer = false
  })
  // Bridge for Android hardware Back gesture (MainActivity.kt calls window.__omnimeaBack()).
  ;(globalThis as { __omnimeaBack?: () => 'handled' | 'exit' }).__omnimeaBack = handleHardwareBack
  ;(globalThis as { __omnimeaOpenAgent?: (hostId: string, paneId: string) => void }).__omnimeaOpenAgent = (h, p) => { if (!openAgentTarget(h, p)) ui.screen = 'inbox' }
  $effect(() => void api.setAutoLock(ui.autoLock))
  $effect(followPace)
  // The phone's notification counts what the user sees open here.
  $effect(() => {
    const open = sessions.tabs.filter((x) => !x.draft && x.state !== 'closed')
    const chats = open.filter((x) => x.acpId !== undefined).length
    // A session's own panel goes with it; the Files tab's sides are below zero.
    const files = Object.entries(panes).filter(([k, p]) => Number(k) < 0 && p.conn !== undefined).length
    if (mobile) void api.setShown(chats, open.length - chats, files).catch(() => {})
  })
  // A vault file another app handed over ("Open with", "Share"): merged, kept, or opened.
  async function takeReceived() {
    const r = await api.received().catch((e) => void (ui.notice = errorText(e)))
    if (!r) return
    if (r.path === null) ui.notice = t('received.merged')
    else if ((await api.status()).open) ui.notice = t('received.saved')
    else {
      ui.unlockPath = r.path
      ui.screen = 'unlock'
    }
  }
  takeReceived()
  api.onReceived(takeReceived)
  $effect(() => {
    if (!ui.notice) return
    const hide = setTimeout(() => (ui.notice = ''), 8000)
    return () => clearTimeout(hide)
  })
  api.onLocked(lockedByCore)
  api.onDisconnected(disconnectedByCore)
  // A session tab colours the whole window with its terminal's scheme; elsewhere the app theme.
  $effect(() => {
    const key = ui.screen === 'session' ? sessions.active : 0
    const id = key ? schemeOf(key) : ''
    void ui.termScheme
    void sessions.tabs.find((x) => x.key === key)?.scheme
    if (id && schemes[id]?.colors) applyScheme(colorsFor(key), ui.accent)
    else applyTheme(ui.theme, ui.accent)
    // The title bar follows (Windows keeps it dark otherwise); phones have none.
    const theme = document.documentElement.dataset.theme
    if (theme === 'dark' || theme === 'light' || theme === 'white') api.setWindowTheme(theme === 'dark' ? 'dark' : 'light').catch(() => {})
  })
  // The open vault's agent chats (encrypted on this device) are read once it is open.
  $effect(() => {
    if (ui.screen === 'unlock' || ui.screen === 'create') return
    untrack(() => {
      api.hosts().then((hs) => loadAgentStore(new Set([LOCAL, ...hs.map((h) => h.id)]))).catch(() => {})
    })
  })
  // How much of them is kept (Settings); a change applies to the file at once.
  let historyMode = ui.agentHistory
  $effect(() => {
    applyAgentHistory()
    if (ui.agentHistory !== historyMode) {
      historyMode = ui.agentHistory
      untrack(agentHistoryChanged)
    }
  })
  // A host's new-connection menu left with nothing chosen goes (no tab was made for it).
  $effect(() => {
    void [sessions.active, ui.screen]
    untrack(sweepDrafts)
  })
  $effect(() => {
    void [ui.screen, ui.theme, ui.lang, ui.accent]
    writeLocation()
    document.documentElement.lang = ui.lang
  })

  function onkey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.code === 'KeyK') {
      e.preventDefault()
      ui.palette = !ui.palette
    } else if (e.key === 'Escape') {
      ui.palette = false
    }
  }
  // The right button and a long press, the whole window (ctxmenu.svelte.ts).
  $effect(() => {
    const on: Array<[string, EventListener, AddEventListenerOptions]> = [
      ['contextmenu', onContextMenuCapture, { capture: true }],
      ['contextmenu', onContextMenu as EventListener, {}],
      ['touchstart', onTouchStart as EventListener, { passive: true, capture: true }],
      ['touchmove', onTouchMove as EventListener, { passive: true, capture: true }],
      ['touchend', onTouchEnd as EventListener, { passive: false, capture: true }],
      ['touchcancel', onTouchEnd as EventListener, { passive: false, capture: true }],
      ['click', onClickCapture as EventListener, { capture: true }],
      ['pointerover', onPointerOver as EventListener, { passive: true }],
    ]
    for (const [name, f, o] of on) window.addEventListener(name, f, o)
    return () => {
      for (const [name, f, o] of on) window.removeEventListener(name, f, o)
    }
  })
  const screens = { hosts: Hosts, inbox: Inbox, session: Session, files: Files, editor: Editor, tunnels: Tunnels, keys: Keys, snippets: Snippets, known: Known, sync: Sync, settings: Settings }
</script>

<svelte:window onkeydown={onkey} onhashchange={readLocation} />

<div class="window" class:drawer={ui.drawer} class:rail={ui.rail}>
  {#if ui.screen === 'unlock'}
    <Unlock />
  {:else if ui.screen === 'create'}
    <Create />
  {:else}
    {@const Screen = screens[ui.screen]}
    <Sidebar />
    {#if ui.drawer}<button class="scrim" aria-label={t('nav.closeMenu')} onclick={() => (ui.drawer = false)}></button>{/if}
    <main>
      <Tabs />
      <div class="content">
        {#key ui.screen}<Screen />{/key}
      </div>
    </main>
  {/if}
</div>
{#if ui.palette}<Palette />{/if}
{#if trust.ask}<TrustPrompt ask={trust.ask} />{/if}
{#if ui.connLog}<ConnLog id={ui.connLog.id} name={ui.connLog.name} />{/if}
{#if pasteAsk.key >= 0}<PasteAsk />{/if}
{#if ctx.menu}<ContextMenu x={ctx.menu.x} y={ctx.menu.y} items={ctx.menu.items} label={t('ctx.menu')} onclose={() => (ctx.menu = null)} />{/if}
{#if ctx.hint}<div class="link-hint" aria-hidden="true">{ctx.hint}</div>{/if}
{#if ui.notice}
  <div class="notice" role="status">
    <span>{ui.notice}</span>
    <button class="btn ghost icon" onclick={() => (ui.notice = '')} aria-label={t('dialog.close')}><X size={15} /></button>
  </div>
{/if}
{#if running.snippet}<SnippetRun snippet={running.snippet} />{/if}
{#if askEncoding.file}<EncodingDialog file={askEncoding.file} />{/if}
{#if question.ask}<ConfirmDialog ask={question.ask} />{/if}
{#if !inTauri}<MockBar />{/if}

<style>
  /* The address under the pointer, as a browser shows it (ctxmenu.svelte.ts). */
  .link-hint {
    position: fixed;
    left: 8px;
    bottom: 8px;
    z-index: 60;
    max-width: min(70vw, 720px);
    padding: 3px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm, 6px);
    background: var(--elevated);
    color: var(--text-2);
    font-size: var(--font-size-xs);
    font-family: var(--font-mono);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    pointer-events: none;
    box-shadow: var(--shadow);
  }
  .notice {
    position: fixed;
    left: 50%;
    bottom: var(--space-5);
    transform: translateX(-50%);
    z-index: 50;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    max-width: calc(var(--app-w, 100vw) - 2 * var(--space-4));
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-2);
    box-shadow: var(--shadow-lg, 0 8px 24px rgb(0 0 0 / 30%));
  }
  .window {
    height: 100%;
    display: flex;
  }
  main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .content {
    flex: 1;
    min-height: 0;
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    border: 0;
    background: rgb(0 0 0 / 0.5);
  }
</style>
