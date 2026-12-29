// Open terminal tabs. A tab keeps its xterm and its connection for as long as it exists, so
// switching tabs or screens loses nothing; the session screen only shows the active one.
import { forgetDraftSecrets } from './drafts'
import { FitAddon } from '@xterm/addon-fit'
import { SearchAddon } from '@xterm/addon-search'
import { WebLinksAddon } from '@xterm/addon-web-links'
import { copiedSelection, pathLinksAt, wrappedLinksAt } from './termlinks'
import { type IMarker, Terminal } from '@xterm/xterm'
import {
  api, errorCode, errorText, mobile, windows,
  type AcpAgentInfo, type AcpCommand, type AcpEffort, type AcpFeatures, type AcpGoal, type AcpImage, type AcpOpen, type AcpOption, type AcpEvent, type AcpPermissionOption, type AcpQuestionItem, type AcpSavedSession, type AgentKind, type RunningAcp,
  type AgentState, type HostView, type ModelOption, type PlanEntry, type TermEvent, type TmuxPane,
} from './api'
import { findPaths, type ChatMessage, type ToolBlock } from './agent/parser'
import { acpDraftKey, chatOpen, keepChatOpen, rememberedMode, risky, writeDraft } from './agent/acpopen'
import { checkpointMessages, clearAcpHistory, loadAcpEntry, loadAcpHistory, mergeAcpReplay, saveAcpHistory, type AcpCheckpoint } from './agent/history'
import { keepContext, keepLimits, keptContext } from './agent/limits.svelte'
import { agentStore, flushAgentStore, wipeAgentStore } from './agent/vaultstore'
import { dropAllAttachments } from './agent/attachments.svelte'
import { confirm } from './confirm.svelte'
import { minimumContrast, schemes, schemeColors } from './design/schemes'
import { dropAllFiles, dropPane, panes, remoteFor, unsaved } from './files.svelte'
import { openLink, openTerminalPath } from './remotefile.svelte'
import { Colorizer } from './termcolors'
import { watchSteps } from './connlog'
import { historyFiles, parseHistory } from './shellhistory'
import { acceptGhost, historyKept, newHints, onKey, openList, pick, renderGhost, setCwd, track, type Hints, type Item } from './hints.svelte'
import { markSeen } from './seen.svelte'
import { t } from './i18n'
import { autoSize, launch, sizeZoom, ui, uiZoom } from './state.svelte'
import { trusting } from './trust.svelte'

export interface Tab {
  key: number
  host: HostView
  state: 'connecting' | 'open' | 'closed'
  /** The server's key differs from the one on record: the header explains and links to Known hosts. */
  keyChanged: boolean
  /** Why the last connection attempt failed (shown where the terminal is not visible). */
  failure?: string
  /** While connecting: the step it is at, in words (from the connection log). */
  stage?: string
  /** The host's ACP agents and saved sessions are being listed. */
  acpChecking?: boolean
  /** When the host's sessions were last listed (ms). */
  refreshedAt?: number
  cols: number
  rows: number
  /** Typed into the shell once connected ("Open in terminal" of a server's folder). */
  then?: string
  /** This tab's own scheme, picked in its appearance panel (until the tab closes). */
  scheme?: string
  /** A pane inside that tab (not in the tab strip). */
  parent?: number
  /** How a tab with panes lays them out. */
  layout?: Layout
  /** The pane's colour (an index of the host colours), to tell panes apart. */
  color?: number
  /** Active view mode: standard xterm CLI or native AI Agent Chat over tmux. */
  view?: 'cli' | 'chat'
  /** Active tmux pane bound to this tab's Agent Chat. */
  tmuxPane?: TmuxPane
  /** Discovered tmux panes on this host. */
  tmuxPanes?: TmuxPane[]
  /** Whether initial auto-discovery has run for this connection. */
  tmuxChecked?: boolean
  /** Dedicated ACP session ID when this tab hosts a direct JSON-RPC ACP session. */
  acpId?: number
  /** Backing SSH tab key for an ACP tab (used for SFTP/Editor/Git Diff/Checkpoints without opening a second SSH login). */
  sshParentKey?: number
  /** When true, show the unified Session Choice Screen (ACP -> tmux -> Standard Terminal CLI). */
  choosingSession?: boolean
  /** True while connecting and automatically restoring the last saved ACP/tmux session. */
  restoringSession?: boolean
  /** Discovered ACP-capable agents on this host. */
  acpAgents?: AcpAgentInfo[]
  /** Discovered server-side resumable ACP sessions (`session/list`). */
  acpSavedSessions?: AcpSavedSession[]
  /** ACP agents running on the host (`acpRunning`), this device's and others'. */
  acpRunning?: RunningAcp[]
  /** Connected at least once: the next connection is a reconnect, which keeps what the tab shows. */
  wasOpen?: boolean
  /** The CLI should go into `tmuxPane` as soon as the connection is up (asked while it was down). */
  attachOnOpen?: boolean
  /** One more connection to a host already open: starts on the session choice, not the saved view. */
  fresh?: boolean
  /** The new-connection menu of a host: not in the tab strip until something is chosen in it (the
   *  connection behind it lists the host's sessions). Dropped when left with nothing chosen; kept,
   *  hidden, while an ACP session started from it runs over its connection. */
  draft?: boolean
}

export type Layout = 'cols' | 'rows' | 'grid'
/** Panes in one tab, at most. */
export const MAX_PANES = 4

/** `active`: the tab in front (never a pane); `focus`: the pane typed into (the tab itself or one of its panes). */
export const sessions = $state({ tabs: [] as Tab[], active: 0, focus: 0 })

/** A tab and its panes, in order. */
export const panesOf = (key: number) => sessions.tabs.filter((x) => x.key === key || x.parent === key)
/** The pane in focus in the tab in front (the tab itself when it has none). */
export const focused = () => panesOf(sessions.active).find((x) => x.key === sessions.focus) ?? sessions.tabs.find((x) => x.key === sessions.active)

// xterm objects and the input queue: not reactive.
interface Live {
  term: Terminal
  fit: FitAddon
  search: SearchAddon
  el: HTMLDivElement
  id?: number
  queue: string
  writing: boolean
  /** The connection attempt under way (a second «Reconnect» waits for it). */
  connecting?: Promise<void>
  /** A pending automatic reconnect. */
  retry?: ReturnType<typeof setTimeout>
  hints: Hints
  /** Words like "error" and "warning" coloured in the output (termcolors.ts). */
  colors: Colorizer
  /** The shell's history file being read, once per tab (`loadShellHistory`). */
  shellRead?: Promise<void>
  /** This terminal was sent into `tab.tmuxPane` (tmux attach); false again when the connection ends. */
  inTmux?: boolean
  /** In tmux when the connection was lost: the reconnect goes back in. */
  wasInTmux?: boolean
  /** The tmux pane was scrolled back (copy mode): typing leaves it first, then goes on. */
  scrolled?: boolean
  /** Leaving copy mode, awaited before the next write. */
  hold?: Promise<unknown>
  /** Wheel/swipe rows not yet sent to tmux (they pile up while one scroll is on its way). */
  pendingScroll?: number
  /** The scroll on its way (each is its own SSH command): at most one at a time. */
  scrollChain?: Promise<unknown>
  /** Part of a wheel row not scrolled yet (a touchpad gives fractions). */
  wheelRest?: number
  /** When the host's output last came (`pacedPaste` waits for it to settle). */
  lastOutput?: number
}

/** Pauses (seconds) before each automatic reconnect after a lost connection. */
const RETRIES = [1, 3, 10, 30, 60]
const live = new Map<number, Live>()
let lastKey = 0

const tab = (key: number) => sessions.tabs.find((x) => x.key === key)

/** The id of this computer's own shell in place of a host (history is kept under it too). */
export const LOCAL = 'local'

/** A tab for a shell on this computer: a host with nothing to connect to. */
export const localHost = (): HostView => ({
  id: LOCAL, name: t('local.name'), address: '', port: 0, user: null, group: null, tags: [], notes: '', color: 0,
  os: null, prod: false, jump: [], key: null, has_password: false, own_user: null, own_key: null, identity: null,
  theme: null, own_theme: null,
})

function shQuote(s: string): string {
  return `'${s.replace(/'/g, `'\''`)}'`
}

/** A herdr-core (`hc`) terminal listed next to tmux panes (pane id `hc:<address>`). */
export const isHerdrPane = (pane: TmuxPane) => pane.pane_id.startsWith('hc:')

/** Where a pane lives, for lists: `session:window.pane` in tmux, `hc · name` in herdr-core. */
export function paneTarget(pane: TmuxPane): string {
  return isHerdrPane(pane) ? `hc · ${pane.session_name}` : `${pane.session_name}:${pane.window_index}.${pane.pane_index}`
}

export function tmuxAttachCmd(pane: TmuxPane): string {
  if (isHerdrPane(pane)) return `hc attach ${shQuote(pane.pane_id.slice(3))}\n`
  const go = `attach-session -t ${shQuote(pane.session_name)} \\; select-window -t ${pane.window_index} \\; select-pane -t ${shQuote(pane.pane_id)}`
  // This terminal draws 24-bit colours and links; tmux passes them on only when told so (without it
  // an agent's colours came as the nearest of 256, its links as plain text). tmux before 3.2 knows
  // no -T: attached plainly then.
  return `tmux -T RGB,hyperlinks ${go} 2>/dev/null || tmux ${go}\n`
}

const HOST_VIEW_KEY = 'omnimea.hostView.v1'

export interface HostViewPref {
  /** Programs on the host may write the clipboard (OSC 52), as the user allowed. */
  osc52?: boolean
  mode?: 'acp' | 'tmux' | 'cli'
  view?: 'cli' | 'chat'
  /** The agent chat (beta) was chosen on purpose: only then is a host reopened in the chat or ACP.
   *  The agent's own TUI in the CLI is the default (2026-12-11). */
  chatBeta?: boolean
  sessionName?: string
  paneId?: string
  acpAgent?: AgentKind
  acpLabel?: string
  acpCwd?: string
  acpSessionId?: string
  acpTitle?: string
  scheme?: string
  schemeBase?: string | null
}

function readHostView(hostId: string): HostViewPref | null {
  try {
    const map = JSON.parse(agentStore.getItem(HOST_VIEW_KEY) ?? '{}') as Record<string, HostViewPref>
    return map[hostId] ?? null
  } catch {
    return null
  }
}

export function saveHostView(hostId: string, patch: Partial<HostViewPref>) {
  if (!hostId || hostId === LOCAL) return
  try {
    const map = JSON.parse(agentStore.getItem(HOST_VIEW_KEY) ?? '{}') as Record<string, HostViewPref>
    const prev = map[hostId] ?? {}
    map[hostId] = { ...prev, ...patch }
    agentStore.setItem(HOST_VIEW_KEY, JSON.stringify(map))
  } catch {
    // ignore storage quota errors
  }
}

/**
 * The agent chat read off a tmux screen (the transcript parser) is off since 2026-12-11: its reading
 * kept going wrong, and agents speak ACP. A tmux session opens in its own TUI; the chat is ACP only.
 * Its code stays behind this flag (its tests turn it on) until it is deleted for good.
 */
export const PARSER_CHAT = (() => {
  try {
    return localStorage.getItem('omnimea.parserChat') === '1'
  } catch {
    return false
  }
})()

/** Whether a saved host view reopens in the parsed chat (beta) rather than in the agent's TUI. */
const prefersChat = (pref: HostViewPref | null) => PARSER_CHAT && pref?.view === 'chat' && pref.chatBeta === true
/** Whether a saved ACP session is reopened (ACP is the chat now; with the parsed chat, only if chosen). */
const reopensAcp = (pref: HostViewPref | null) => pref?.mode === 'acp' && (!PARSER_CHAT || pref.chatBeta === true)

function resolvedMode(pref: HostViewPref | null): 'acp' | 'tmux' | 'cli' | undefined {
  if (!pref) return undefined
  if (pref.mode === 'acp' || pref.mode === 'tmux' || pref.mode === 'cli') return pref.mode
  if (pref.view === 'chat' && (pref.paneId || pref.sessionName)) return 'tmux'
  if (pref.view === 'cli') return 'cli'
  return undefined
}

function savedSchemeFor(host: HostView): string | undefined {
  if (host.id === LOCAL) return undefined
  const pref = readHostView(host.id)
  if (!pref?.scheme || !(pref.scheme in schemes)) return undefined
  if (pref.schemeBase !== undefined && pref.schemeBase !== (host.own_theme ?? null)) return undefined
  return pref.scheme
}

export function openSession(host: HostView, then?: string, forceNew = false) {
  // 1. Active session retention with ACP priority: if this host ALREADY has a live session open,
  //    return to it instead of spawning duplicate tabs (active ACP ALWAYS takes priority!).
  if (!then && !forceNew && host.id !== LOCAL) {
    const liveAcp = acpSessions.find((a) => a.hostId === host.id && !a.closed)
    if (liveAcp) {
      const acpTab = tab(liveAcp.tabKey)
      if (acpTab) {
        acpTab.choosingSession = false
        acpTab.view = 'chat'
        sessions.active = acpTab.key
        sessions.focus = acpTab.key
        ui.screen = 'session'
        return acpTab.key
      }
    }
    const existing = sessions.tabs.find((x) => x.host.id === host.id && x.parent === undefined && x.acpId === undefined && x.state !== 'closed' && !x.draft)
    if (existing) {
      existing.choosingSession = false
      sessions.active = existing.key
      sessions.focus = existing.key
      ui.screen = 'session'
      return existing.key
    }
  }

  const key = ++lastKey
  const pref = host.id !== LOCAL && !then && !forceNew ? readHostView(host.id) : null
  const mode = resolvedMode(pref)
  const isLocalOrCmd = host.id === LOCAL || Boolean(then)
  // The agent's TUI in the CLI is the default; the chat (and ACP, chat only) only when chosen.
  const chat = prefersChat(pref) || reopensAcp(pref)
  const startCli = isLocalOrCmd || mode === 'cli' || ((mode === 'tmux' || mode === 'acp') && !chat)
  const shouldChoose = !isLocalOrCmd && !mode
  const restoring = !isLocalOrCmd && chat

  sessions.tabs.push({
    key,
    host,
    state: 'connecting',
    keyChanged: false,
    cols: 80,
    rows: 24,
    then,
    scheme: savedSchemeFor(host),
    view: startCli ? 'cli' : 'chat',
    choosingSession: shouldChoose,
    restoringSession: restoring,
    fresh: forceNew && host.id !== LOCAL && !then,
  })
  sessions.active = key
  sessions.focus = key
  ui.screen = 'session'
  return key
}

/** A click on a host: its new-connection menu (the terminal, then its agents), shown in place of a
 *  tab until something is chosen there; only then does a tab appear. This computer's own shell has
 *  nothing to choose: it opens at once. */
export function openConnectMenu(host: HostView) {
  if (host.id === LOCAL) return openSession(host, undefined, true)
  const prev = sessions.tabs.find((x) => x.draft && x.host.id === host.id && x.state !== 'closed')
  const key = prev?.key ?? ++lastKey
  if (prev) {
    prev.view = 'chat'
    prev.choosingSession = true
    if (prev.state === 'open') {
      void discoverTmux(key)
      void discoverHostAcp(key)
    }
  } else
    sessions.tabs.push({
      key, host, state: 'connecting', keyChanged: false, cols: 80, rows: 24, scheme: savedSchemeFor(host),
      view: 'chat', choosingSession: true, fresh: true, draft: true,
    })
  sessions.active = key
  sessions.focus = key
  ui.screen = 'session'
  return key
}

/** Something was chosen in a tab's menu: a draft becomes a tab of its own. */
function commit(x: Tab) {
  if (x.draft) x.draft = false
}

/** Drafts left behind (another tab or screen in front) close, unless an ACP session runs over
 *  their connection; a draft kept for one closes with the last of them. */
export function sweepDrafts() {
  for (const d of sessions.tabs.filter((x) => x.draft)) {
    if (ui.screen === 'session' && sessions.active === d.key) continue
    const used = sessions.tabs.some((x) => x.sshParentKey === d.key) || acpSessions.some((a) => !a.closed && a.sshParentKey === d.key)
    if (!used) void closeSession(d.key)
  }
}

/** Open a dedicated tab attached to a discovered tmux AI-agent session (for quick tab switching). */
export function openAgentSession(host: HostView, pane: TmuxPane, startInChat = false) {
  startInChat &&= PARSER_CHAT
  const key = ++lastKey
  sessions.tabs.push({
    key,
    host,
    state: 'connecting',
    keyChanged: false,
    cols: 80,
    rows: 24,
    then: tmuxAttachCmd(pane),
    scheme: savedSchemeFor(host),
    view: startInChat ? 'chat' : 'cli',
    choosingSession: false,
    tmuxPane: pane,
    tmuxPanes: [pane],
  })
  sessions.active = key
  sessions.focus = key
  ui.screen = 'session'
  return key
}

export function terminalIdOf(key: number): number | undefined {
  const direct = live.get(key)?.id
  if (direct !== undefined) return direct
  const x = tab(key)
  if (x?.acpId !== undefined) {
    const acp = acpSessionOf(x.acpId)
    if (acp?.originTermId !== undefined) return acp.originTermId
    if (x.sshParentKey !== undefined) {
      const parentId = live.get(x.sshParentKey)?.id
      if (parentId !== undefined) return parentId
    }
    const sibling = sessions.tabs.find((t) => t.host.id === x.host.id && t.acpId === undefined && live.get(t.key)?.id !== undefined)
    if (sibling) return live.get(sibling.key)?.id
  }
  return undefined
}

export function blurTerminal(key: number) {
  const l = live.get(key)
  if (!l) return
  l.term.blur()
  const ta = l.el.querySelector('textarea')
  if (ta instanceof HTMLElement) ta.blur()
}

export async function discoverTmux(key: number): Promise<TmuxPane[]> {
  const id = terminalIdOf(key)
  const x = tab(key)
  if (id === undefined || !x || x.host.id === LOCAL) return []
  try {
    const list = await api.tmuxList(id)
    if (tab(key) !== x) return list
    for (const hostTab of sessions.tabs) {
      if (hostTab.host.id === x.host.id) {
        hostTab.tmuxPanes = list
        hostTab.tmuxChecked = true
        hostTab.refreshedAt = Date.now()
      }
    }
    if (x.acpId === undefined) {
      if (x.tmuxPane) {
        const updated =
          list.find((p) => p.pane_id === x.tmuxPane!.pane_id) ??
          list.find((p) => p.session_name === x.tmuxPane!.session_name)
        if (updated) x.tmuxPane = updated
      }
    }
    for (const p of list) {
      if (p.state) reportAgentState(x.host.id, x.host.name, p, p.state, p.state_reason ?? p.preview ?? '')
    }
    return list
  } catch {
    x.tmuxChecked = true
    return x.tmuxPanes ?? []
  }
}

