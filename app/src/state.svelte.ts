// UI state of the mock-up. The address keeps it (#/hosts?theme=light&lang=en), so every screen
// can be linked and screenshotted.
import { schemes } from './design/schemes'
import { accents, type Accent, type Theme } from './design/tokens'

export type Screen = 'unlock' | 'create' | 'hosts' | 'inbox' | 'session' | 'files' | 'editor' | 'tunnels' | 'keys' | 'snippets' | 'known' | 'sync' | 'settings'
export const screens: Screen[] = ['unlock', 'create', 'hosts', 'inbox', 'session', 'files', 'editor', 'tunnels', 'keys', 'snippets', 'known', 'sync', 'settings']

/** The panel beside a session's terminal (its icon strip on the right). */
export type Side = '' | 'files' | 'search' | 'snippets' | 'history' | 'themes'

/** The first of the system's languages the interface speaks; English if none. */
export function systemLang(): 'ru' | 'en' {
  const langs = typeof navigator === 'undefined' ? [] : navigator.languages?.length ? navigator.languages : [navigator.language]
  for (const l of langs) {
    if (/^ru\b/i.test(l)) return 'ru'
    if (/^en\b/i.test(l)) return 'en'
  }
  return 'en'
}

export const ui = $state({
  screen: 'hosts' as Screen,
  theme: 'dark' as Theme,
  accent: 'amber' as Accent,
  lang: systemLang(),
  /** Bumped after every change to the records (the sidebar recounts). */
  changes: 0,
  /** The app theme as chosen: dark, light, or the system's (then `theme` follows it). */
  // "System" by default: the clean white theme on a light device, the dark one on a dark device.
  themeMode: 'system' as 'dark' | 'light' | 'white' | 'system',
  /** Terminal colour scheme of this device (a host or group can have its own). */
  termScheme: 'shellbridge',
  /** Terminal font size, px. */
  fontSize: 13,
  /** The interface's size (instead of pinch zoom, which is off): «auto» is «normal» on a phone,
   *  «compact» on a tablet and a computer. The terminal keeps `fontSize`. */
  uiSize: 'auto' as UiSize,
  /** Editor: spaces and tabs shown, the minimap on. */
  editorWhitespace: false,
  editorMinimap: false,
  palette: false,
  /** The host whose connection log is shown (ConnLog), or null. */
  connLog: null as { id: string; name: string } | null,
  /** Keys of the row above a phone keyboard, in this order (KeyRow.svelte has them all). */
  keyRow: ['esc', 'tab', 'enter', 'hints', 'ctrl', 'alt', 'left', 'up', 'down', 'right', 'paste', '|', '~', '/', '-'],
  /** The grey suggestion after the cursor, from this host's history and the snippets. */
  hints: true,
  /** Terminal output: "error", "warning", "ok"... coloured (termcolors.ts). */
  termColors: true,
  /** Several lines pasted where each would run at once: shown to check first (PasteAsk). */
  pasteAsk: true,
  /** File lists: sorted by this column (folders always first). */
  fileSort: { by: 'name' as FileSort, desc: false },
  /** Dot files in the file panes; shown unless turned off. */
  showHidden: true,
  /** Phones: lock after this many minutes in the background with no connection open; null: never. */
  autoLock: 5 as number | null,
  /** The sidebar slides in over the screen (phones, or from the icon rail). */
  drawer: false,
  /** Wide screens: the sidebar folded to a rail of icons. */
  rail: false,
  /** A short message at the bottom of the window (what became of a file another app sent). */
  notice: '',
  /** A vault file to open, handed over by another app. */
  unlockPath: null as string | null,
  /** Open the screen's create dialog on arrival (from the palette). */
  create: '' as '' | 'host' | 'tunnel',
  /** Local notifications when an AI agent transitions to blocked/done/error. */
  agentAlerts: true,
  /** What a wake-up sends the agent (the last one written in «Wake later»); empty: «Continue». */
  wakePrompt: '',
  /** Which of them: waiting for an answer, an error, finished (each can be turned off). */
  alertKinds: { blocked: true, error: true, done: true } as Record<AlertKind, boolean>,
  /** Agent chats kept on this device, encrypted with the vault: none, two weeks, or everything. */
  agentHistory: 'days' as AgentHistory,
  /** The files panel beside the terminal: on by default, except on phones. */
  side: (typeof matchMedia === 'undefined' || !matchMedia('(max-width: 720px)').matches ? 'files' : '') as Side,
})

// Quick unlock is offered only when the app starts: after a lock the password is asked again.
export const launch = { quickUnlock: true }

/** The choices of `ui.autoLock`, in minutes (0: as soon as the app goes to the background). */
export const autoLocks = [0, 1, 5, 15, 60]