/** Discover available ACP agents and server-side resumable ACP sessions (`session/list`) on this host. */
export async function discoverHostAcp(key: number): Promise<AcpSavedSession[]> {
  const id = terminalIdOf(key)
  const x = tab(key)
  if (id === undefined || !x || x.host.id === LOCAL) return []
  const hostTabs = () => sessions.tabs.filter((y) => y.host.id === x.host.id)
  for (const y of hostTabs()) y.acpChecking = true
  try {
    const [agents, running] = await Promise.all([api.acpDiscover(id), api.acpRunning(id).catch(() => undefined)])
    const avail = agents.filter((a) => a.available)
    const lists = await Promise.all(
      avail.map((a) => api.acpListSessions(id, a.agent, '~').catch(() => [] as AcpSavedSession[])),
    )
    const merged = lists.flat().sort((a, b) => (b.updated_at || '').localeCompare(a.updated_at || ''))
    for (const hostTab of sessions.tabs) {
      if (hostTab.host.id === x.host.id) {
        hostTab.acpAgents = agents
        hostTab.acpSavedSessions = merged
        if (running) hostTab.acpRunning = running
      }
    }
    for (const y of hostTabs()) y.refreshedAt = Date.now()
    return merged
  } catch {
    return x.acpSavedSessions ?? []
  } finally {
    for (const y of hostTabs()) y.acpChecking = false
  }
}

/** Run right after an SSH tab connects: restore last saved session (TUI in the CLI by default; the
 *  chat or ACP only when chosen as beta) or show Choice Screen. A reconnect keeps what the tab shows. */
async function onHostConnected(key: number, hadThen: boolean) {
  const x = tab(key)
  if (!x || x.host.id === LOCAL) return
  const again = x.wasOpen === true
  x.wasOpen = true
  // ACP chats that went with the connection (a network change) come back on the new one: before,
  // only the SSH came back and the chat stayed closed until the app was restarted.
  if (again) for (const a of acpSessions) if ((a.closed || a.detached) && a.sshParentKey === key && tab(a.tabKey)) void bringBack(a.tabKey)
  if (hadThen) {
    x.restoringSession = false
    void discoverTmux(key)
    void discoverHostAcp(key)
    return
  }
  const l = live.get(key)
  if (again) {
    // A reconnect: the view stays as the user left it. The CLI (shown or behind the chat) goes back
    // into its tmux pane if it was in one when the connection went, or if the user asked for the
    // CLI while it was down: from the chat the way back to the agent's TUI is one button.
    x.restoringSession = false
    const back = !x.choosingSession && x.tmuxPane && (l?.wasInTmux || x.attachOnOpen)
    x.attachOnOpen = false
    if (l) l.wasInTmux = false
    const [panes] = await Promise.all([discoverTmux(key), discoverHostAcp(key)])
    if (tab(key) !== x || !back || !x.tmuxPane) return
    const still = panes.find((p) => p.pane_id === x.tmuxPane!.pane_id) ?? panes.find((p) => p.session_name === x.tmuxPane!.session_name)
    if (still) {
      x.tmuxPane = still
      void syncCliToPane(key, still)
    }
    return
  }
  const pref = x.fresh ? null : readHostView(x.host.id)
  const mode = resolvedMode(pref)
  const chat = prefersChat(pref) || reopensAcp(pref)

  // Always discover tmux panes and server-side ACP sessions in parallel.
  const [panes] = await Promise.all([discoverTmux(key), discoverHostAcp(key)])
  if (tab(key) !== x) return

  // If an ACP session for this host is already live, keep it focused!
  const existingAcp = x.fresh ? undefined : acpSessions.find((a) => a.hostId === x.host.id && !a.closed)
  if (existingAcp) {
    x.restoringSession = false
    focusAcpSession(existingAcp.acpId)
    return
  }

  if (mode === 'acp' && pref?.acpAgent && chat) {
    try {
      const resumeId = pref.acpSessionId || x.acpSavedSessions?.find((s) => s.agent === pref.acpAgent)?.session_id || null
      await startAcpSession(
        key,
        pref.acpAgent,
        pref.acpLabel || pref.acpAgent,
        pref.acpCwd || '~',
        resumeId,
      )
      x.restoringSession = false
      return
    } catch {
      // Saved ACP agent/session failed to restore -> cleanly offer the Session Choice Screen.
      x.restoringSession = false
      x.view = 'chat'
      x.choosingSession = true
      return
    }
  }

  if (mode === 'tmux') {
    const match =
      (pref?.paneId ? panes.find((p) => p.pane_id === pref.paneId) : undefined) ??
      (pref?.sessionName ? panes.find((p) => p.session_name === pref.sessionName) : undefined)
    x.restoringSession = false
    // The user chose another session meanwhile: that stands.
    if (x.tmuxPane || x.acpId !== undefined) return
    // Shown in another tab already: a second tab attached to the same tmux session would mirror it
    // (each keystroke in both). The new tab is a plain shell then.
    if (match && tmuxShownElsewhere(key, match)) {
      x.view = 'cli'
      x.choosingSession = false
      return
    }
    if (match) {
      x.tmuxPane = match
      x.choosingSession = false
      // The user may have switched while panes were being listed: their choice stands.
      if (chat && x.view !== 'cli') x.view = 'chat'
      else {
        x.view = 'cli'
        void syncCliToPane(key, match)
      }
    } else {
      // Saved tmux pane no longer exists on the server -> show Session Choice Screen!
      x.view = 'chat'
      x.choosingSession = true
    }
    return
  }

  if (mode === 'cli' || mode === 'acp') {
    x.restoringSession = false
    x.view = 'cli'
    x.choosingSession = false
    return
  }

  // Brand-new connection with no saved last-session info: keep Choice Screen unless the user already picked a mode!
  x.restoringSession = false
  if (x.view !== 'cli' && !x.tmuxPane && x.acpId === undefined) {
    x.view = 'chat'
    x.choosingSession = true
  }
}

/** Another open tab of the host that shows this tmux session (tabs attached to one session mirror
 *  each other: every key and window switch in both). */
function tabShowingTmux(key: number, pane: TmuxPane): Tab | undefined {
  const x = tab(key)
  return sessions.tabs.find(
    (o) => o.key !== key && o.host.id === x?.host.id && o.acpId === undefined && o.state !== 'closed' && !o.draft && o.tmuxPane?.session_name === pane.session_name,
  )
}
export const tmuxShownElsewhere = (key: number, pane: TmuxPane) => !!tabShowingTmux(key, pane)

/** To the tab that shows `pane`'s tmux session already, instead of a second copy of it in tab `key`. */
export function goToTmuxTab(key: number, pane: TmuxPane): boolean {
  const o = tabShowingTmux(key, pane)
  if (!o) return false
  if (o.choosingSession) {
    o.choosingSession = false
    o.view = 'cli'
  }
  sessions.active = o.parent ?? o.key
  sessions.focus = o.key
  ui.screen = 'session'
  return true
}

/** Show `pane` in the tab: in the CLI, attached to it (the agent's own TUI, the default), or in the
 *  agent chat (beta) with `view: 'chat'`. */
export function selectTmuxPane(key: number, pane: TmuxPane, view: 'cli' | 'chat' = 'cli') {
  const x = tab(key)
  if (!x) return
  if (!PARSER_CHAT) view = 'cli'
  commit(x)
  x.tmuxPane = pane
  x.view = view
  x.choosingSession = false
  // Preserve ACP priority in host preferences if an active ACP session is still running!
  const hasLiveAcp = acpSessions.some((a) => a.hostId === x.host.id && !a.closed)
  if (!hasLiveAcp) {
    saveHostView(x.host.id, { mode: 'tmux', view, sessionName: pane.session_name, paneId: pane.pane_id, ...(view === 'chat' ? { chatBeta: true } : {}) })
  }
  if (view === 'cli') {
    void syncCliToPane(key, pane)
    // Keys to the TUI once the CLI is shown; not on a phone, where it would pop the keyboard up.
    if (matchMedia('(pointer: fine)').matches) setTimeout(() => live.get(key)?.term.focus(), 0)
  }
}

export function chooseStandardCli(key: number) {
  const x = tab(key)
  if (!x) return
  if (x.acpId !== undefined) {
    // Switch to host's SSH tab in CLI mode WITHOUT closing the ACP session!
    switchToHostSshTab(x.host.id, undefined, 'cli')
    return
  }
  commit(x)
  x.view = 'cli'
  x.choosingSession = false
  const hasLiveAcp = acpSessions.some((a) => a.hostId === x.host.id && !a.closed)
  if (!hasLiveAcp) {
    saveHostView(x.host.id, { mode: 'cli', view: 'cli' })
  }
  live.get(key)?.term.focus()
}

/**
 * Put a command on the host's own shell prompt without running it (the user reads it and presses
 * Enter). An ACP tab uses its host's SSH tab. When that CLI is inside tmux or a full-screen program
 * (the text would go to the program there), a new connection to the host is opened for it, in its
 * plain shell. False when there is no way in (not connected, or the new one did not connect).
 */
export async function pasteIntoHostCli(key: number, text: string): Promise<boolean> {
  const x = tab(key)
  if (!x) return false
  const k = x.acpId === undefined ? key : sessions.tabs.find((o) => o.host.id === x.host.id && o.parent === undefined && o.acpId === undefined)?.key
  const l = k === undefined ? undefined : live.get(k)
  const plainShell = (n: number) => {
    const m = live.get(n)
    return !!m && m.id !== undefined && !m.inTmux && m.term.buffer.active.type !== 'alternate'
  }
  let target = k !== undefined && l && plainShell(k) ? k : undefined
  if (target === undefined) {
    if (x.host.id === LOCAL) return false
    const fresh = openSession(x.host, undefined, true)
    for (let i = 0; i < 80 && !(tab(fresh)?.state === 'open' && live.get(fresh)?.id !== undefined); i++) await new Promise((r) => setTimeout(r, 250))
    if (!(tab(fresh)?.state === 'open' && live.get(fresh)?.id !== undefined)) return false
    target = fresh
    // The shell's prompt first, then the text after it.
    await new Promise((r) => setTimeout(r, 600))
  }
  chooseStandardCli(target)
  sessions.active = target
  sessions.focus = target
  ui.screen = 'session'
  return typeInto(target, text)
}

export function openSessionChoice(key: number) {
  const x = tab(key)
  if (!x || x.host.id === LOCAL) return
  blurTerminal(key)
  x.view = 'chat'
  x.choosingSession = true
  if (x.state === 'open') {
    void discoverTmux(key)
    void discoverHostAcp(key)
  }
}

/** A host in a new pane of the tab in front (columns for two, a 2×2 grid for more); a tab of its
 *  own when there is none. False when the tab already has `MAX_PANES`. */
export function openBeside(host: HostView): boolean {
  const main = sessions.tabs.find((x) => x.key === sessions.active)
  if (!main) return (openSession(host), true)
  const panes = panesOf(main.key)
  if (panes.length >= MAX_PANES) return false
  const key = ++lastKey
  sessions.tabs.push({ key, host, state: 'connecting', keyChanged: false, cols: 80, rows: 24, parent: main.key })
  if (!main.layout || (panes.length >= 2 && main.layout !== 'grid')) main.layout = panes.length >= 2 ? 'grid' : 'cols'
  sessions.focus = key
  ui.screen = 'session'
  return true
}

/** Shows the tab's terminal in `frame`, creating and connecting it the first time. */
export async function attach(key: number, frame: HTMLElement) {
  let l = live.get(key)
  if (!l) {
    // xterm measures the cell size when it opens: the font has to be loaded by then.
    await document.fonts.load('13px "JetBrains Mono"')
    if (!tab(key) || live.has(key)) return
    const el = document.createElement('div')
    el.className = 'term-holder'
    frame.replaceChildren(el)
    const term = new Terminal({
      fontFamily: getComputedStyle(document.documentElement).getPropertyValue('--font-mono'),
      fontSize: termFontSize(),
      lineHeight: 1.25,
      cursorBlink: true,
      theme: colorsFor(key),
      // Whatever colour a program prints (its own 256 or 24-bit ones too) reads on the background:
      // pulled towards black or white up to WCAG AA. Light themes need it most (yellow, "white").
      // A published palette is less strict: at 4.5 its own colours were changed (Solarized's text).
      minimumContrastRatio: minimumContrast(schemeOf(key)),
      // Bold is bold, in the colour asked for: not the palette's other half.
      drawBoldTextInBrightColors: false,
      // Decorations draw the grey suggestion after the cursor.
      allowProposedApi: true,
      // OSC 8 links a program prints (ls --hyperlink, gcc, agents): a page in the browser, a file of
      // the host here. Where it leads is told on hover: its text may say something else.
      linkHandler: {
        activate: (_e, uri) => void openLink(uri, key),
        hover: (_e, uri) => (el.title = uri),
        leave: () => (el.title = ''),
        allowNonHttpProtocols: true,
      },
    })
    // An address a program broke into rows itself (agy's sign-in link, an agent's TUI) opens whole.
    // Registered before the web links below: the first provider with a link under the mouse wins.
    term.registerLinkProvider({
      provideLinks: (y, done) => {
        const links = wrappedLinksAt(term.buffer.active, y - 1, term.cols)
        done(
          links.length
            ? links.map((k) => ({
                text: k.text,
                range: { start: { x: k.start.col + 1, y: k.start.row + 1 }, end: { x: k.end.col + 1, y: k.end.row + 1 } },
                activate: () => void openLink(k.text, key),
              }))
            : undefined,
        )
      },
    })
    // Addresses in the output open in the browser on click (only http/https; the core checks again).
    term.loadAddon(new WebLinksAddon((_e, uri) => void openLink(uri, key)))
    // The files a program or an agent names (`src/main.rs:12`, `sandbox:/root/x.txt`), after the
    // addresses above: a path inside an address is not a file.
    term.registerLinkProvider({
      provideLinks: (y, done) => {
        const links = pathLinksAt(term.buffer.active, y - 1, term.cols, findPaths)
        done(
          links.length
            ? links.map((k) => ({
                text: k.text,
                range: { start: { x: k.start.col + 1, y: k.start.row + 1 }, end: { x: k.end.col + 1, y: k.end.row + 1 } },
                activate: () => void openTerminalPath(key, k.text, k.alt),
              }))
            : undefined,
        )
      },
    })
    // A program's own copy (tmux, an agent's TUI, vim with mouse on): OSC 52 sets the clipboard.
    // Only setting it: a host never reads this computer's clipboard ("?" is ignored).
    term.parser.registerOscHandler(52, (data) => (void osc52Copy(key, data), true))
    // In tmux (mouse off) xterm turns the wheel into ↑/↓, which an agent's TUI takes as its input
    // history: the pane's own history is scrolled instead (scrollCli).
    term.attachCustomWheelEventHandler((ev) => {
      if (!tmuxScrollPane(key)) return true
      const l = live.get(key)
      if (!l) return true
      const rowPx = Math.max(8, (l.term.options.fontSize ?? 14) * 1.25)
      const rows = (l.wheelRest ?? 0) - (ev.deltaMode === 1 ? ev.deltaY : ev.deltaMode === 2 ? ev.deltaY * l.term.rows : ev.deltaY / rowPx)
      const whole = Math.trunc(rows)
      l.wheelRest = rows - whole
      if (whole) scrollCli(key, whole)
      ev.preventDefault()
      return false
    })
    const fit = new FitAddon()
    term.loadAddon(fit)
    const search = new SearchAddon()
    term.loadAddon(search)
    term.open(el)
    const host = tab(key)!.host
    const hints = newHints(host.id)
    // Paths in hints come from the session's own SFTP connection (opened when first needed).
    if (host.id !== LOCAL) hints.files = {
      list: async (dir) => {
        const r = await remoteFor(key, host)
        if (r.conn === undefined) throw new Error(r.error)
        return api.listFiles(r.conn, dir)
      },
      home: () => panes[key]?.home,
    }
    l = { term, fit, search, el, queue: '', writing: false, hints, colors: new Colorizer() }
    live.set(key, l)
    // Ctrl+K belongs to the shell (readline: kill to end of line); the palette is Ctrl+Shift+K
    // or Cmd+K here. Returning false lets the key through to the window's shortcut handler.
    // Whole key events (win32-input-mode, see below): asked by a newer ConPTY; Windows' own
    // conhost (22H2) does not ask but reads them, so a local terminal on Windows always gets them.
    let win32 = windows && host.id === LOCAL
    for (const [final, on] of [['h', true], ['l', false]] as const)
      term.parser.registerCsiHandler({ prefix: '?', final }, (p) => (p.includes(9001) && (win32 = on), false))
    // Keys by their place (e.code), not their letter: with a Russian layout Ctrl+K is Ctrl+"л".
    term.attachCustomKeyEventHandler((e) => {
      if (e.code === 'KeyK' && (e.metaKey || (e.ctrlKey && e.shiftKey))) return false
      // Copy and paste as in Termius (a Mac has Cmd+C/V, a phone its own menu): Ctrl+Shift+C and
      // Ctrl+Insert copy, Ctrl+Shift+V and Shift+Insert paste; Ctrl+C stays the interrupt. Taken
      // before the win32 keys below, which would send ^C.
      if (desktopCopyKeys && !e.altKey && !e.metaKey) {
        // Ctrl+C copies while text is selected (as in Windows Terminal); without a selection it is ^C.
        const copyKey =
          (e.code === 'KeyC' && e.ctrlKey && (e.shiftKey || term.hasSelection())) || (e.code === 'Insert' && e.ctrlKey && !e.shiftKey)
        const pasteKey = (e.code === 'KeyV' && e.ctrlKey && e.shiftKey) || (e.code === 'Insert' && e.shiftKey && !e.ctrlKey)
        if (copyKey || pasteKey) {
          e.preventDefault()
          e.stopPropagation()
          if (e.type === 'keydown') void (copyKey ? copyFromTerm(key) : pasteClipboardInto(key))
          return false
        }
      }
      // Windows: Ctrl+V pastes (as in Windows Terminal) through the browser's paste, not ^V to the shell.
      if (windows && e.code === 'KeyV' && e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) return false
      // Ctrl+letter: ConPTY turns ^C back into a letter of the layout the console started with
      // ("с"), so it goes as the key itself (VK, the control character, Ctrl), as Windows Terminal sends it.
      if (win32 && e.ctrlKey && !e.altKey && !e.metaKey && /^Key[A-Z]$/.test(e.code)) {
        // Taken here whole: the window's shortcuts (Ctrl+K, the palette) do not see it.
        e.preventDefault()
        e.stopPropagation()
        if (e.type === 'keydown') {
          const [vk, cs] = [e.code.charCodeAt(3), 0x08 | (e.shiftKey ? 0x10 : 0)]
          track(hints, term, String.fromCharCode(vk - 64))
          send(key, [1, 0].map((down) => `\x1b[${vk};0;${vk - 64};${down};${cs};1_`).join(''))
        }
        return false
      }
      return onKey(hints, key, e, (text) => send(key, text))
    })
    // Keys xterm handles and its pastes: the phone textarea no longer matches the line.
    term.onData((d) => (phoneResets.get(key)?.(), input(key, withMods(d))))
    // Every paste (Ctrl+V, the system's and the keyboard's menus) goes as `pasteInto` pastes,
    // not straight through xterm: several lines may need to go one by one.
    el.addEventListener(
      'paste',
      (e) => {
        e.preventDefault()
        e.stopImmediatePropagation()
        pasteInto(key, e.clipboardData?.getData('text/plain') ?? '')
      },
      true,
    )
    if (matchMedia('(pointer: coarse)').matches)
      phoneResets.set(key, phoneKeyboard(el, (d) => input(key, withMods(d)), (text) => pasteInto(key, text)))
    // The echo has arrived when the cursor moves: then the suggestion lines up after it.
    term.onCursorMove(() => renderGhost(hints, term))
    term.parser.registerOscHandler(7, (data) => setCwd(hints, data))
    term.parser.registerOscHandler(7501, (data) => handleOsc7501(key, data))
    term.onResize(({ cols, rows }) => {
      const x = tab(key)
      if (x) [x.cols, x.rows] = [cols, rows]
      sendSize(key, cols, rows)
    })
    fit.fit()
    connect(key)
  } else if (l.el.parentElement !== frame) {
    frame.replaceChildren(l.el)
  }
  l.term.options.theme = colorsFor(key)
  l.term.options.minimumContrastRatio = minimumContrast(schemeOf(key))
  l.fit.fit()
  l.term.focus()
}

/** Find `text` in the terminal's output (and its scrollback), from the selection on; false if not found. */
export function findIn(key: number, text: string, back = false): boolean {
  const l = live.get(key)
  if (!l || !text) return false
  const opts = { decorations: { matchOverviewRuler: '#888', activeMatchColorOverviewRuler: '#f0a83c', matchBackground: '#f0a83c55', activeMatchBackground: '#f0a83c' } }
  return back ? l.search.findPrevious(text, opts) : l.search.findNext(text, opts)
}

export function endFind(key: number) {
  live.get(key)?.search.clearDecorations()
}

/** Where a terminal scrolled up stays at a change of its size: its top line (the start of the
 *  whole line, before wrapping) and the characters of it above the top; `y` is where it was put. */
const termPlaces = new Map<number, { mark: IMarker; cells: number; y: number; wait: number }>()

/** Fit to the element. Scrolled up in the plain shell, the same text stays at the top: at a turn of
 *  the screen the lines wrap anew. */
export function refit(key: number) {
  const l = live.get(key)
  if (!l) return
  const { term, fit } = l
  const size = fit.proposeDimensions()
  if (!size || (size.cols === term.cols && size.rows === term.rows)) return
  const buf = term.buffer.active
  let at = termPlaces.get(key)
  if (at && (at.mark.isDisposed || buf.type !== 'normal' || (!at.wait && buf.viewportY !== at.y))) {
    at.mark.dispose()
    termPlaces.delete(key)
    at = undefined
  }
  if (!at && buf.type === 'normal' && buf.viewportY < buf.baseY) {
    let start = buf.viewportY
    while (start > 0 && buf.getLine(start)?.isWrapped) start--
    const mark = term.registerMarker(start - buf.baseY - buf.cursorY)
    if (mark) at = { mark, cells: (buf.viewportY - start) * term.cols, y: 0, wait: 0 }
  }
  fit.fit()
  if (!at || at.mark.isDisposed) return void termPlaces.delete(key)
  const kept = at
  const put = () => {
    term.scrollToLine(kept.mark.line + Math.floor(kept.cells / term.cols))
    kept.y = term.buffer.active.viewportY
  }
  put()
  termPlaces.set(key, kept)
  // xterm's scrollbar learns the new height as it draws, and until then holds the view within the
  // old one: put there once more after that.
  cancelAnimationFrame(kept.wait)
  kept.wait = requestAnimationFrame(() => {
    kept.wait = requestAnimationFrame(() => {
      kept.wait = 0
      if (termPlaces.get(key) === kept && !kept.mark.isDisposed) put()
    })
  })
}

/** The tab's scheme: its own, the host's (or its group's), else this device's. */
export function schemeOf(key: number) {
  const x = tab(key)
  return x?.scheme ?? x?.host.theme ?? ui.termScheme
}

export function colorsFor(key: number) {
  return schemeColors(schemeOf(key), ui.theme, ui.accent)
}

export function setTabScheme(key: number, id: string) {
  const x = tab(key)
  if (x) {
    x.scheme = id
    if (x.host.id !== LOCAL) {
      saveHostView(x.host.id, { scheme: id, schemeBase: x.host.own_theme ?? null })
    }
  }
  retheme()
}

/** The terminal's font size. On a phone or a tablet the interface's size (Settings) scales it
 *  too, from the
 *  device's own («Авто») size: there the terminal keeps the size set for it, «Компактный» makes it
 *  smaller, «Крупный» bigger. A computer keeps the terminal's own size. */
export function termFontSize(): number {
  return mobile ? Math.max(8, Math.round((ui.fontSize * uiZoom()) / sizeZoom[autoSize()])) : ui.fontSize
}

export function retheme() {
  const size = termFontSize()
  for (const [key, l] of live) {
    l.term.options.theme = colorsFor(key)
    l.term.options.minimumContrastRatio = minimumContrast(schemeOf(key))
    if (l.term.options.fontSize !== size) {
      l.term.options.fontSize = size
      l.fit.fit()
    }
  }
}

/** `attempt`: which automatic reconnect this is (none for the first connection or a click). */
export async function connect(key: number, attempt?: number) {
  const l = live.get(key)
  const x = tab(key)
  if (!l || !x) return
  // A second click while connecting waits for the first (it ends in 40 s at most).
  if (l.connecting) return l.connecting
  clearTimeout(l.retry)
  x.state = 'connecting'
  l.connecting = connectNow(key, l, x, attempt).finally(() => (l.connecting = undefined))
  return l.connecting
}

async function connectNow(key: number, l: Live, x: Tab, attempt?: number) {
  x.keyChanged = false
  x.failure = undefined
  // What is happening meanwhile, in words (a slow network, an address that does not resolve).
  const stopSteps = x.host.id === LOCAL ? () => {} : watchSteps(x.host.id, (s) => (x.stage = s))
  try {
    const local = x.host.id === LOCAL
    // The first output of a new connection lets a held screen go (before it is written).
    const events = (e: TermEvent) => (release(key, l), onEvent(key, e))
    const id = local
      ? await api.openLocalTerminal(l.term.cols, l.term.rows, events)
      : await trusting((accept) => api.openTerminal(x.host.id, accept, l.term.cols, l.term.rows, events))
    // Closed while connecting: end it right away.
    if (!live.has(key)) return void api.closeTerminal(id).catch(() => {})
    release(key, l)
    // The reset parsed before anything reads the screen (syncCliToPane goes by which buffer is on).
    await new Promise<void>((r) => l.term.write('', r))
    if (!live.has(key)) return void api.closeTerminal(id).catch(() => {})
    l.id = id
    l.hints.line = ''
    x.state = 'open'
    // After "Reconnect" the focus is on its button (gone now): back to the terminal shown, unless
    // the user is typing somewhere else.
    const a = document.activeElement
    if (focused()?.key === key && x.view !== 'chat' && (!a || a === document.body || a.tagName === 'BUTTON')) l.term.focus()
    const hadThen = Boolean(x.then)
    if (ui.hints) void loadShellHistory(key)
    if (x.then) {
      send(key, x.then)
      // A tab opened on an agent's pane starts by going into it.
      if (x.tmuxPane && x.then === tmuxAttachCmd(x.tmuxPane)) l.inTmux = true
    }
    x.then = undefined
    if (!local) {
      markSeen(x.host.id, true)
      void onHostConnected(key, hadThen)
    }
  } catch (e) {
    x.state = 'closed'
    x.keyChanged = errorCode(e) === 'host_key_changed'
    // Declining a new host key says nothing about the host.
    if (errorCode(e) !== 'host_key_unknown' && x.host.id !== LOCAL) markSeen(x.host.id, false)
    const why = failureText(e)
    x.failure = why
    // Over a held screen the reason is shown with it (Terminal.svelte), not written into it.
    if (!(key in heldScreens)) l.term.write(`\r\n\x1b[31m${why}\x1b[0m\r\n`)
    // Keep trying only while the network is the problem (not a key, a password or a refusal).
    const network = ['ssh', 'timeout', 'resolve'].includes(errorCode(e) ?? '')
    if (attempt !== undefined && network && attempt + 1 < RETRIES.length) lost(key, attempt + 1)
  } finally {
    stopSteps()
  }
}

/** Why connecting failed, for the user: what to check first, then the core's words. */
function failureText(e: unknown): string {
  if (errorCode(e) === 'host_key_unknown') return t('session.declined')
  if (errorCode(e) === 'resolve') return `${t('session.resolveFailed')} ${errorText(e)}`
  return errorText(e)
}

/** The tab's shell history file (the server's over the session's SFTP, this computer's for a local
 *  terminal) into the hints and the history panel. Once per tab; a missing file is no history. */
export function loadShellHistory(key: number): Promise<void> {
  const l = live.get(key)
  const x = tab(key)
  if (!l || !x) return Promise.resolve()
  l.shellRead ??= (async () => {
    let texts: [string, string][] = []
    if (x.host.id === LOCAL) texts = await api.localShellHistory().catch(() => [])
    else {
      const r = await remoteFor(key, x.host)
      const home = r.home
      // No file connection (yet): read again when asked next (the history panel).
      if (r.conn === undefined || !home) return void (l.shellRead = undefined)
      // shortcut: a history file over the editor's size limit (8 MiB) is skipped, not read from its end.
      const read = historyFiles.map((f) => api.readHistory(r.conn!, `${home}/${f}`).then((t): [string, string] => [f, t], () => null))
      texts = (await Promise.all(read)).filter((t) => t !== null)
    }
    l.hints.shell = [...new Set(texts.flatMap(([name, text]) => parseHistory(name, text)))]
    historyKept.n++
  })()
  return l.shellRead
}

/** The commands of the tab's shell history file, oldest first (empty until read). */
export const shellHistoryOf = (key: number) => live.get(key)?.hints.shell ?? []

/** Undo what a full-screen program (tmux, an agent's TUI) left on when its connection went away:
 *  the alternate screen, a scroll region, mouse reporting, bracketed paste, cursor/keypad modes.
 *  Without it the next shell prints over the old screen, and `syncCliToPane` takes the stale
 *  alternate buffer for a live tmux and never attaches again. Scrollback stays. */
// Resetting a scroll region homes the cursor: each reset (in whichever screen is on, then in the
// normal one, where leaving the alternate screen put the cursor back) sits in a cursor save/restore.
/** The tmux pane the CLI shows when only tmux has its history: attached by us, full screen, and
 *  tmux not asking for the mouse (with `mouse on` the wheel goes to tmux as mouse events). */
function tmuxScrollPane(key: number): TmuxPane | undefined {
  const l = live.get(key)
  const x = tab(key)
  if (!l || !x || !l.inTmux || x.state !== 'open' || !x.tmuxPane || isHerdrPane(x.tmuxPane)) return undefined
  if (l.term.buffer.active.type !== 'alternate' || l.term.modes.mouseTrackingMode !== 'none') return undefined
  return x.tmuxPane
}

/**
 * Scroll what the CLI shows by `rows` (positive: back in time), for a swipe or the wheel. In tmux the
 * pane's history (copy mode, out-of-band); in the shell the scrollback. False for another full-screen
 * program: the caller hands it a wheel event, which xterm turns into mouse reports or arrow keys.
 */
export function scrollCli(key: number, rows: number): boolean {
  const l = live.get(key)
  if (!l || !rows) return false
  if (tmuxScrollPane(key)) {
    l.pendingScroll = (l.pendingScroll ?? 0) + rows
    pumpScroll(key, l)
    return true
  }
  if (l.term.buffer.active.type === 'normal') {
    l.term.scrollLines(-rows)
    return true
  }
  return false
}

/** Send the rows waiting, at once when nothing is on its way; what comes meanwhile goes in one
 *  command after it. A round trip per wheel notch in a queue made a long scroll crawl behind the
 *  wheel (slow links, Windows' many small wheel events). */
function pumpScroll(key: number, l: Live) {
  if (l.scrollChain) return
  const n = l.pendingScroll ?? 0
  l.pendingScroll = 0
  const pane = tmuxScrollPane(key)
  if (!n || !pane || l.id === undefined) return
  if (n > 0) l.scrolled = true
  const p: Promise<unknown> = api
    .tmuxScroll(l.id, pane.pane_id, n)
    .catch(() => {})
    .finally(() => {
      if (l.scrollChain !== p) return
      l.scrollChain = undefined
      pumpScroll(key, l)
    })
  l.scrollChain = p
}

/** Whether a vertical swipe on the CLI is ours to turn into scrolling: always. In a full-screen
 *  program (tmux, an agent's TUI) there is no scrollback for xterm to move, and in the shell xterm 6
 *  does not scroll by touch at all. */
export const swipeScrolls = (key: number): boolean => live.has(key)
/** The shell's own scrollback is on screen: a swipe goes on by itself after the finger lifts. */
export const inScrollback = (key: number): boolean => live.get(key)?.term.buffer.active.type === 'normal'

/** A wheel event for xterm at (x, y): it reports it to a program that asked for the mouse, or turns
 *  it into arrow keys in a full-screen one. */
export function wheelInto(key: number, rows: number, x: number, y: number) {
  const el = live.get(key)?.term.element?.querySelector('.xterm-screen')
  el?.dispatchEvent(new WheelEvent('wheel', { deltaY: -rows, deltaMode: 1, clientX: x, clientY: y, bubbles: true, cancelable: true }))
}

/** The connection ended: this terminal is in no tmux any more (its copy mode went with it). */
function leftTmux(key: number, l: Live) {
  lastCliAttach.delete(key)
  l.inTmux = false
  l.scrolled = false
  l.pendingScroll = 0
  l.scrollChain = undefined
}

const LEAVE_TUI = '\x1b7\x1b[r\x1b8\x1b[?1049l\x1b[?47l\x1b7\x1b[r\x1b8\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?1l\x1b>\x1b[?25h\x1b[0m'

/**
 * Terminals whose full-screen program (tmux, an agent's TUI) lost its connection: its last screen
 * stays as it was, with the reconnection shown over it (Terminal.svelte), instead of the plain
 * shell coming back at once. The screen is let go (LEAVE_TUI) only when a new
 * connection is there. `at`: when the next attempt starts (ms).
 */
export const heldScreens = $state<Record<number, { at: number }>>({})

/** A held screen let go: the new connection's shell starts on a clean terminal. */
function release(key: number, l: Live) {
  if (!(key in heldScreens)) return
  delete heldScreens[key]
  l.term.write(LEAVE_TUI)
}

function lost(key: number, attempt: number) {
  const l = live.get(key)
  if (!l) return
  // Only the first loss tells: by a retry the screen has been reset already.
  if (attempt === 0) {
    l.wasInTmux = !!l.inTmux && l.term.buffer.active.type === 'alternate'
    if (l.term.buffer.active.type === 'alternate') heldScreens[key] = { at: 0 }
  }
  leftTmux(key, l)
  if (key in heldScreens) heldScreens[key] = { at: Date.now() + RETRIES[attempt] * 1000 }
  else l.term.write(`${LEAVE_TUI}\r\n\x1b[33m${t('session.lost', { s: RETRIES[attempt] })}\x1b[0m\r\n`)
  l.retry = setTimeout(() => connect(key, attempt), RETRIES[attempt] * 1000)
}

function onEvent(key: number, e: TermEvent) {
  const l = live.get(key)
  if (!l) return
  if (e.type === 'data') {
    l.lastOutput = Date.now()
    return l.term.write(l.colors.feed(Uint8Array.from(e.bytes), !ui.termColors))
  }
  // The shell ended: its connection ends too (the core keeps it until told).
  if (l.id !== undefined) api.closeTerminal(l.id).catch(() => {})
  l.id = undefined
  const x = tab(key)
  if (x) x.state = 'closed'
  // No exit status: the connection was lost rather than the shell ended, so reconnect.
  if (e.exit === null) return lost(key, 0)
  leftTmux(key, l)
  l.term.write(`${LEAVE_TUI}\r\n\x1b[2m${t('session.ended', { code: e.exit })}\x1b[0m\r\n`)
}

// The host gets the terminal's size one change at a time, the latest last. While the phone
// keyboard slides in or out the rows change on every frame; calls running side by side could
// land out of order and leave tmux or an agent's TUI a size the screen no longer has (its last
// rows hidden under the keyboard, typing going into a line nobody sees).
const sizing = new Map<number, { busy: boolean; want?: [number, number] }>()
function sendSize(key: number, cols: number, rows: number) {
  let s = sizing.get(key)
  if (!s) sizing.set(key, (s = { busy: false }))
  s.want = [cols, rows]
  if (s.busy) return
  const st = s
  st.busy = true
  void (async () => {
    while (st.want) {
      const [c, r] = st.want
      st.want = undefined
      const id = live.get(key)?.id
      if (id === undefined) break
      await api.resizeTerminal(id, c, r).catch(() => {})
    }
    st.busy = false
  })()
}

/** What the user typed (keyboard, key row, gestures): followed by the hints, then sent. */
function input(key: number, data: string) {
  const l = live.get(key)
  if (!l) return
  track(l.hints, l.term, data)
  send(key, data)
}

// Per terminal: forget what phoneKeyboard saw in the textarea. Typing that goes around it (the
// key row, a swipe, a paste, keys xterm handles) moves the shell's line away from what it saw.
const phoneResets = new Map<number, () => void>()