export type FileSort = 'name' | 'date' | 'size' | 'type'
export type AlertKind = 'blocked' | 'error' | 'done'
export type UiSize = 'auto' | 'compact' | 'normal' | 'large'
/** How much each size scales the interface (13 px text at «compact»). */
export const sizeZoom: Record<Exclude<UiSize, 'auto'>, number> = { compact: 1, normal: 1.15, large: 1.3 }
/** «Auto» on this device: a phone (a small touch screen) gets «normal», the rest «compact». */
export function autoSize(): 'compact' | 'normal' {
  if (typeof matchMedia === 'undefined' || typeof screen === 'undefined') return 'compact'
  const phone = Math.min(screen.width, screen.height) < 600 && matchMedia('(pointer: coarse)').matches
  return phone ? 'normal' : 'compact'
}
export const uiZoom = () => sizeZoom[ui.uiSize === 'auto' ? autoSize() : ui.uiSize]
/** A screen position (an event's clientX, getBoundingClientRect, innerWidth) as a CSS length on the
 *  scaled page: the page's zoom multiplies every length set in CSS. */
export const cssPx = (screenPx: number) => `${screenPx / uiZoom()}px`
export type AgentHistory = 'off' | 'days' | 'all'

// Look and language are this device's choice, and needed before any vault is open.
const PREFS = 'shellbridge.prefs'

export function loadPrefs() {
  try {
    const p = JSON.parse(localStorage.getItem(PREFS) ?? '{}')
    // Checked one by one: an old or edited entry must not break the window.
    if (['dark', 'light', 'white'].includes(p.theme)) ui.theme = p.theme
    if (['dark', 'light', 'white', 'system'].includes(p.themeMode)) ui.themeMode = p.themeMode
    if (typeof p.termScheme === 'string' && p.termScheme in schemes) ui.termScheme = p.termScheme
    if (accents.includes(p.accent)) ui.accent = p.accent
    if (p.lang === 'ru' || p.lang === 'en') ui.lang = p.lang
    if (Number.isInteger(p.fontSize) && p.fontSize >= 10 && p.fontSize <= 20) ui.fontSize = p.fontSize
    if (['auto', 'compact', 'normal', 'large'].includes(p.uiSize)) ui.uiSize = p.uiSize
    if (typeof p.editorWhitespace === 'boolean') ui.editorWhitespace = p.editorWhitespace
    if (typeof p.editorMinimap === 'boolean') ui.editorMinimap = p.editorMinimap
    if (Array.isArray(p.keyRow) && p.keyRow.every((k: unknown) => typeof k === 'string')) ui.keyRow = p.keyRow
    // Rows saved before the hints key existed get it once (it can be taken out in Settings).
    if (!p.keyRowHints && !ui.keyRow.includes('hints')) ui.keyRow = [...ui.keyRow.slice(0, 2), 'hints', ...ui.keyRow.slice(2)]
    // …and the Enter key (the row's order comes from KeyRow's list).
    if (!p.keyRowEnter && !ui.keyRow.includes('enter')) ui.keyRow = [...ui.keyRow, 'enter']
    if (p.autoLock === null || autoLocks.includes(p.autoLock)) ui.autoLock = p.autoLock
    if (typeof p.hints === 'boolean') ui.hints = p.hints
    if (typeof p.termColors === 'boolean') ui.termColors = p.termColors
    if (typeof p.pasteAsk === 'boolean') ui.pasteAsk = p.pasteAsk
    if (['name', 'date', 'size', 'type'].includes(p.fileSort?.by)) ui.fileSort = { by: p.fileSort.by, desc: !!p.fileSort.desc }
    if (typeof p.rail === 'boolean') ui.rail = p.rail
    if (typeof p.showHidden === 'boolean') ui.showHidden = p.showHidden
    if (typeof p.agentAlerts === 'boolean') ui.agentAlerts = p.agentAlerts
    for (const k of ['blocked', 'error', 'done'] as const) if (typeof p.alertKinds?.[k] === 'boolean') ui.alertKinds[k] = p.alertKinds[k]
    if (['off', 'days', 'all'].includes(p.agentHistory)) ui.agentHistory = p.agentHistory
    if (typeof p.wakePrompt === 'string') ui.wakePrompt = p.wakePrompt.slice(0, 4000)
  } catch {
    // No storage (private window, tests): defaults.
  }
}