/**
 * Phone keyboards compose words in xterm's hidden textarea (suggestions, autocorrect), and xterm
 * repeats letters from it ("slleeep"). On touch screens the textarea is read here instead, before
 * xterm sees it: what changed since the last input is typed, with backspaces for what the
 * keyboard took back (a corrected word); several lines at once go as a paste. Enter, and
 * Backspace with nothing composed, go as keys. Returns the reset (see phoneResets).
 */
export function phoneKeyboard(holder: HTMLElement, type: (data: string) => void, paste: (text: string) => void): () => void {
  const ta = holder.querySelector('textarea')
  if (!ta) return () => {}
  Object.assign(ta, { autocapitalize: 'off', autocomplete: 'off', spellcheck: false })
  ta.setAttribute('autocorrect', 'off')
  let seen = ''
  const reset = () => (ta.value = seen = '')
  const ours = (e: Event) => e.target === ta && (e.stopImmediatePropagation(), true)
  holder.addEventListener('input', (e) => {
    if (!ours(e)) return
    // A paste from the keyboard's menu: xterm's own paste handler has sent it.
    if ((e as InputEvent).inputType === 'insertFromPaste') return void reset()
    const now = ta.value
    let same = 0
    while (same < seen.length && same < now.length && seen[same] === now[same]) same++
    // Not between the two halves of a surrogate pair (an emoji changed into another).
    if (same > 0 && /[\uD800-\uDBFF]/.test(seen[same - 1])) same--
    const back = '\x7f'.repeat([...seen.slice(same)].length)
    const added = now.slice(same)
    seen = now
    if (/\n/.test(added) && added.length > 1) {
      if (back) type(back)
      paste(added) // several lines: bracketed when the program asks, not run one by one
      reset()
      return
    }
    if (/\n/.test(now)) reset()
    if (back || added) type(back + added.replace(/\n/g, '\r'))
  }, true)
  for (const name of ['compositionstart', 'compositionupdate', 'compositionend']) holder.addEventListener(name, ours, true)
  // Printable keys (a hardware keyboard too) reach the textarea and come back as input: xterm
  // must not type them a second time. It keeps Ctrl and Alt combinations, arrows, Tab, Esc.
  holder.addEventListener('keypress', (e) => void ours(e), true)
  holder.addEventListener('keydown', (e) => {
    if (e.target !== ta) return
    // 229 (key "Unidentified" or "Process"): a key the phone keyboard is composing; xterm would
    // read the textarea for it too.
    const composing = e.keyCode === 229 || e.key === 'Unidentified' || e.key === 'Process'
    if ((e.key.length === 1 || composing) && !e.ctrlKey && !e.altKey && !e.metaKey) {
      e.stopImmediatePropagation()
    } else if (e.key === 'Enter') {
      e.stopImmediatePropagation()
      e.preventDefault()
      reset()
      type('\r')
    } else if (e.key === 'Backspace' && ta.value) {
      e.stopImmediatePropagation() // the input event takes it back from what is composed
    }
  }, true)
  // Back from another app, the line may have changed: start over.
  ta.addEventListener('blur', reset)
  return reset
}

/** Ctrl and Alt of the phone key row: armed until the next key, which gets them. */
export const mods = $state({ ctrl: false, alt: false })

function withMods(d: string): string {
  if (!mods.ctrl && !mods.alt) return d
  const { ctrl, alt } = mods
  mods.ctrl = mods.alt = false
  // A sequence (an arrow) goes as it is; a word from a phone keyboard gets them on its first letter.
  if (d.startsWith('\x1b')) return d
  let first = d[0]
  if (ctrl) {
    const c = first.toUpperCase().charCodeAt(0)
    if (c >= 0x40 && c <= 0x5f) first = String.fromCharCode(c & 0x1f)
    else if (first === ' ') first = '\x00'
    else if (first === '?') first = '\x7f'
  }
  return (alt ? '\x1b' : '') + first + d.slice(1)
}

/** A key of the phone key row: `text` as typed, or a cursor key (`A`–`D` arrows, `H` Home, `F` End) as the terminal's mode wants it. */
export function rowKey(key: number, k: { text?: string; arrow?: 'A' | 'B' | 'C' | 'D' | 'H' | 'F'; hints?: true }) {
  const l = live.get(key)
  if (!l) return
  phoneResets.get(key)?.()
  if (k.hints) return openList(l.hints, key)
  // → takes the grey suggestion, as on a keyboard.
  if (k.arrow === 'C' && !mods.ctrl && !mods.alt && acceptGhost(l.hints, (text) => send(key, text))) return
  if (k.arrow) {
    mods.ctrl = mods.alt = false
    input(key, (l.term.modes.applicationCursorKeysMode ? '\x1bO' : '\x1b[') + k.arrow)
  } else if (k.text) {
    input(key, withMods(k.text))
  }
}

/**
 * Touch selection: the word at a point of the screen (client px), or from that word to another
 * point. Returns the selected text ('' when the point is off the text).
 */
export function selectAt(key: number, from: { x: number; y: number }, to?: { x: number; y: number }): string {
  const l = live.get(key)
  const screen = l?.el.querySelector('.xterm-screen')
  if (!l || !screen) return ''
  const r = screen.getBoundingClientRect()
  const b = l.term.buffer.active
  const cell = (p: { x: number; y: number }) => ({
    col: Math.max(0, Math.min(l.term.cols - 1, Math.floor(((p.x - r.left) / r.width) * l.term.cols))),
    row: b.viewportY + Math.max(0, Math.min(l.term.rows - 1, Math.floor(((p.y - r.top) / r.height) * l.term.rows))),
  })
  // By cells, not string indexes: wide characters (CJK, emoji) take two cells.
  const word = (c: { col: number; row: number }) => {
    const line = b.getLine(c.row)
    const ink = (x: number) => {
      const cell = line?.getCell(x)
      return !!cell && (cell.getWidth() === 0 || /\S/.test(cell.getChars()))
    }
    let [s, e] = [c.col, c.col]
    while (s > 0 && ink(s - 1)) s--
    while (e < l.term.cols && ink(e)) e++
    return { s, e, row: c.row }
  }
  const a = word(cell(from))
  const z = to ? word(cell(to)) : a
  const [first, last] = a.row < z.row || (a.row === z.row && a.s <= z.s) ? [a, z] : [z, a]
  const length = (last.row - first.row) * l.term.cols + last.e - first.s
  if (length <= 0) return ''
  l.term.select(first.s, first.row, length)
  return l.term.getSelection()
}

/** Copy/paste keys of their own on Windows and Linux; a Mac has Cmd+C/V, a phone its own menu. */
const desktopCopyKeys = !mobile && !(typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform || ''))

/** The session's selected text ('' when nothing is selected). */
export function termSelection(key: number): string {
  const l = live.get(key)
  if (!l?.term.hasSelection()) return ''
  const text = l.term.getSelection()
  // An address a program wrapped itself is copied without the line breaks (0-based rows here).
  const at = l.term.getSelectionPosition()
  return at ? copiedSelection(l.term.buffer.active, text, at.start.y, at.end.y, l.term.cols) : text
}

/** Copy the session's selection to the clipboard and drop it; false when nothing was selected. */
export async function copyFromTerm(key: number): Promise<boolean> {
  const l = live.get(key)
  const text = termSelection(key)
  if (!l || !text) return false
  // The app's own clipboard (the Tauri plugin), never the webview's: that one asks the user for
  // permission ("localhost wants to use the clipboard").
  const ok = await api.writeClipboard(text).then(() => true, () => false)
  l.term.clearSelection()
  // The terminal frame shows "Copied" (or that it failed).
  l.el.dispatchEvent(new CustomEvent('omnimea-copied', { bubbles: true, detail: ok }))
  l.term.focus()
  return ok
}

/** OSC 52 `Pc;Pd`: Pd is the text in base64 ("?" asks to read the clipboard: never answered). */
export function parseOsc52(data: string): string | undefined {
  const semi = data.indexOf(';')
  const b64 = semi < 0 ? '' : data.slice(semi + 1)
  // 1 MB of base64 at most: a copy, not a way to flood the clipboard.
  if (!b64 || b64 === '?' || b64.length > 1_400_000 || !/^[A-Za-z0-9+/]*={0,2}$/.test(b64)) return undefined
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)))
  } catch {
    return undefined
  }
}

// OSC 52: a program on the host writes the clipboard. Only from the session on screen (a background
// tab is ignored) and only for a host the user allowed (asked once; a refusal holds until the
// connection ends). The local shell may: its programs reach the clipboard anyway.
const osc52Refused = new Set<number>()
let osc52Asking = false

/** Programs on this host may write the clipboard (OSC 52). */
export function osc52Allowed(hostId: string): boolean {
  return hostId === LOCAL || !!readHostView(hostId)?.osc52
}

export function setOsc52Allowed(hostId: string, on: boolean) {
  saveHostView(hostId, { osc52: on || undefined })
}

async function osc52Copy(key: number, data: string) {
  const text = parseOsc52(data)
  const l = live.get(key)
  const tab = sessions.tabs.find((x) => x.key === key)
  if (!text || !l || !tab) return
  const shown = ui.screen === 'session' && (tab.parent ?? key) === sessions.active && document.visibilityState === 'visible'
  if (!shown || osc52Refused.has(key)) return
  if (!osc52Allowed(tab.host.id)) {
    if (osc52Asking) return
    osc52Asking = true
    const preview = text.length > 60 ? `${text.slice(0, 60)}…` : text
    const yes = await confirm(t('term.osc52Title'), t('term.osc52Ask', { host: tab.host.name, n: text.length, preview }), t('term.osc52Allow')).finally(
      () => (osc52Asking = false),
    )
    focusTerm(key)
    if (!yes) return void osc52Refused.add(key)
    setOsc52Allowed(tab.host.id, true)
  }
  const ok = await api.writeClipboard(text).then(() => true, () => false)
  l.el.dispatchEvent(new CustomEvent('omnimea-copied', { bubbles: true, detail: ok }))
}

/** The folder the program in the terminal is in: tmux's pane, or as the shell told (OSC 7), or home. */
export async function terminalCwd(key: number): Promise<string> {
  const l = live.get(key)
  const pane = tab(key)?.tmuxPane
  if (l?.inTmux && l.id !== undefined && pane && !isHerdrPane(pane)) {
    const cap = await api.tmuxCapture(l.id, pane.pane_id, 1).catch(() => null)
    return cap?.cwd || pane.cwd || '~'
  }
  return l?.hints.cwd || '~'
}

/** The program in the session reads the mouse (tmux with mouse on, an agent's TUI): a plain drag
 *  selects in the program, Shift+drag in the terminal. */
export function mouseTaken(key: number): boolean {
  return (live.get(key)?.term.modes.mouseTrackingMode ?? 'none') !== 'none'
}

/** Paste the clipboard into a session (the app's clipboard, see `copyFromTerm`). */
export async function pasteClipboardInto(key: number) {
  const text = await api.readClipboard().catch(() => '')
  if (text) pasteInto(key, text)
}

/**
 * All the text of a session to select from at leisure (the text view, Terminal.svelte): in tmux the
 * pane's history (up to 2000 lines, wrapped lines joined), which the terminal itself never gets;
 * otherwise its scrollback and screen. Trailing blank lines dropped.
 */
export async function termText(key: number): Promise<string> {
  const l = live.get(key)
  const x = tab(key)
  if (!l) return ''
  const pane = x?.tmuxPane
  if (pane && l.inTmux && l.id !== undefined && x?.state === 'open' && l.term.buffer.active.type === 'alternate') {
    try {
      const cap = await api.tmuxCapture(l.id, pane.pane_id, 2000)
      if (cap.content.trim()) return cap.content.replace(/\s+$/, '')
    } catch {
      // the terminal's own lines, below
    }
  }
  const b = l.term.buffer.active
  const out: string[] = []
  for (let i = 0; i < b.length; i++) {
    const line = b.getLine(i)
    if (!line) continue
    // A row the terminal wrapped goes on the line before it, as it was written.
    const next = b.getLine(i + 1)
    const text = line.translateToString(!next?.isWrapped)
    if (line.isWrapped && out.length) out[out.length - 1] += text
    else out.push(text)
  }
  return out.join('\n').replace(/\s+$/, '')
}

/** The session whose text view is open (Terminal.svelte), -1 for none. */
export const textView = $state({ key: -1 })

/** Drop the session's selection (the touch selection's bar closed). */
export function clearTermSelection(key: number) {
  live.get(key)?.term.clearSelection()
}

/** Select the whole buffer of a session. */
export function selectAllIn(key: number) {
  live.get(key)?.term.selectAll()
}

/** Keys back to a session's terminal (after its menu closes). */
export function focusTerm(key: number) {
  live.get(key)?.term.focus()
}

/** A paste of several lines that waits for the user (`PasteAsk`): its tab and text. */
export const pasteAsk = $state({ key: -1, text: '' })
/** Pastes going line by line, by tab: lines sent of all (`pacedPaste`). */
export const pasteJobs = $state<Record<number, { id: number; done: number; total: number }>>({})
let pasteSeq = 0

/** Whether a paste would run its lines as they come: several lines, and the program (a shell
 *  without bracketed paste: busybox ash on OpenWrt, network devices, older shells) did not ask
 *  to get a paste whole. A program that asks keeps the lines until Enter. */
export function pasteRuns(key: number, text: string): boolean {
  const term = live.get(key)?.term
  if (!term || term.modes.bracketedPasteMode || term.buffer.active.type !== 'normal') return false
  return /[\r\n]/.test(text.replace(/[\r\n]+$/, ''))
}

/**
 * Paste into a session (Ctrl+V, the menus, the key row, the phone keyboard). Bracketed when the
 * program asks, as xterm pastes. Otherwise several lines run one by one: each waits for the
 * shell's prompt, as typed by hand — sent at once, a shell that drops what was typed ahead
 * (busybox ash) ran only the first. Asked first, unless turned off.
 */
export function pasteInto(key: number, text: string, asked = false) {
  const l = live.get(key)
  if (!l || !text || pasteJobs[key]) return
  phoneResets.get(key)?.()
  if (!pasteRuns(key, text)) {
    l.term.paste(text)
    l.term.focus()
    return
  }
  if (ui.pasteAsk && !asked) {
    pasteAsk.key = key
    pasteAsk.text = text
    return
  }
  void pacedPaste(key, l, text)
}

/** Stop a paste going line by line: the lines not sent yet stay unsent. */
export function cancelPaste(key: number) {
  delete pasteJobs[key]
  live.get(key)?.term.focus()
}

async function pacedPaste(key: number, l: Live, text: string) {
  const lines = text.replace(/\r\n?/g, '\n').split('\n')
  // A last line without its line break is typed, not run.
  if (lines.at(-1) === '') lines.pop()
  const ends = /[\r\n]$/.test(text)
  const id = ++pasteSeq
  const total = lines.length
  pasteJobs[key] = { id, done: 0, total }
  const mine = () => pasteJobs[key]?.id === id
  // The prompt the paste starts at, by its end ("# ", "$ "): the shell is ready again when its
  // line ends so once more.
  const prompt = cursorRow(l).slice(-2)
  l.term.scrollToBottom()
  for (let i = 0; i < lines.length; i++) {
    if (!mine() || live.get(key) !== l || l.id === undefined) break
    const last = i === total - 1
    input(key, lines[i] + (!last || ends ? '\r' : ''))
    pasteJobs[key].done = i + 1
    if (!last) await shellReady(l, prompt)
  }
  if (mine()) delete pasteJobs[key]
  l.term.focus()
}

/** The cursor's row up to the cursor. */
function cursorRow(l: Live): string {
  const b = l.term.buffer.active
  return (b.getLine(b.baseY + b.cursorY)?.translateToString(false) ?? '').slice(0, b.cursorX)
}

/** After a line was sent: its output came and the prompt is back (or a long quiet spell: a
 *  prompt that changed, a program asking something). */
async function shellReady(l: Live, prompt: string) {
  const sent = Date.now()
  for (;;) {
    await new Promise((r) => setTimeout(r, 40))
    const now = Date.now()
    const out = l.lastOutput ?? 0
    const quiet = now - Math.max(out, sent)
    const b = l.term.buffer.active
    const rest = (b.getLine(b.baseY + b.cursorY)?.translateToString(true) ?? '').length <= b.cursorX
    if (out > sent && prompt.trim() && rest && cursorRow(l).endsWith(prompt) && quiet >= 60) return
    if (quiet >= 1000 || now - sent > 120_000 || l.id === undefined) return
  }
}

/** Where the hint list goes in its terminal's frame: at the cursor, under its line, or over it in
 *  the frame's lower half; undefined when the cursor is not on screen (scrolled back). */
export function listAt(key: number): { left: number; top?: number; bottom?: number } | undefined {
  const l = live.get(key)
  const screen = l?.el.querySelector('.xterm-screen')
  const frame = l?.el.closest('.term-frame')
  if (!l || !screen || !frame) return
  const [s, f] = [screen.getBoundingClientRect(), frame.getBoundingClientRect()]
  const b = l.term.buffer.active
  const row = b.baseY + b.cursorY - b.viewportY
  if (row < 0 || row >= l.term.rows) return
  const [w, h] = [s.width / l.term.cols, s.height / l.term.rows]
  const left = Math.max(12, Math.min(s.left - f.left + b.cursorX * w, f.width - 332))
  const y = s.top - f.top + row * h
  return y > f.height / 2 ? { left, bottom: f.height - y } : { left, top: y + h }
}

/** A command picked from the hint list (by mouse). */
export function pickHint(key: number, item: Item) {
  const l = live.get(key)
  if (!l) return
  pick(l.hints, item, (text) => send(key, text))
  l.term.focus()
}

/** Type text into a session (a snippet); false if it is not connected. */
export function typeInto(key: number, text: string): boolean {
  const l = live.get(key)
  if (l?.id === undefined) return false
  send(key, text)
  // A snippet with a line break runs at once; either way the line is no longer what was typed.
  l.hints.line = /[\r\n]$/.test(text) ? '' : null
  l.term.focus()
  return true
}

// One write in flight per terminal, the rest batched behind it: keystrokes arrive in order.
function send(key: number, data: string) {
  const l = live.get(key)
  if (!l || l.id === undefined) return
  // Scrolled back in tmux: typing goes to the program again, so copy mode is left first.
  const pane = tab(key)?.tmuxPane
  if (l.scrolled && pane) {
    l.scrolled = false
    // Rows still waiting would only scroll away from what is typed.
    l.pendingScroll = 0
    const id = l.id
    l.hold = (l.scrollChain ?? Promise.resolve()).then(() => api.tmuxScroll(id, pane.pane_id, 0)).catch(() => {})
  }
  l.queue += data
  if (!l.writing) flush(l)
}

async function flush(l: Live) {
  l.writing = true
  if (l.hold) {
    const h = l.hold
    await h
    if (l.hold === h) l.hold = undefined
  }
  while (l.queue && l.id !== undefined) {
    const chunk = l.queue
    l.queue = ''
    try {
      await api.writeTerminal(l.id, chunk)
    } catch {
      l.queue = '' // the terminal ended; its closed event tells the user
    }
  }
  l.writing = false
}

export async function closeSession(key: number) {
  const u = unsaved(key)
  if (u.length && !(await confirm(t('tabs.unsavedTitle'), t('lock.unsaved', { files: u.join(', ') }), t('tabs.closeAnyway')))) return
  dropPane(key)
  cancelWake(key)
  const l = live.get(key)
  clearTimeout(l?.retry)
  live.delete(key)
  termPlaces.delete(key)
  sizing.delete(key)
  delete heldScreens[key]
  osc52Refused.delete(key)
  phoneResets.delete(key)
  if (l?.id !== undefined) api.closeTerminal(l.id).catch(() => {})
  l?.term.dispose()
  const i = sessions.tabs.findIndex((x) => x.key === key)
  if (i < 0) return
  const [gone] = sessions.tabs.splice(i, 1)
  if (gone.acpId !== undefined) {
    const aid = gone.acpId
    dropNotice(`${gone.host.id}::acp:${aid}`)
    const idx = acpSessions.findIndex((a) => a.acpId === aid)
    if (idx >= 0) acpSessions.splice(idx, 1)
    api.acpClose(aid).catch(() => {})
    // If the user explicitly closed the last active ACP on this host, clear sticky ACP mode.
    if (!acpSessions.some((a) => a.hostId === gone.host.id && !a.closed)) {
      const pref = readHostView(gone.host.id)
      if (pref?.mode === 'acp') {
        saveHostView(gone.host.id, { mode: undefined, view: undefined, paneId: undefined, sessionName: undefined })
      }
    }
  } else {
    // Closing a tmux/CLI tab NEVER kills active ACP sessions (Rust keeps their SSH transport alive!).
    const fallbackSsh = sessions.tabs.find((x) => x.host.id === gone.host.id && x.acpId === undefined && x.state !== 'closed')
    for (const dep of sessions.tabs.filter((x) => x.sshParentKey === key)) {
      dep.sshParentKey = fallbackSsh?.key
    }
  }
  // A tab closes with its panes; a pane leaves its tab (and the focus goes back to the tab).
  for (const p of sessions.tabs.filter((x) => x.parent === key)) await closeSession(p.key)
  if (gone.parent !== undefined) {
    if (sessions.focus === key) sessions.focus = gone.parent
    return
  }
  if (sessions.active === key) {
    const tops = sessions.tabs.filter((x) => x.parent === undefined && !x.draft)
    sessions.active = tops[Math.min(i, tops.length - 1)]?.key ?? tops.at(-1)?.key ?? 0
    sessions.focus = sessions.active
    if (!sessions.active && ui.screen === 'session') ui.screen = 'hosts'
  }
  // A hidden connection kept for this ACP session goes with it.
  if (gone.acpId !== undefined) sweepDrafts()
}

/** Every connection to a host closed (its tabs, ACP ones included; a draft too). */
/** Close every connection of a host; asked first when there are several. */
export async function closeHostConnections(hostId: string) {
  const open = connectionsOf(hostId)
  if (open.length > 1) {
    const names = open.map((x) => connectionLabel(x)).join(', ')
    if (!(await confirm(t('host.closeAskTitle', { host: open[0].host.name }), t('host.closeAskText', { n: open.length, names }), t('host.closeConnections', { n: open.length })))) return
  }
  for (const x of sessions.tabs.filter((y) => y.host.id === hostId && y.parent === undefined && y.acpId !== undefined)) await closeSession(x.key)
  for (const x of sessions.tabs.filter((y) => y.host.id === hostId && y.parent === undefined)) await closeSession(x.key)
}

/** A host's open connections, as the tab strip shows them (no drafts, no panes). */
export const connectionsOf = (hostId: string) => sessions.tabs.filter((x) => x.host.id === hostId && x.parent === undefined && !x.draft)

/** Lock the vault: every session, file connection and editor ends (unsaved edits after asking). */
export async function lockVault() {
  const u = unsaved()
  if (u.length && !(await confirm(t('lock.unsavedTitle'), t('lock.unsaved', { files: u.join(', ') }), t('lock')))) return
  launch.quickUnlock = false
  saveWaitingChats()
  forgetAll()
  forgetDraftSecrets()
  // Agent chats go to their encrypted file while the vault is still open, then out of memory.
  await flushAgentStore()
  await api.lock().catch(() => {})
  wipeAgentStore()
  dropAllAttachments()
  ui.screen = 'unlock'
}

/** The core locked the vault by itself (a phone, some time in the background): the window follows. */
export function lockedByCore() {
  launch.quickUnlock = true
  forgetAll()
  forgetDraftSecrets()
  wipeAgentStore()
  dropAllAttachments()
  ui.screen = 'unlock'
}

/** Every connection ended at once (phones: "Disconnect all" in the notification); the vault stays open. */
export function disconnectedByCore() {
  forgetAll()
  if (['session', 'files', 'editor'].includes(ui.screen)) ui.screen = 'hosts'
}

function forgetAll() {
  for (const a of acpSessions) {
    api.acpClose(a.acpId).catch(() => {})
  }
  acpSessions.length = 0
  agentNotices.list = []
  for (const l of live.values()) {
    clearTimeout(l.retry)
    l.term.dispose()
  }
  live.clear()
  sessions.tabs = []
  sessions.active = 0
  sessions.focus = 0
  dropAllFiles()
}

// ---- Phase 1: OSC 7501, Agent State Notifications, Deep-Link & Seamless CLI Sync ----
const lastAgentStates = new Map<string, AgentState>()
const lastAlertAt = new Map<string, number>()
/** Agents seen at work since they last finished: «done» after a pause (working → idle → done) is
 *  still a finish to tell. */
const workedSince = new Set<string>()
/** Whether a state is one to post (Settings: the alerts on and this kind of them). */
const alertOn = (next: AgentState) => ui.agentAlerts && ui.alertKinds[next === 'blocked' ? 'blocked' : next === 'error' ? 'error' : 'done']

/** OSC 7501 `msg`/`title` are base64 UTF-8 (herdr-core); older raw text is kept as it is. */
function oscText(v: string): string {
  if (v.length % 4 === 0 && /^[A-Za-z0-9+/]+={0,2}$/.test(v)) {
    try {
      const bytes = Uint8Array.from(atob(v), (c) => c.charCodeAt(0))
      const s = new TextDecoder('utf-8', { fatal: true }).decode(bytes)
      if (s.trim() && !/[\u0000-\u001f\u007f]/.test(s)) return s
    } catch {
      // not base64 text
    }
  }
  return v
}

export function parseOsc7501(data: string): { state?: AgentState; msg?: string } {
  const out: { state?: AgentState; msg?: string } = {}
  let title = ''
  for (const part of data.split(/[:;]/)) {
    const eq = part.indexOf('=')
    if (eq < 0) continue
    const k = part.slice(0, eq).trim().toLowerCase()
    const v = part.slice(eq + 1).trim()
    if (k === 'state' || k === 'status') {
      const low = v.toLowerCase()
      if (['blocked', 'waiting', 'attention', 'needs_input'].includes(low)) out.state = 'blocked'
      else if (['working', 'running', 'busy', 'thinking'].includes(low)) out.state = 'working'
      else if (['done', 'finished', 'completed'].includes(low)) out.state = 'done'
      else if (['error', 'failed'].includes(low)) out.state = 'error'
      else if (['idle', 'ready'].includes(low)) out.state = 'idle'
    } else if ((k === 'msg' || k === 'message' || k === 'reason') && v) {
      out.msg = oscText(v)
    } else if (k === 'title' && v) {
      title = oscText(v)
    }
  }
  if (!out.msg && title) out.msg = title
  return out
}

function handleOsc7501(key: number, data: string): boolean {
  const x = tab(key)
  if (!x || x.host.id === LOCAL) return true
  const parsed = parseOsc7501(data)
  if (!parsed.state) return true
  const p = x.tmuxPane ?? x.tmuxPanes?.[0]
  if (p) {
    p.state = parsed.state
    p.state_source = 'osc7501'
    if (parsed.msg) {
      p.state_reason = parsed.msg
      p.preview = parsed.msg
    }
    reportAgentState(x.host.id, x.host.name, p, parsed.state, parsed.msg ?? '')
  }
  return true
}

export function reportAgentState(
  hostId: string,
  hostName: string,
  pane: TmuxPane,
  next: AgentState,
  detail = '',
) {
  const k = `${hostId}::${pane.pane_id}`
  const prev = lastAgentStates.get(k)
  lastAgentStates.set(k, next)

  for (const x of sessions.tabs) {
    if (x.host.id !== hostId) continue
    if (x.tmuxPane?.pane_id === pane.pane_id) {
      x.tmuxPane.state = next
      if (detail) x.tmuxPane.state_reason = detail
    }
    const found = x.tmuxPanes?.find((item) => item.pane_id === pane.pane_id)
    if (found) {
      found.state = next
      if (detail) found.state_reason = detail
    }
  }

  const urgent = (next === 'blocked' || next === 'error') && prev !== next
  const finished = next === 'done' && prev !== 'done' && (prev === 'working' || workedSince.has(k))
  if (next === 'working') workedSince.add(k)
  if (next === 'done' || next === 'error') workedSince.delete(k)
  // Back to work, or answered: its notice in the menu has done its job.
  if (next === 'working' || next === 'idle') dropNotice(`${hostId}::${pane.pane_id}`)
  if (!urgent && !finished) return

  const activeTab = sessions.tabs.find((x) => x.key === sessions.active)
  const viewingSamePane =
    typeof document !== 'undefined' &&
    document.visibilityState === 'visible' &&
    ui.screen === 'session' &&
    activeTab?.host.id === hostId &&
    activeTab?.tmuxPane?.pane_id === pane.pane_id &&
    !activeTab.choosingSession
  if (viewingSamePane) return
  pushNotice({
    id: k, hostId, hostName, paneId: pane.pane_id, label: pane.session_name || pane.agent_label, agent: pane.agent, state: next,
    text: (detail || pane.preview || '').replace(/\s+/g, ' ').trim().slice(0, 140), at: Date.now(),
  })
  if (!alertOn(next)) return

  // Per state: «done» right after «waits for an answer» is news too.
  const now = Date.now()
  if (now - (lastAlertAt.get(`${k}:${next}`) ?? 0) < 12_000) return
  lastAlertAt.set(`${k}:${next}`, now)

  const titleKey =
    next === 'blocked' ? 'notify.blockedTitle' : next === 'error' ? 'notify.errorTitle' : 'notify.doneTitle'
  const title = t(titleKey, { agent: pane.agent_label, host: hostName })
  const body = (detail || pane.preview || paneTarget(pane)).slice(0, 180)

  api.notifyAgent(hostId, pane.pane_id, title, body, next).catch(() => {})
  if (!mobile && typeof Notification !== 'undefined' && Notification.permission === 'granted') {
    try {
      const n = new Notification(title, { body })
      n.onclick = () => openAgentTarget(hostId, pane.pane_id)
    } catch {
      // ignore web notification errors
    }
  }
}

/** What an agent asked for or finished, kept in the side menu until opened or dismissed. */
export interface AgentNotice {
  id: string
  hostId: string
  hostName: string
  /** A tmux pane id, or `acp:<id>` (openAgentTarget). */
  paneId: string
  label: string
  agent: AgentKind
  state: AgentState
  text: string
  at: number
}
export const agentNotices = $state<{ list: AgentNotice[] }>({ list: [] })
function pushNotice(n: AgentNotice) {
  agentNotices.list = [n, ...agentNotices.list.filter((x) => x.id !== n.id)].slice(0, 20)
}
export function dropNotice(id: string) {
  if (agentNotices.list.some((x) => x.id === id)) agentNotices.list = agentNotices.list.filter((x) => x.id !== id)
}
/** To the agent a notice is about (and the notice goes). */
export function openNotice(n: AgentNotice): boolean {
  dropNotice(n.id)
  return openAgentTarget(n.hostId, n.paneId)
}

export function inboxAttentionCount(): number {
  const seen = new Set<string>()
  let count = 0
  for (const a of acpSessions) {
    if (a.closed) continue
    if (a.state === 'blocked' || a.state === 'error') count++
  }
  for (const x of sessions.tabs) {
    if (x.host.id === LOCAL || x.acpId !== undefined) continue
    for (const p of x.tmuxPanes ?? []) {
      const key = `${x.host.id}::${p.pane_id}`
      if (seen.has(key)) continue
      seen.add(key)
      if (p.state === 'blocked' || p.state === 'error') count++
    }
  }
  return count
}

export function openAgentTarget(hostId: string, paneId: string) {
  if (paneId.startsWith('acp:')) {
    const aid = Number(paneId.slice(4))
    if (!Number.isNaN(aid)) return focusAcpSession(aid)
  }
  // A tab already showing that pane: just to it.
  const showing = sessions.tabs.find((x) => x.host.id === hostId && x.acpId === undefined && !x.draft && !x.choosingSession && x.tmuxPane?.pane_id === paneId)
  if (showing) {
    dropNotice(`${hostId}::${paneId}`)
    sessions.active = showing.parent ?? showing.key
    sessions.focus = showing.key
    ui.screen = 'session'
    return true
  }
  // Else a tab of its own, so the one the user has (a shell, another agent) stays as it is; a
  // session menu (or a draft) takes it in place.
  const menuTab = sessions.tabs.find((x) => x.host.id === hostId && x.parent === undefined && x.acpId === undefined && x.choosingSession)
  const any = sessions.tabs.find((x) => x.host.id === hostId && x.acpId === undefined && x.tmuxPanes?.some((p) => p.pane_id === paneId))
  const pane = (menuTab ?? any)?.tmuxPanes?.find((p) => p.pane_id === paneId)
  if (!menuTab && any && pane && !prefersChat(readHostView(hostId))) {
    dropNotice(`${hostId}::${paneId}`)
    openAgentSession(any.host, pane)
    return true
  }
  const existing =
    menuTab ??
    sessions.tabs.find((x) => x.host.id === hostId && x.parent === undefined && x.acpId === undefined && !x.draft) ??
    sessions.tabs.find((x) => x.host.id === hostId && x.parent === undefined && x.acpId === undefined)
  if (existing) {
    commit(existing)
    dropNotice(`${hostId}::${paneId}`)
    const found = existing.tmuxPanes?.find((p) => p.pane_id === paneId)
    // The agent's TUI unless the chat (beta) was chosen for this host.
    const chat = prefersChat(readHostView(hostId)) || !found
    if (found) existing.tmuxPane = found
    existing.choosingSession = false
    existing.view = chat ? 'chat' : 'cli'
    saveHostView(existing.host.id, { mode: 'tmux', view: existing.view, sessionName: found?.session_name, paneId: found?.pane_id ?? paneId })
    if (!chat) void syncCliToPane(existing.key, found)
    sessions.active = existing.key
    sessions.focus = existing.key
    ui.screen = 'session'
    return true
  }
  return false
}

const lastCliAttach = new Map<number, number>()

export async function syncCliToPane(key: number, pane?: TmuxPane) {
  const x = tab(key)
  if (!x || !pane || x.host.id === LOCAL) return
  // The connection is down (or coming up): go in once it is (onHostConnected).
  if (x.state !== 'open') return void (x.attachOnOpen = true)
  const id = terminalIdOf(key)
  if (id === undefined) return
  const term = live.get(key)?.term
  if (!term) return

  // 1. If THIS SSH PTY is sitting in the NORMAL screen buffer (plain shell like `root@host:~#`),
  //    attach THIS PTY directly to the target tmux session/window/pane!
  //    (Do NOT let another computer's attached tmux client hijack this check!)
  if (term.buffer.active.type === 'normal') {
    const now = Date.now()
    if (now - (lastCliAttach.get(key) ?? 0) < 1200) return
    lastCliAttach.set(key, now)
    send(key, tmuxAttachCmd(pane))
    const l = live.get(key)
    if (l) l.inTmux = true
    return
  }
  // A herdr terminal has no out-of-band switch: `hc attach` above is the only way in.
  if (isHerdrPane(pane)) return

  // 2. THIS SSH PTY is already in the ALTERNATE screen buffer (inside tmux / TUI).
  //    NEVER write to PTY stdin! Switch ONLY our own tmux client out-of-band over SSH exec.
  try {
    await api.tmuxFocusClient(id, pane.session_name, pane.window_index, pane.pane_id, term.cols, term.rows)
  } catch {
    // ignore if non-tmux alternate-screen app
  }
}


// ---- Phase 2: Global Persistent ACP Sessions (survive Editor, Back, Inbox, Tab switching) ----

export interface AcpPermState {
  requestId: string
  title: string
  description: string
  options: AcpPermissionOption[]
}

export interface AcpQuestionState {
  requestId: string
  questions: AcpQuestionItem[]
}

/** A command the agent left running in the background. */
export interface AcpTask {
  id: string
  name: string
  /** running, stopping */
  state: string
}

/** How `startAcpSession` opens a chat beside its folder. */
export interface AcpStartHow {
  /** Copy this chat, up to `cursor` when given; it stays as it is. */
  fork?: AcpLiveSession
  cursor?: string
  dirs?: string[]
  sandbox?: boolean
  skipPermissions?: boolean
  /** Left in the new chat's composer. */
  draft?: string
  /** The same chat, its agent started again: with this one's model and effort, and in `mode`. */
  again?: AcpLiveSession
  mode?: string
}