export function savePrefs() {
  try {
    localStorage.setItem(PREFS, JSON.stringify({
        theme: ui.theme,
        themeMode: ui.themeMode,
        termScheme: ui.termScheme,
        accent: ui.accent,
        // Kept only when it differs from the system's: until then the interface follows the system.
        lang: ui.lang === systemLang() ? undefined : ui.lang,
        fontSize: ui.fontSize,
        uiSize: ui.uiSize,
        editorWhitespace: ui.editorWhitespace,
        editorMinimap: ui.editorMinimap,
        keyRow: ui.keyRow,
        keyRowHints: true,
        keyRowEnter: true,
        autoLock: ui.autoLock,
        hints: ui.hints,
        termColors: ui.termColors,
        pasteAsk: ui.pasteAsk,
        fileSort: ui.fileSort,
        rail: ui.rail,
        showHidden: ui.showHidden,
        agentAlerts: ui.agentAlerts,
        alertKinds: ui.alertKinds,
        agentHistory: ui.agentHistory,
        wakePrompt: ui.wakePrompt || undefined,
      }))
  } catch {
    // As above: the choice just lasts until the window closes.
  }
}

export function readLocation() {
  const [path, query = ''] = location.hash.replace(/^#\/?/, '').split('?')
  if (screens.includes(path as Screen)) ui.screen = path as Screen
  const q = new URLSearchParams(query)
  if (['light', 'dark', 'white'].includes(q.get('theme') ?? '')) ui.theme = ui.themeMode = q.get('theme') as Theme
  if (q.get('lang') === 'en' || q.get('lang') === 'ru') ui.lang = q.get('lang') as 'ru' | 'en'
  if (q.get('accent')) ui.accent = q.get('accent') as Accent
  ui.palette = q.get('palette') === '1'
}

export function writeLocation() {
  const q = new URLSearchParams()
  if (ui.theme !== 'dark') q.set('theme', ui.theme)
  if (ui.lang !== systemLang()) q.set('lang', ui.lang)
  if (ui.accent !== 'amber') q.set('accent', ui.accent)
  const hash = `#/${ui.screen}${q.size ? '?' + q : ''}`
  if (location.hash !== hash) history.replaceState(null, '', hash)
}

// ---- Android / Hardware Back Navigation Stack ----
// Tracks visited screens so consecutive Back gestures return screen-by-screen down to `hosts`,
// closing overlays/dialogs first, and only exit the app once back on `hosts` or `unlock`.
const navStack: Screen[] = ['hosts']
let poppingBack = false
const backHandlers: Array<() => boolean> = []

export function registerBackHandler(fn: () => boolean): () => void {
  backHandlers.push(fn)
  return () => {
    const idx = backHandlers.lastIndexOf(fn)
    if (idx >= 0) backHandlers.splice(idx, 1)
  }
}

export function recordNavigation(next: Screen) {
  if (poppingBack) {
    poppingBack = false
    return
  }
  if (next === 'unlock') return
  if (next === 'hosts') {
    navStack.length = 0
    navStack.push('hosts')
    return
  }
  // Keep navStack strictly loop-free: returning to a screen already in the stack unwinds to it
  // (e.g. Hosts -> Session -> Inbox -> Session unwinds to [Hosts, Session], NEVER ping-ponging back to Inbox!).
  const existing = navStack.indexOf(next)
  if (existing >= 0) {
    navStack.length = existing + 1
    return
  }
  navStack.push(next)
  if (navStack.length > 24) navStack.splice(1, navStack.length - 24)
}

export function handleHardwareBack(): 'handled' | 'exit' {
  // 1. Close global overlays first
  if (ui.palette) {
    ui.palette = false
    return 'handled'
  }
  if (ui.drawer) {
    ui.drawer = false
    return 'handled'
  }
  if (ui.screen === 'session' && ui.side) {
    ui.side = ''
    return 'handled'
  }
  // 2. Close any screen-local overlay (ArtifactViewer, Files drawer, ModelPicker, UsageRings, Dialog)
  for (let i = backHandlers.length - 1; i >= 0; i--) {
    if (backHandlers[i]()) return 'handled'
  }
  // 3. Close any open modal dialog cleanly via Escape
  if (typeof document !== 'undefined' && document.querySelector('[role="dialog"]')) {
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    return 'handled'
  }
  // 4. Create screen -> back to Unlock
  if (ui.screen === 'create') {
    poppingBack = true
    ui.screen = 'unlock'
    return 'handled'
  }
  // 5. Pop screen navigation stack step-by-step back to Hosts
  if (ui.screen !== 'hosts' && ui.screen !== 'unlock') {
    while (navStack.length > 0 && navStack[navStack.length - 1] === ui.screen) {
      navStack.pop()
    }
    const prev = navStack[navStack.length - 1] ?? 'hosts'
    poppingBack = true
    ui.screen = prev
    return 'handled'
  }
  // 6. Already at root (`hosts` or `unlock`) -> let Android close the app
  return 'exit'
}