export interface AcpLiveSession {
  acpId: number
  tabKey: number
  sshParentKey?: number
  originTermId: number
  hostId: string
  hostName: string
  sessionId: string
  agent: AgentKind
  label: string
  cwd: string
  title: string
  state: AgentState
  stateReason: string
  busy: boolean
  closed: boolean
  /** The connection went but the agent goes on on the host: joined again by `reattachAcp`. */
  detached?: boolean
  /** A turn another device asked for is under way (`turn_started`): messages written here wait
   *  in the queue for its end, as for a turn of this device's. */
  othersTurn?: boolean
  /** Joined from another device: its conversation so far is coming (until `ready`); nothing in it
   *  is news to notify about. */
  replaying?: boolean
  /** The agent's folder on the host (`AcpStarted.keep`). */
  keep?: string
  /** The last point of the agent's output its whole conversation was shown at (kept with it). */
  checkpoint?: AcpCheckpoint
  /** Joined from a checkpoint: what came before the kept messages was not read. */
  partial?: boolean
  closedReason: string
  error: string
  messages: ChatMessage[]
  perm: AcpPermState | null
  question: AcpQuestionState | null
  models: ModelOption[]
  currentModel: string
  /** How hard the model thinks (the agent's `thought_level` option): its levels, none when the
   *  agent has no such option, and the one in use (an id of them). */
  efforts: ModelOption[]
  currentEffort: string
  /** The agent's other options (its permission mode first) and its slash commands. */
  options: AcpOption[]
  commands: AcpCommand[]
  /** It takes messages into its running turn: «Now» does not stop it. */
  canSteer?: boolean
  features?: AcpFeatures
  goal?: AcpGoal | null
  tasks: AcpTask[]
  /** Said once over a chat just opened (a copy: what stayed as it was). */
  note?: string
  usageUsed: number
  usageSize: number
  /** The agent's plan (to-do list), as it last sent it. */
  plan: PlanEntry[]
  /** Messages written while the agent works: sent one by one as each turn ends. */
  queue: QueuedPrompt[]
  /** "Send now": the turn is being stopped so the first queued message goes next. */
  sendingNow: boolean
  /** A prompt of ours awaits its answer: only that answer (`turn_done`) ends the turn. */
  prompting?: boolean
  /** The agent works with no prompt of ours (it answers a background task that finished):
   *  no answer will come, so a quiet spell ends it (see `ownWorkQuiet`). */
  ownWork?: boolean
}

/** Whether a message written now waits in the queue: only while a prompt of ours runs. When the
 *  agent works on its own, a message goes at once — the agent takes it into that work — and
 *  waiting for a turn end that never comes left it queued for good. */
export function acpQueues(s: AcpLiveSession | null | undefined): boolean {
  return !!s?.busy && (!!s.prompting || !!s.othersTurn)
}

export interface QueuedPrompt {
  id: string
  /** What the chat shows (the user's text); the payload adds the attached files' paths. */
  text: string
  payload: string
  images?: AcpImage[]
}

export const acpSessions = $state<AcpLiveSession[]>([])

/** What a tab is called, its own name first: the session (tmux session, ACP session title), and
 *  what it is (`sub`: the agent, ACP); the host is the group the tab is in. */
export function tabTitle(x: Tab): { name: string; sub: string } {
  const acp = acpSessionOf(x.acpId)
  // As its card and the side menu call it: the session's title, else its folder; the agent under it
  // (a «Claude Code» tab read as the agent, not the work).
  if (acp) {
    const folder = acp.cwd.replace(/\/+$/, '').split('/').pop() ?? ''
    const name = acp.title || (folder && folder !== '~' ? folder : '') || acp.label
    return { name, sub: name === acp.label ? 'ACP' : `ACP · ${acp.label}` }
  }
  if (x.tmuxPane && !x.choosingSession) return { name: x.tmuxPane.session_name, sub: x.tmuxPane.agent_label }
  return { name: x.host.name, sub: '' }
}

/** A connection's short name in lists and menus: its session (tmux, ACP), else the shell or the menu. */
export function connectionLabel(x: Tab): string {
  const title = tabTitle(x)
  if (title.name !== x.host.name) return title.name
  return x.view === 'chat' && x.host.id !== LOCAL ? t('tabs.choosing') : t('tabs.shell')
}

export function acpSessionOf(acpId: number | undefined): AcpLiveSession | undefined {
  if (acpId === undefined) return undefined
  return acpSessions.find((s) => s.acpId === acpId)
}

export function acpSessionsForHost(hostId: string): AcpLiveSession[] {
  return acpSessions.filter((s) => s.hostId === hostId && !s.closed)
}

const acpSaveTimers = new Map<number, ReturnType<typeof setTimeout>>()

/** The agent message the next step (thinking, a tool call) goes in: the last one, unless it already
 *  has text, so steps and text stay in the order they came (text after them goes in this one). */
function stepMessage(s: AcpLiveSession): ChatMessage {
  const last = s.messages.at(-1)
  if (last?.role === 'agent' && !last.text) return last
  const fresh: ChatMessage = { id: `acp-${Date.now()}-${s.messages.length}`, role: 'agent', text: '', tools: [], timestamp: Date.now() }
  s.messages.push(fresh)
  return fresh
}

/** In place, as every change of a chat's messages: a new array per chunk of a long conversation
 *  was quadratic (and its reading on joining took minutes). */
function setLast(s: AcpLiveSession, m: ChatMessage) {
  s.messages[s.messages.length - 1] = m
}

/** Thinking that goes on into a tool call or text has ended. */
function endThinking(tools: ToolBlock[]) {
  const prev = tools.at(-1)
  if (prev?.kind === 'thinking' && prev.endedAt === undefined) tools[tools.length - 1] = { ...prev, endedAt: Date.now() }
}

/** What is kept of a chat (`saveAcpHistory`). */
function acpEntry(s: AcpLiveSession) {
  return {
    hostId: s.hostId,
    sessionId: s.sessionId,
    agent: s.agent,
    label: s.label,
    cwd: s.cwd,
    title: s.title || undefined,
    messages: $state.snapshot(s.messages) as ChatMessage[],
    checkpoint: s.checkpoint,
  }
}

function persistAcpHistory(s: AcpLiveSession, immediate = false) {
  if (flushing || !s.hostId || !s.sessionId || s.messages.length === 0) return
  const prev = acpSaveTimers.get(s.acpId)
  if (immediate) {
    if (prev !== undefined) {
      clearTimeout(prev)
      acpSaveTimers.delete(s.acpId)
    }
    saveAcpHistory(acpEntry(s))
    return
  }
  if (prev !== undefined) return
  acpSaveTimers.set(
    s.acpId,
    setTimeout(() => {
      acpSaveTimers.delete(s.acpId)
      saveAcpHistory(acpEntry(s))
    }, CHAT_SAVE_MS),
  )
}

/** A chat being written is saved this often, and at the end of each turn: every save writes all the
 *  chats kept, encrypted, anew (the host has the conversation too). */
const CHAT_SAVE_MS = 15_000

/** Save now the chats that wait for it (the window goes out of sight or closes, the vault locks). */
export function saveWaitingChats() {
  for (const id of [...acpSaveTimers.keys()]) {
    const s = acpSessions.find((x) => x.acpId === id)
    if (s) persistAcpHistory(s, true)
  }
}
if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'hidden') return
    saveWaitingChats()
    void flushAgentStore()
  })
}

function notifyAcpState(s: AcpLiveSession, next: AgentState, detail: string) {
  if (s.replaying) return
  const activeTab = sessions.tabs.find((x) => x.key === sessions.active)
  const viewingSame =
    typeof document !== 'undefined' &&
    document.visibilityState === 'visible' &&
    ui.screen === 'session' &&
    activeTab?.acpId === s.acpId
  if (viewingSame) return
  pushNotice({
    id: `${s.hostId}::acp:${s.acpId}`, hostId: s.hostId, hostName: s.hostName, paneId: `acp:${s.acpId}`, label: s.title || s.label, agent: s.agent,
    state: next, text: (detail || '').replace(/[*_`~#]+/g, '').replace(/\s+/g, ' ').trim().slice(0, 140), at: Date.now(),
  })
  if (!alertOn(next)) return
  const titleKey =
    next === 'blocked' ? 'notify.blockedTitle' : next === 'error' ? 'notify.errorTitle' : 'notify.doneTitle'
  const title = t(titleKey, { agent: s.label, host: s.hostName })
  const body = (detail || s.title || s.cwd).slice(0, 180)
  api.notifyAgent(s.hostId, `acp:${s.acpId}`, title, body, next).catch(() => {})
}

/** No output for this long ends the agent's own work (none of its steps still running). */
const OWN_WORK_QUIET_MS = 8000
/** Out of sight the core sends its output every 5 s only (`Pace::chunks`): a pause looks longer. */
const ownWorkQuietMs = () => OWN_WORK_QUIET_MS + (document.visibilityState === 'hidden' ? 6000 : 0)
const ownWorkTimers = new Map<number, ReturnType<typeof setTimeout>>()

/** The agent's output came: it works. With no prompt of ours that is its own work, and nothing
 *  but quiet will say it ended. */
function agentWorks(s: AcpLiveSession) {
  if (s.replaying) return
  s.busy = true
  if (s.state !== 'blocked') s.state = 'working'
  if (s.prompting) return
  s.ownWork = true
  clearTimeout(ownWorkTimers.get(s.acpId))
  ownWorkTimers.set(
    s.acpId,
    setTimeout(() => ownWorkQuiet(s.acpId), ownWorkQuietMs()),
  )
}

function ownWorkQuiet(acpId: number) {
  ownWorkTimers.delete(acpId)
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s || !s.ownWork || s.prompting || s.closed) return
  // A step still running or a permission to give: the work goes on; look again later.
  const last = s.messages.at(-1)
  const running = last?.role === 'agent' && last.tools.some((x) => x.kind === 'tool' && x.endedAt === undefined)
  if (running || s.perm) {
    ownWorkTimers.set(acpId, setTimeout(() => ownWorkQuiet(acpId), ownWorkQuietMs()))
    return
  }
  turnEnded(s, 'end_turn')
}

/** The turn is over: its answer came, the agent's own work went quiet, or it was stopped. */
function turnEnded(s: AcpLiveSession, stopReason: string) {
  const wasWorking = s.busy
  s.busy = false
  s.prompting = false
  s.othersTurn = false
  s.ownWork = false
  clearTimeout(ownWorkTimers.get(s.acpId))
  ownWorkTimers.delete(s.acpId)
  // The last messages: a step may run on before a message taken into the turn.
  for (let i = s.messages.length - 1; i >= Math.max(0, s.messages.length - 8); i--) {
    const m = s.messages[i]
    if (m.role !== 'agent' || !m.tools.some((x) => x.endedAt === undefined)) continue
    const now = Date.now()
    s.messages[i] = { ...m, tools: m.tools.map((x) => (x.endedAt === undefined ? { ...x, endedAt: now } : x)) }
  }
  s.perm = null
  if (s.question) {
    s.state = 'blocked'
  } else {
    s.state = 'done'
    s.stateReason = ''
    if (wasWorking) notifyAcpState(s, 'done', s.messages.at(-1)?.text.slice(0, 120) || '')
  }
  persistAcpHistory(s, true)
  // The next queued message: after a turn that ended by itself, or one stopped to send it now
  // (a turn the user stopped keeps the queue, as does a question to answer first).
  const now = s.sendingNow
  s.sendingNow = false
  if (s.queue.length && !s.question && (stopReason !== 'cancelled' || now)) void sendQueued(s)
}

/** The summary an agent goes on from after compacting its context (Claude Code sends it as the
 *  user's message): a message of its own, shown folded. */
export function isCompaction(text: string): boolean {
  return /^\s*This session is being continued from a previous conversation/.test(text)
}

/** What comes while a chat's past is read (`replaying`: a joined agent's output, a resumed one's
 *  `session/load`): kept, and built on a plain copy of the chat when `ready` (or an event that
 *  needs the chat as it is) comes — one change on screen instead of one per chunk. */
const replayBufs = new Map<number, AcpEvent[]>()
/** What the past is built on: the messages as they were at the checkpoint joined from, else none
 *  (it is merged with the kept copy at `ready`). The chat shows the kept copy meanwhile. */
const replayBase = new Map<number, ChatMessage[]>()
// A question is read in its place among the past: an answer after it (a message of the user's) then
// takes it away. Applied at once, it stayed on every opening of the chat.
const LIVE_ONLY = new Set<AcpEvent['type']>(['ready', 'closed', 'detached', 'attached', 'error', 'permission_request'])
let flushing = false

function handleAcpEvent(ev: AcpEvent) {
  const s = acpSessions.find((x) => x.acpId === ev.acp_id)
  if (!s) return
  if (s.replaying && !LIVE_ONLY.has(ev.type)) {
    let buf = replayBufs.get(s.acpId)
    if (!buf) replayBufs.set(s.acpId, (buf = []))
    buf.push(ev)
    return
  }
  flushReplay(s)
  applyAcpEvent(s, ev)
}

function flushReplay(s: AcpLiveSession) {
  const evs = replayBufs.get(s.acpId)
  replayBufs.delete(s.acpId)
  if (!evs?.length) return
  const p: AcpLiveSession = { ...s, messages: replayBase.get(s.acpId) ?? [] }
  replayBase.delete(s.acpId)
  flushing = true
  try {
    for (const ev of evs) applyAcpEvent(p, ev)
  } finally {
    flushing = false
  }
  for (const k of Object.keys(p) as (keyof AcpLiveSession)[]) {
    if (k === 'messages' || p[k] !== s[k]) (s as unknown as Record<string, unknown>)[k] = p[k]
  }
}

function applyAcpEvent(s: AcpLiveSession, ev: AcpEvent) {
  if (ev.type === 'checkpoint') {
    const last = s.messages.at(-1)
    if (s.keep && last) {
      s.checkpoint = { keep: s.keep, offset: ev.offset, count: s.messages.length, last: $state.snapshot(last) as ChatMessage }
      persistAcpHistory(s, true)
    }
    return
  }

  if (ev.type === 'ready') {
    s.sessionId = ev.session_id || s.sessionId
    s.label = ev.label || s.label
    s.cwd = ev.cwd || s.cwd
    // Always end any history-replay streaming state once Ready arrives!
    s.replaying = false
    replayBase.delete(s.acpId)
    s.busy = false
    s.ownWork = false
    clearTimeout(ownWorkTimers.get(s.acpId))
    s.state = s.question ? 'blocked' : 'idle'
    if (ev.models && ev.models.length > 0) s.models = ev.models
    if (ev.current_model) s.currentModel = s.models.find((m) => m.id === ev.current_model)?.label || ev.current_model
    if (ev.effort) applyEffort(s, ev.effort)
    saveHostView(s.hostId, {
      mode: 'acp',
      acpAgent: ev.agent,
      acpLabel: s.label,
      acpCwd: s.cwd,
      acpSessionId: s.sessionId,
      acpTitle: s.title || undefined,
    })
    const cached = loadAcpHistory(s.hostId, s.sessionId)
    if (cached.length > 0 || s.messages.length > 0) {
      s.messages = mergeAcpReplay(cached, s.messages)
      persistAcpHistory(s, true)
    }
    if (wants.has(s.acpId)) queueMicrotask(() => void applyWants(s.acpId))
    try {
      localStorage.setItem(`omnimea.acpSession.v1.${s.hostId}.${ev.agent}`, s.sessionId)
    } catch {
      // ignore storage errors
    }
    return
  }

  if (ev.type === 'session_title') {
    if (ev.title) {
      s.title = ev.title
      saveHostView(s.hostId, { mode: 'acp', acpTitle: ev.title })
    }
    return
  }

  if (ev.type === 'user_message_chunk') {
    // A message after the agent's question answers it (as the question card does, or typed).
    if (s.question) {
      s.question = null
      if (s.state === 'blocked' && !s.perm) s.state = s.busy ? 'working' : 'idle'
    }
    const last = s.messages[s.messages.length - 1]
    // The summary after compacting is a message of its own: nothing joins it, it joins nothing.
    if (last && last.role === 'user' && !isCompaction(ev.text) && !isCompaction(last.text)) {
      setLast(s, { ...last, text: last.text + ev.text })
    } else {
      s.messages.push({ id: `acp-u-${Date.now()}-${s.messages.length}`, role: 'user', text: ev.text, tools: [], timestamp: Date.now() })
    }
    persistAcpHistory(s, false)
    return
  }

  if (ev.type === 'usage_update') {
    s.usageUsed = ev.used
    s.usageSize = ev.size
    keepContext(s.hostId, s.sessionId, ev.used, ev.size)
    return
  }

  if (ev.type === 'quota') {
    // Told in the past that is being read: nobody knows when.
    if (!flushing) keepLimits(s.hostId, s.agent, s.currentModel, ev.usage)
    return
  }

  if (ev.type === 'message_chunk') {
    agentWorks(s)
    const last = s.messages[s.messages.length - 1]
    if (last && last.role === 'agent') {
      const tools = [...last.tools]
      endThinking(tools)
      setLast(s, { ...last, tools, text: last.text + ev.text })
    } else {
      s.messages.push({ id: `acp-${Date.now()}-${s.messages.length}`, role: 'agent', text: ev.text, tools: [], timestamp: Date.now() })
    }
    persistAcpHistory(s, false)
    return
  }

  if (ev.type === 'thought_chunk') {
    agentWorks(s)
    const msg = stepMessage(s)
    const tools = [...msg.tools]
    const prev = tools.at(-1)
    if (prev?.kind === 'thinking' && prev.endedAt === undefined) tools[tools.length - 1] = { ...prev, output: prev.output + ev.text }
    else {
      endThinking(tools)
      tools.push({ title: 'Thinking', summary: 'Thinking', output: ev.text, kind: 'thinking', startedAt: Date.now() })
    }
    setLast(s, { ...msg, tools })
    return
  }

  if (ev.type === 'tool_call') {
    agentWorks(s)
    const now = Date.now()
    const ended = ev.status === 'completed' || ev.status === 'failed'
    // An update: the same call wherever it is in this turn: after the user's last message, or
    // still running before it (a message taken into the turn).
    let before = false
    for (let i = s.messages.length - 1; i >= 0; i--) {
      const m = s.messages[i]
      if (m.role === 'user') before = true
      const at = m.tools.findIndex((x) => x.kind === 'tool' && x.id === ev.tool_call_id && (!before || x.endedAt === undefined))
      if (at < 0) continue
      const was = m.tools[at]
      const tools = [...m.tools]
      tools[at] = {
        ...was,
        title: ev.title ?? was.title,
        toolKind: ev.kind ?? was.toolKind,
        status: ev.status ?? was.status,
        output: ev.output || was.output,
        locations: ev.locations.length ? ev.locations : was.locations,
        endedAt: ended ? (was.endedAt ?? now) : was.endedAt,
      }
      s.messages[i] = { ...m, tools }
      return
    }
    const msg = stepMessage(s)
    const tools = [...msg.tools]
    endThinking(tools)
    tools.push({
      id: ev.tool_call_id,
      title: ev.title ?? ev.kind ?? 'Tool',
      summary: ev.tool_call_id,
      output: ev.output,
      kind: 'tool',
      toolKind: ev.kind ?? undefined,
      status: ev.status ?? 'pending',
      locations: ev.locations,
      startedAt: now,
      endedAt: ended ? now : undefined,
    })
    setLast(s, { ...msg, tools })
    return
  }

  if (ev.type === 'plan') {
    s.plan = ev.entries
    return
  }

  if (ev.type === 'question') {
    // Hidden once (on any opening of this chat on this device): not asked again.
    if (questionDismissed(s.sessionId, ev.request_id)) return
    s.question = { requestId: ev.request_id, questions: ev.questions }
    s.state = 'blocked'
    s.stateReason = ev.questions[0]?.question || t('agent.questionTitle')
    notifyAcpState(s, 'blocked', s.stateReason)
    return
  }

  if (ev.type === 'permission_request') {
    s.perm = {
      requestId: ev.request_id,
      title: ev.title,
      description: ev.description,
      options: ev.options,
    }
    s.state = 'blocked'
    s.stateReason = ev.title
    notifyAcpState(s, 'blocked', ev.title)
    return
  }

  if (ev.type === 'turn_done') {
    turnEnded(s, ev.stop_reason)
    return
  }

  // Several devices on one agent at once: each sees the others' turns.
  if (ev.type === 'turn_started') {
    s.busy = true
    s.othersTurn = true
    s.ownWork = false
    clearTimeout(ownWorkTimers.get(s.acpId))
    s.question = null
    s.error = ''
    if (s.state !== 'blocked') s.state = 'working'
    s.stateReason = ''
    return
  }

  if (ev.type === 'other_turn_done') {
    // A prompt of ours runs on (sent beside the other device's): its own answer ends it.
    if (s.prompting) {
      s.othersTurn = false
      return
    }
    turnEnded(s, ev.stop_reason)
    return
  }

  if (ev.type === 'effort_changed') {
    // Neither: the model in use has no levels.
    if (!ev.levels.length && !ev.current) {
      s.efforts = []
      s.currentEffort = ''
    } else applyEffort(s, { config: '', levels: ev.levels, current: ev.current })
    return
  }

  if (ev.type === 'options') {
    s.options = ev.options
    return
  }

  if (ev.type === 'option_changed') {
    s.options = s.options.map((o) => ((ev.id ? o.id === ev.id : o.category === 'mode') ? { ...o, current: ev.value } : o))
    return
  }

  if (ev.type === 'commands') {
    s.commands = ev.commands
    return
  }

  if (ev.type === 'can_steer') {
    s.canSteer = true
    return
  }

  if (ev.type === 'features') {
    s.features = ev.features
    return
  }

  if (ev.type === 'cursor') {
    const last = s.messages.at(-1)
    // `before:` comes as a prompt starts, right after its message; a turn the agent starts by itself
    // has one too, which belongs to no message.
    if (last && last.role === (ev.cursor.startsWith('before:') ? 'user' : 'agent') && !(last.role === 'user' && last.cursor)) {
      setLast(s, { ...last, cursor: ev.cursor })
      persistAcpHistory(s, false)
    }
    return
  }

  if (ev.type === 'goal') {
    s.goal = ev.goal
    return
  }

  if (ev.type === 'task') {
    const was = s.tasks.find((x) => x.id === ev.id)
    const rest = s.tasks.filter((x) => x.id !== ev.id)
    // Any other state is an end.
    if (!/^(running|pending|stopping)$/.test(ev.state)) s.tasks = rest
    else if (was) s.tasks = s.tasks.map((x) => (x === was ? { ...x, name: ev.name || x.name, state: ev.state } : x))
    else if (ev.name) s.tasks = [...rest, { id: ev.id, name: ev.name, state: ev.state }]
    return
  }

  if (ev.type === 'model_changed') {
    s.currentModel = s.models.find((m) => m.id === ev.model)?.label || ev.model
    return
  }

  if (ev.type === 'answered') {
    if (s.perm?.requestId !== ev.request_id && s.question?.requestId !== ev.request_id) return
    if (s.perm?.requestId === ev.request_id) s.perm = null
    if (s.question?.requestId === ev.request_id) s.question = null
    if (s.state === 'blocked') {
      s.state = s.busy ? 'working' : 'idle'
      s.stateReason = ''
    }
    dropNotice(`${s.hostId}::acp:${s.acpId}`)
    return
  }

  if (ev.type === 'error') {
    s.busy = false
    s.prompting = false
    s.ownWork = false
    s.error = ev.message
    s.state = 'error'
    s.stateReason = ev.message
    notifyAcpState(s, 'error', ev.message)
    persistAcpHistory(s, true)
    return
  }

  if (ev.type === 'detached') {
    // Repeated while the attempts fail: one round of attempts is enough.
    if (s.detached) return
    s.detached = true
    const tTab = tab(s.tabKey)
    if (tTab) {
      tTab.state = 'connecting'
      retryAcp(s.tabKey, 0)
    }
    return
  }

  if (ev.type === 'attached') {
    if (!s.detached) return
    s.detached = false
    s.error = ''
    const tTab = tab(s.tabKey)
    if (tTab) tTab.state = 'open'
    return
  }

  if (ev.type === 'closed') {
    s.detached = false
    s.busy = false
    s.prompting = false
    s.ownWork = false
    s.perm = null
    s.closed = true
    s.closedReason = ev.reason
    s.state = 'idle'
    persistAcpHistory(s, true)
    const tTab = tab(s.tabKey)
    if (tTab) tTab.state = 'closed'
    // Still on screen as a tab (not closed by the user): it comes back by itself, as a terminal does.
    if (tTab) retryAcp(s.tabKey, 0)
  }
}

/**
 * Start a direct JSON-RPC 2.0 ACP agent session in its OWN persistent tab (leaving existing tmux tabs intact).
 * Navigating to Editor, Files, Inbox, Hosts, or pressing Back NEVER closes this session.
 */
export async function startAcpSession(
  parentTabKey: number,
  agent: AgentKind,
  label: string,
  cwd: string,
  explicitResumeId?: string | null,
  /** A connection of its own (a reopened chat) instead of the parent tab's. */
  viaTerminal?: number,
  /** Join this agent another device started (`RunningAcp.keep`) instead of starting one. */
  join?: string,
  /** Read the joined agent's whole conversation, not from the kept checkpoint on. */
  full?: boolean,
  how: AcpStartHow = {},
): Promise<AcpLiveSession> {
  const parentTab = tab(parentTabKey)
  const termId = viaTerminal ?? terminalIdOf(parentTabKey)
  if (!parentTab || termId === undefined) throw new Error(t('agent.disconnected'))

  // If caller asked to resume an already-open ACP session, just jump straight to it!
  if (explicitResumeId) {
    const already = acpSessions.find((s) => s.hostId === parentTab.host.id && s.sessionId === explicitResumeId && !s.closed)
    if (already) {
      focusAcpSession(already.acpId)
      return already
    }
  }
  // The session runs on the host already, started from another device: that agent is joined,
  // not a second one started on the same conversation (they would each have their own copy).
  const elsewhere = join
    ? undefined
    : explicitResumeId && parentTab.acpRunning?.find((r) => !r.here && r.session_id === explicitResumeId)

  const rootSshKey = parentTab.acpId !== undefined ? parentTab.sshParentKey : parentTabKey
  // Explicit resume id (or null for brand-new session); if undefined, resume last saved session when none is active.
  let savedSess: string | null = explicitResumeId === undefined ? null : explicitResumeId
  if (explicitResumeId === undefined) {
    const alreadyOpen = acpSessions.some((s) => s.hostId === parentTab.host.id && s.agent === agent && !s.closed)
    if (!alreadyOpen) {
      try {
        savedSess = localStorage.getItem(`omnimea.acpSession.v1.${parentTab.host.id}.${agent}`)
      } catch {
        // ignore
      }
    }
  }

  // A chat resumed has the folders it was opened with.
  const keptOpen = savedSess ? chatOpen(parentTab.host.id, savedSess) : {}
  const listed = savedSess ? parentTab.acpSavedSessions?.find((x) => x.session_id === savedSess)?.dirs : undefined
  const open: AcpOpen = {
    resume: savedSess,
    fork: how.fork?.sessionId,
    cursor: how.cursor,
    dirs: how.dirs ?? keptOpen.dirs ?? listed ?? [],
    sandbox: how.sandbox ?? keptOpen.sandbox ?? false,
    skip_permissions: how.skipPermissions ?? false,
  }

  let registered = false
  const earlyEvents: AcpEvent[] = []
  const onEvent = (ev: AcpEvent) => {
    if (registered) handleAcpEvent(ev)
    else earlyEvents.push(ev)
  }
  let joined = join ?? (elsewhere ? elsewhere.keep : undefined)
  // Shown at once: the chat as this device kept it, while the agent's account of it is read. A
  // joined agent is read from where the kept chat was complete (its checkpoint), when there is one.
  const knownId = explicitResumeId || savedSess || (joined ? parentTab.acpRunning?.find((r) => r.keep === joined)?.session_id : undefined)
  const kept = knownId ? loadAcpEntry(parentTab.host.id, knownId) : undefined
  const from = joined && !full ? checkpointMessages(kept, joined) : undefined
  let started
  try {
    started = joined
      ? await api.acpJoin(termId, joined, from?.offset ?? 0, onEvent)
      : await api.acpStart(termId, agent, cwd, open, onEvent)
  } catch (e) {
    // It ended meanwhile: the conversation is resumed by an agent of this device's.
    if (join || !joined) throw e
    joined = undefined
    earlyEvents.length = 0
    started = await api.acpStart(termId, agent, cwd, open, onEvent)
  }
  // Read from the checkpoint only when that agent was joined (not one resumed after it ended).
  const base = joined && from ? from.messages : undefined
  if (joined) {
    for (const y of sessions.tabs) for (const r of y.host.id === parentTab.host.id ? (y.acpRunning ?? []) : []) if (r.keep === joined) r.here = true
  }
  const key = ++lastKey
  // The context as it was last known: the agent tells it only with its next turn.
  const context = keptContext(parentTab.host.id, started.session_id)
  const session: AcpLiveSession = {
    acpId: started.acp_id,
    tabKey: key,
    sshParentKey: rootSshKey,
    originTermId: termId,
    hostId: parentTab.host.id,
    hostName: parentTab.host.name,
    sessionId: started.session_id,
    agent,
    label,
    cwd,
    title: '',
    state: 'idle',
    stateReason: '',
    busy: false,
    closed: false,
    closedReason: '',
    error: '',
    messages: base ? [...base] : (kept?.messages ?? []),
    perm: null,
    question: null,
    models: [],
    currentModel: '',
    efforts: [],
    currentEffort: '',
    options: [],
    commands: [],
    tasks: [],
    note: how.fork ? t('agent.forkNote') : undefined,
    usageUsed: context.used,
    usageSize: context.size,
    plan: [],
    queue: [],
    sendingNow: false,
    replaying: !!joined || !!savedSess || !!how.fork,
    keep: started.keep,
    checkpoint: base ? kept?.checkpoint : undefined,
    partial: !!base,
  }
  if (base) replayBase.set(started.acp_id, base)
  if (!session.title && kept?.title) session.title = kept.title
  if (!joined) keepChatOpen(session.hostId, session.sessionId, { dirs: open.dirs, sandbox: open.sandbox })
  if (how.draft) writeDraft(acpDraftKey(session.hostId, session.sessionId), how.draft)
  if (!joined && how.again) wants.set(session.acpId, { ...wantsOf(agent, how.again), mode: how.mode })
  else if (!joined && !savedSess) wants.set(session.acpId, wantsOf(agent, how.fork))
  acpSessions.push(session)
  registered = true
  for (const ev of earlyEvents) handleAcpEvent(ev)
  earlyEvents.length = 0
  void hostWakeOf(session)

  sessions.tabs.push({
    key,
    host: parentTab.host,
    state: 'open',
    keyChanged: false,
    cols: parentTab.cols,
    rows: parentTab.rows,
    scheme: parentTab.scheme ?? savedSchemeFor(parentTab.host),
    view: 'chat',
    acpId: started.acp_id,
    sshParentKey: rootSshKey,
    choosingSession: false,
    tmuxPanes: parentTab.tmuxPanes,
    tmuxChecked: true,
    acpAgents: parentTab.acpAgents,
    acpSavedSessions: parentTab.acpSavedSessions,
    acpRunning: parentTab.acpRunning,
  })
  saveHostView(parentTab.host.id, {
    mode: 'acp',
    acpAgent: agent,
    acpLabel: label,
    acpCwd: cwd,
    acpSessionId: started.session_id,
  })
  sessions.active = key
  sessions.focus = key
  ui.screen = 'session'
  return session
}

/** What a chat just started is set to once it is ready: a new one the permission mode chosen last
 *  for its agent, a copy what the chat it was copied from had (never a mode that asks nothing). */
interface Wants {
  mode?: string
  model?: { id: string; label: string }
  effort?: string
}
const wants = new Map<number, Wants>()

function wantsOf(agent: AgentKind, from?: AcpLiveSession): Wants {
  if (!from) return { mode: rememberedMode(agent) }
  const mode = from.options.find((o) => o.category === 'mode')?.current ?? undefined
  return {
    mode: risky(mode) ? undefined : mode,
    model: from.models.find((m) => m.label === from.currentModel || m.id === from.currentModel),
    effort: from.currentEffort || undefined,
  }
}

async function applyWants(acpId: number) {
  const w = wants.get(acpId)
  const s = acpSessions.find((x) => x.acpId === acpId)
  wants.delete(acpId)
  if (!w || !s) return
  try {
    const mode = s.options.find((o) => o.category === 'mode')
    if (mode && w.mode && mode.current !== w.mode && mode.values.some((v) => v.id === w.mode)) await setAcpOption(acpId, mode.id, w.mode)
    if (w.model && s.models.some((m) => m.id === w.model?.id) && s.currentModel !== w.model.label) await setAcpModel(acpId, w.model.id, w.model.label)
    if (w.effort && s.currentEffort !== w.effort && s.efforts.some((e) => e.id === w.effort)) await setAcpEffort(acpId, w.effort)
  } catch (e) {
    s.error = errorText(e)
  }
}

/** A session kept on the host renamed, or gone (`title` null), in every list of this device. */
export function savedAcpChanged(hostId: string, sessionId: string, title: string | null) {
  for (const x of sessions.tabs) {
    if (x.host.id !== hostId || !x.acpSavedSessions) continue
    x.acpSavedSessions =
      title === null
        ? x.acpSavedSessions.filter((s) => s.session_id !== sessionId)
        : x.acpSavedSessions.map((s) => (s.session_id === sessionId ? { ...s, title } : s))
  }
  if (title !== null) return
  clearAcpHistory(hostId, sessionId)
  keepChatOpen(hostId, sessionId, {})
  writeDraft(acpDraftKey(hostId, sessionId), '')
}

const reopening = new Set<number>()

/** An ACP chat whose connection went (a network change, the server restarted): the same agent
 *  session resumed in the closed tab's place, over a new SSH connection of its own. Its own, not
 *  the parent tab's: that tab may be gone, closed or still holding the dead connection, and the
 *  «Reconnect» failed on a phone until the app was restarted. Returns the new
 *  session (undefined when it could not come back; the tab says why). */
export async function reopenAcp(
  tabKey: number,
  join?: RunningAcp,
  full?: boolean,
  /** The agent is running: ended and started again this way (`restartAcp`). */
  how?: AcpStartHow,
): Promise<AcpLiveSession | undefined> {
  const x = tab(tabKey)
  const s = acpSessions.find((a) => a.tabKey === tabKey)
  if (!x || !s || !(s.closed || join || how) || reopening.has(tabKey)) return
  reopening.add(tabKey)
  const before = { active: sessions.active, focus: sessions.focus, screen: ui.screen }
  x.state = 'connecting'
  s.error = ''
  let termId: number | undefined
  try {
    // A shell nobody sees: the ACP agent runs over its connection, which the core keeps for the
    // ACP session once the shell is closed below.
    const stopSteps = watchSteps(x.host.id, (st) => (x.stage = st))
    try {
      termId = await trusting((accept) => api.openTerminal(x.host.id, accept, 80, 24, () => {}))
    } finally {
      stopSteps()
    }
    if (how) {
      // Connected already, so the old agent ends only now; never two on one conversation: one that
      // another device is joined to goes on, and this device joins it again.
      persistAcpHistory(s, true)
      s.closed = true
      await api.acpClose(s.acpId)
      const running = await api.acpRunning(termId)
      for (const y of sessions.tabs) if (y.host.id === s.hostId) y.acpRunning = running
      join = running.find((r) => r.session_id === s.sessionId)
    }
    const fresh = join
      ? await startAcpSession(tabKey, join.agent, join.label, join.cwd, undefined, termId, join.keep, full)
      : await startAcpSession(tabKey, s.agent, s.label, s.cwd, s.sessionId, termId, undefined, undefined, how)
    // The new tab where the old one was; the old one goes (its agent process is gone already).
    const from = sessions.tabs.findIndex((y) => y.key === fresh.tabKey)
    const [moved] = sessions.tabs.splice(from, 1)
    const at = sessions.tabs.findIndex((y) => y.key === tabKey)
    sessions.tabs.splice(at, 1, moved)
    const i = acpSessions.indexOf(s)
    if (i >= 0) acpSessions.splice(i, 1)
    api.acpClose(s.acpId).catch(() => {})
    dropNotice(`${s.hostId}::acp:${s.acpId}`)
    for (const w of wakes) if (w.tabKey === tabKey) w.tabKey = fresh.tabKey
    fresh.title ||= s.title
    // The session as the screen sees it: `fresh` is the plain object behind it.
    const shown = acpSessions.find((a) => a.acpId === fresh.acpId)
    if (how && join && shown) shown.error = t('agent.restartShared')
    // Came back by itself: the screen stays where the user is.
    if (before.active !== tabKey) {
      sessions.active = before.active
      sessions.focus = before.focus
      ui.screen = before.screen
    } else {
      sessions.active = sessions.focus = fresh.tabKey
    }
    return fresh
  } catch (e) {
    x.state = how && !s.closed ? 'open' : 'closed'
    s.error = t('agent.reconnectFailed', { why: failureText(e) })
    return undefined
  } finally {
    if (termId !== undefined) api.closeTerminal(termId).catch(() => {})
    reopening.delete(tabKey)
  }
}

/** Antigravity takes "ask nothing" only as it starts: its agent ended and started again with it or
 *  without, on the same conversation, in the same tab. Only between turns. False when it could not
 *  (the chat's error says why). */
export async function restartAcp(acpId: number, skipPermissions: boolean, mode: string): Promise<boolean> {
  const s = acpSessions.find((a) => a.acpId === acpId)
  if (!s || s.closed || s.detached) throw new Error(t('agent.disconnected'))
  if (s.busy || s.prompting || s.replaying || s.perm || s.question || s.queue.length) throw new Error(t('agent.restartBusy'))
  const fresh = await reopenAcp(s.tabKey, undefined, undefined, { again: s, skipPermissions, mode })
  return !!fresh && !acpSessions.find((a) => a.acpId === fresh.acpId)?.error
}

/** An ACP chat whose connection went while its agent goes on on the host (`detached`): joined
 *  again over a new connection of its own. The agent's turn was not cut short, and what it said
 *  meanwhile follows (`attached`). False when it could not (the tab says why). */
export async function reattachAcp(tabKey: number): Promise<boolean> {
  const x = tab(tabKey)
  const s = acpSessions.find((a) => a.tabKey === tabKey)
  if (!x || !s || !s.detached || s.closed || reopening.has(tabKey)) return false
  reopening.add(tabKey)
  x.state = 'connecting'
  s.error = ''
  let termId: number | undefined
  try {
    // As in reopenAcp: a shell nobody sees, whose connection the core keeps for the agent.
    const stopSteps = watchSteps(x.host.id, (st) => (x.stage = st))
    try {
      termId = await trusting((accept) => api.openTerminal(x.host.id, accept, 80, 24, () => {}))
    } finally {
      stopSteps()
    }
    await api.acpReattach(s.acpId, termId)
    s.originTermId = termId
    return true
  } catch (e) {
    // Gone meanwhile (`closed`): reopenAcp takes over.
    if (!s.closed) {
      x.state = 'closed'
      s.error = t('agent.reconnectFailed', { why: failureText(e) })
    }
    return false
  } finally {
    if (termId !== undefined) api.closeTerminal(termId).catch(() => {})
    reopening.delete(tabKey)
  }
}

/** The whole conversation of a chat joined from its checkpoint (`partial`): its agent joined again
 *  from the start of its output, in the same tab. */
export async function loadWholeAcpChat(tabKey: number): Promise<boolean> {
  const s = acpSessions.find((a) => a.tabKey === tabKey)
  if (!s?.keep || s.closed || !s.partial) return false
  const r: RunningAcp = { keep: s.keep, agent: s.agent, label: s.label, cwd: s.cwd, session_id: s.sessionId, here: true }
  return !!(await reopenAcp(tabKey, r, true))
}

/** An ACP chat back: its agent joined again when it still runs on the host, else resumed. */
async function bringBack(tabKey: number): Promise<boolean> {
  const s = acpSessions.find((a) => a.tabKey === tabKey)
  if (s?.detached && !s.closed) return reattachAcp(tabKey)
  return !!(await reopenAcp(tabKey))
}

/** Automatic attempts to bring an ACP chat back, at the terminal's pauses (RETRIES). */
function retryAcp(tabKey: number, attempt: number) {
  if (attempt >= RETRIES.length) return
  setTimeout(async () => {
    const s = acpSessions.find((a) => a.tabKey === tabKey)
    if (!s || !(s.closed || s.detached) || reopening.has(tabKey)) return
    if (!(await bringBack(tabKey)) && tab(tabKey)) retryAcp(tabKey, attempt + 1)
  }, RETRIES[attempt] * 1000)
}

/** «Reconnect» on a tab: an ACP chat comes back over a connection of its own, a terminal over its
 *  own (a chat over a tmux agent: its tab's). */
export function reconnectTab(key: number) {
  const x = tab(key)
  if (!x) return
  if (x.acpId !== undefined) return void bringBack(key)
  return void connect(live.has(key) ? key : (x.sshParentKey ?? key))
}

// ---- Wake-up after a limit: «continue» sent to the agent when its limit comes back ----

export interface Wake {
  id: string
  hostId: string
  /** The chat's tab (an ACP chat, or a tmux agent's). */
  tabKey: number
  /** A tmux agent: its pane (an ACP chat has none). */
  paneId?: string
  label: string
  at: number
  /** What is sent then (`wakePrompt()` when none was written). */
  text?: string
  /** Set on the host too (it sends the prompt with no device connected): of this ACP agent
   *  (`keep`), or of the pane. This device sends it only if the host could not. */
  onHost?: boolean
  keep?: string
}
export const wakes = $state<Wake[]>([])
/** What a wake-up sends unless another text is written for it: the last one used, else «Continue». */
export const wakePrompt = () => ui.wakePrompt.trim() || t('wake.prompt')
let wakeTimer: ReturnType<typeof setInterval> | undefined

/** The wake-up set for this chat tab, if any. */
export const wakeOf = (tabKey: number) => wakes.find((w) => w.tabKey === tabKey)

export function scheduleWake(w: Omit<Wake, 'id'>) {
  cancelWake(w.tabKey)
  const id = `wake-${Date.now()}`
  wakes.push({ ...w, id })
  // A check every 15 s rather than one long timer: a sleeping phone or a throttled background
  // page still wakes the agent at the first check after the time.
  wakeTimer ??= setInterval(checkWakes, 15_000)
  // The host keeps it too, and sends it with no device on.
  void (async () => {
    const delay = Math.max(1, Math.round((w.at - Date.now()) / 1000))
    const text = w.text?.trim() || wakePrompt()
    const x = tab(w.tabKey)
    const s = acpSessions.find((a) => a.tabKey === w.tabKey && !a.closed)
    try {
      if (x?.acpId !== undefined && s) await api.acpWakeSet(s.acpId, delay, text)
      else if (w.paneId && x) {
        const termId = terminalIdOf(x.sshParentKey ?? x.key)
        if (termId === undefined) return
        await api.tmuxWakeSet(termId, w.paneId, delay, text)
      } else return
    } catch {
      return // this device sends it, as before
    }
    const set = wakes.find((y) => y.id === id)
    if (set) {
      set.onHost = true
      set.keep = s?.keep
    }
  })()
}

/** A wake-up some device set on the host for this chat's agent, shown here too. */
async function hostWakeOf(s: AcpLiveSession) {
  try {
    const left = await api.acpWakeLeft(s.acpId)
    if (left === null || wakeOf(s.tabKey)) return
    wakes.push({ id: `wake-${Date.now()}`, hostId: s.hostId, tabKey: s.tabKey, label: s.label, at: Date.now() + left * 1000, onHost: true, keep: s.keep })
    wakeTimer ??= setInterval(checkWakes, 15_000)
  } catch {
    // an older core or a host without the folder: none shown
  }
}

export function cancelWake(tabKey: number) {
  const i = wakes.findIndex((w) => w.tabKey === tabKey)
  const w = i >= 0 ? wakes[i] : undefined
  if (w?.onHost) {
    const x = tab(tabKey)
    const s = acpSessions.find((a) => a.tabKey === tabKey && !a.closed)
    if (s && s.keep === w.keep) api.acpWakeCancel(s.acpId).catch(() => {})
    else if (w.paneId && x) {
      const termId = terminalIdOf(x.sshParentKey ?? x.key)
      if (termId !== undefined) api.tmuxWakeCancel(termId, w.paneId).catch(() => {})
    }
  }
  if (i >= 0) wakes.splice(i, 1)
  if (!wakes.length && wakeTimer) {
    clearInterval(wakeTimer)
    wakeTimer = undefined
  }
}

function checkWakes() {
  const now = Date.now()
  for (const w of wakes.filter((x) => x.at <= now)) {
    const i = wakes.indexOf(w)
    if (i >= 0) wakes.splice(i, 1)
    // The host sent it (to the same agent: one resumed since is not the one it was set on).
    const s = acpSessions.find((a) => a.tabKey === w.tabKey)
    if (w.onHost && (w.paneId || (s && s.keep === w.keep))) {
      if (ui.agentAlerts) api.notifyAgent(w.hostId, w.paneId ?? `wake:${w.tabKey}`, t('wake.sentTitle', { agent: w.label }), w.text?.trim() || wakePrompt(), 'done').catch(() => {})
      continue
    }
    void fireWake(w)
  }
  if (!wakes.length && wakeTimer) {
    clearInterval(wakeTimer)
    wakeTimer = undefined
  }
}

async function fireWake(w: Wake) {
  const text = w.text?.trim() || wakePrompt()
  const tell = (titleKey: 'wake.sentTitle' | 'wake.failedTitle', body: string) => {
    if (ui.agentAlerts) api.notifyAgent(w.hostId, w.paneId ?? `wake:${w.tabKey}`, t(titleKey, { agent: w.label }), body, 'done').catch(() => {})
  }
  try {
    const x = tab(w.tabKey)
    if (!x) throw new Error(t('agent.disconnected'))
    if (x.acpId !== undefined) {
      let s = acpSessions.find((a) => a.tabKey === w.tabKey)
      if (s?.closed) s = await reopenAcp(w.tabKey)
      // A detached agent takes the prompt when joined again (it waits in the core meanwhile).
      else if (s?.detached) await reattachAcp(w.tabKey)
      if (!s || s.closed) throw new Error(t('agent.disconnected'))
      if (s.busy) queueAcpPrompt(s.acpId, text, text)
      else await sendAcpPrompt(s.acpId, text, text)
    } else {
      if (!w.paneId) throw new Error(t('agent.disconnected'))
      const key = x.sshParentKey ?? x.key
      if (tab(key)?.state !== 'open') await connect(key)
      const id = terminalIdOf(key)
      if (id === undefined || tab(key)?.state !== 'open') throw new Error(t('agent.disconnected'))
      await api.tmuxSend(id, w.paneId, text, true)
    }
    tell('wake.sentTitle', text)
  } catch (e) {
    tell('wake.failedTitle', errorText(e))
  }
}

export function focusAcpSession(acpId: number): boolean {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s) return false
  const tTab = tab(s.tabKey)
  if (!tTab) return false
  dropNotice(`${s.hostId}::acp:${acpId}`)
  tTab.view = 'chat'
  tTab.choosingSession = false
  sessions.active = tTab.key
  sessions.focus = tTab.key
  ui.screen = 'session'
  if (!s.closed) {
    saveHostView(s.hostId, {
      mode: 'acp',
      acpAgent: s.agent,
      acpLabel: s.label,
      acpCwd: s.cwd,
      acpSessionId: s.sessionId,
      acpTitle: s.title || undefined,
    })
  }
  return true
}

export async function closeAcpSession(acpId: number) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (s && tab(s.tabKey)) {
    await closeSession(s.tabKey)
    return
  }
  const idx = acpSessions.findIndex((x) => x.acpId === acpId)
  if (idx >= 0) acpSessions.splice(idx, 1)
  await api.acpClose(acpId).catch(() => {})
}

export async function sendAcpPrompt(acpId: number, displayUserText: string, promptPayload: string, images: AcpImage[] = []) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s || s.closed) throw new Error(t('agent.disconnected'))
  s.messages = [
    ...s.messages,
    { id: `user-${Date.now()}`, role: 'user', text: displayUserText, tools: [], timestamp: Date.now() },
  ]
  persistAcpHistory(s, true)
  s.question = null
  s.note = undefined
  s.error = ''
  s.busy = true
  // During the agent's own work the prompt joins it, and its answer ends the turn.
  s.prompting = true
  s.ownWork = false
  clearTimeout(ownWorkTimers.get(acpId))
  s.state = 'working'
  s.stateReason = ''
  try {
    await api.acpPrompt(acpId, promptPayload, images)
  } catch (e) {
    s.busy = false
    s.prompting = false
    s.error = errorText(e)
    s.state = 'error'
    s.stateReason = s.error
    throw e
  }
}

/** Queue a message while the agent works (it goes when the turn ends). */
export function queueAcpPrompt(acpId: number, text: string, payload: string, images?: AcpImage[]): string {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s || s.closed) throw new Error(t('agent.disconnected'))
  const id = `q-${Date.now()}-${s.queue.length}`
  s.queue = [...s.queue, { id, text, payload, images }]
  return id
}

export function dropQueued(acpId: number, id: string) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (s) s.queue = s.queue.filter((q) => q.id !== id)
}

/** Send a queued message now: taken into the running turn where the agent can (as in its own
 *  terminal), else it moves first and the turn is stopped for it. */
export async function sendQueuedNow(acpId: number, id: string) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  const q = s?.queue.find((x) => x.id === id)
  if (!s || !q) return
  const rest = () => s.queue.filter((x) => x.id !== id)
  // A command is a turn of its own.
  if (s.canSteer && acpQueues(s) && !q.payload.trimStart().startsWith('/')) {
    // Out of the queue meanwhile: the turn's end would send it a second time.
    s.queue = rest()
    try {
      if (await api.acpSteer(acpId, q.payload, q.images ?? [])) {
        s.messages.push({ id: `user-${Date.now()}`, role: 'user', text: q.text, tools: [], timestamp: Date.now() })
        s.question = null
        persistAcpHistory(s, true)
        return
      }
    } catch (e) {
      // Whether it was taken is not known: kept in the queue for the user to decide.
      s.queue = [q, ...s.queue]
      s.error = errorText(e)
      return
    }
  }
  s.queue = [q, ...rest()]
  if (!acpQueues(s)) return sendQueued(s)
  s.sendingNow = true
  await cancelAcpTurn(acpId)
}

async function sendQueued(s: AcpLiveSession) {
  const [q, ...rest] = s.queue
  if (!q || s.closed) return
  s.queue = rest
  await sendAcpPrompt(s.acpId, q.text, q.payload, q.images).catch(() => {})
}

export async function cancelAcpTurn(acpId: number) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s) return
  await api.acpCancel(acpId).catch(() => {})
  // The agent's own work answers no prompt: no `turn_done` comes for the stop, so it ends here.
  if (!s.prompting && s.busy) turnEnded(s, 'cancelled')
}

export async function answerAcpPermission(acpId: number, optionId: string | null) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s || !s.perm) return
  const reqId = s.perm.requestId
  s.perm = null
  s.state = 'working'
  s.stateReason = ''
  try {
    await api.acpRespondPermission(acpId, reqId, optionId)
  } catch (e) {
    s.error = errorText(e)
    s.state = 'error'
    throw e
  }
}

/** Questions hidden with «Hide», by session: the chat's past asks them again on each opening. */
const DISMISSED_KEY = 'omnimea.acpQuestionsHidden'

function dismissedQuestions(): Record<string, string[]> {
  try {
    const v = JSON.parse(localStorage.getItem(DISMISSED_KEY) || '{}')
    return v && typeof v === 'object' && !Array.isArray(v) ? v : {}
  } catch {
    return {}
  }
}

function questionDismissed(sessionId: string, requestId: string): boolean {
  return !!sessionId && !!dismissedQuestions()[sessionId]?.includes(requestId)
}

export function dismissAcpQuestion(acpId: number) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s) return
  if (s.question && s.sessionId) {
    const all = dismissedQuestions()
    const ids = [...(all[s.sessionId] ?? []).filter((x) => x !== s.question!.requestId), s.question.requestId].slice(-20)
    delete all[s.sessionId]
    all[s.sessionId] = ids
    // The newest sessions kept (insertion order): a bounded list, not one that grows forever.
    const keep = Object.entries(all).slice(-100)
    try {
      localStorage.setItem(DISMISSED_KEY, JSON.stringify(Object.fromEntries(keep)))
    } catch {
      // full storage: hidden for now only
    }
  }
  s.question = null
  s.state = s.busy ? 'working' : 'idle'
  s.stateReason = ''
}

export async function setAcpModel(acpId: number, modelId: string, label?: string) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s || s.closed) throw new Error(t('agent.disconnected'))
  const effort = await api.acpSetModel(acpId, modelId)
  s.currentModel = label || modelId
  // Another model has its own levels (Haiku none, Opus up to max).
  if (effort) {
    s.efforts = effort.levels
    s.currentEffort = effort.current ?? ''
  }
}

export async function setAcpEffort(acpId: number, level: string) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s || s.closed) throw new Error(t('agent.disconnected'))
  const effort = await api.acpSetEffort(acpId, level)
  s.currentEffort = level
  if (effort) applyEffort(s, effort)
}

export async function setAcpOption(acpId: number, id: string, value: string) {
  const s = acpSessions.find((x) => x.acpId === acpId)
  if (!s || s.closed) throw new Error(t('agent.disconnected'))
  const options = await api.acpSetOption(acpId, id, value)
  // An agent with the choice apart (`session/set_mode`) answers with nothing.
  s.options = options ?? s.options.map((o) => (o.id === id ? { ...o, current: value } : o))
}

/** The levels when given (an empty list: only the level in use changed), and the level. */
function applyEffort(s: AcpLiveSession, e: AcpEffort) {
  if (e.levels.length) s.efforts = e.levels
  if (e.current) s.currentEffort = e.current
}

export function switchToHostSshTab(hostId: string, pane?: TmuxPane, view: 'cli' | 'chat' = 'chat'): boolean {
  const target =
    sessions.tabs.find((x) => x.host.id === hostId && x.parent === undefined && x.acpId === undefined && !x.draft) ??
    sessions.tabs.find((x) => x.host.id === hostId && x.parent === undefined && x.acpId === undefined)
  if (!target) return false
  commit(target)
  // No parsed chat: a pane opens in its TUI; the "chat" of an SSH tab is its session choice.
  if (!PARSER_CHAT && view === 'chat') {
    if (pane) view = 'cli'
    else {
      openSessionChoice(target.key)
      sessions.active = target.key
      sessions.focus = target.key
      ui.screen = 'session'
      return true
    }
  }
  const hasLiveAcp = acpSessions.some((a) => a.hostId === hostId && !a.closed)
  if (pane) {
    target.tmuxPane = pane
    if (!hasLiveAcp) {
      saveHostView(target.host.id, { mode: 'tmux', view, sessionName: pane.session_name, paneId: pane.pane_id })
    }
  } else if (!hasLiveAcp) {
    saveHostView(target.host.id, { mode: view === 'cli' ? 'cli' : 'tmux', view })
  }
  target.view = view
  target.choosingSession = false
  sessions.active = target.key
  sessions.focus = target.key
  ui.screen = 'session'
  if (view === 'cli' && target.tmuxPane) {
    void syncCliToPane(target.key, target.tmuxPane)
  }
  return true
}
