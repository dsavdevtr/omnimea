<script lang="ts">
  import {
    ArrowDown,
    Brain,
    Check,
    Copy,
    Circle,
    CircleCheck,
    Globe,
    Search,
    ArrowRightLeft,
    ArrowUp,
    Bell,
    Bot,
    Camera,
    ChevronDown,
    ChevronRight,
    ChevronUp,
    CircleAlert,
    EllipsisVertical,
    SquareX,
    CornerUpLeft,
    ExternalLink,
    File as FileIcon,
    FileCode2,
    FileImage,
    FileText,
    Folder,
    FolderOpen,
    GitBranch,
    HelpCircle,
    Image as ImageIcon,
    Keyboard,
    ListPlus,
    LoaderCircle,
    Paperclip,
    Pencil,
    Plus,
    MessageSquareText,
    RefreshCw,
    ScrollText,
    RotateCw,
    Sparkles,
    Square,
    SquareTerminal,
    Terminal,
    Trash2,
    Upload,
    History,
    ShieldCheck,
    Wrench,
    X,
    Zap,
    AlarmClock,
    MonitorSmartphone,
    Archive,
    SquareSlash,
    GitFork,
    Undo2,
    FolderPlus,
  } from '@lucide/svelte'
  import { api, errorCode, errorText, inTauri, mobile, type AgentKind, type AgentState, type EntryView, type AcpAgentInfo, type AcpEvent, type AcpImage, type AcpSavedSession, type RunningAcp, type AcpOption, type AcpPermissionOption, type AcpQuestionItem, type GitCheckpoint, type GitDiffResult, type GitRepoInfo, type ModelOption, type TmuxPane, type UsageMetrics } from '../api'
  import {
    clearAcpHistory,
    clearSessionHistory,
    loadSessionHistory,
    mergeMessages,
    saveSessionHistory,
  } from '../agent/history'
  import {
    classifyFilePath,
    resolveRemotePath,
    messagePaths,
    formatAgentPrompt,
    parseTranscript,
    splitUserAttachments,
    type ArtifactRef,
    type ChatMessage,
    type InteractivePrompt,
    type PromptOption,
    type ToolBlock,
  } from '../agent/parser'
  import { accountSwitch, quotaInfo, resetAt, type Quota } from '../agent/quota'
  import { keepLimits, limitsAt, withLimits } from '../agent/limits.svelte'
  import { acpDraftKey, readDraft, rememberMode, risky, SKIP_MODE, writeDraft } from '../agent/acpopen'
  import { MAX_IMAGES, messageImage } from '../agent/image'
  import FolderPicker from './FolderPicker.svelte'
  import {
    addAttachments, attachmentsOf, isImageName, removeAttachment as dropAttachment, type PendingAttachment, sentPreview, takeAttachments, updateAttachment,
  } from '../agent/attachments.svelte'
  import { baseName, join, openEditor, parent, remoteFor } from '../files.svelte'
  import { bytes as formatBytes, t } from '../i18n'
  import {
    acpSessionOf,
    acpSessionsForHost,
    loadWholeAcpChat,
    isCompaction,
    answerAcpPermission,
    cancelAcpTurn,
    acpQueues,
    chooseStandardCli,
    closeAcpSession,
    closeSession,
    connectionsOf,
    sessions,
    dismissAcpQuestion,
    focusAcpSession,
    openAgentSession,
    reportAgentState,
    dropQueued,
    queueAcpPrompt,
    sendAcpPrompt,
    sendQueuedNow,
    setAcpModel,
    setAcpEffort,
    setAcpOption,
    startAcpSession,
    savedAcpChanged,
    type AcpLiveSession,
    type AcpStartHow,
    reopenAcp,
    restartAcp,
    syncCliToPane,
    goToTmuxTab,
    tmuxShownElsewhere,
    terminalIdOf,
    isHerdrPane,
    discoverHostAcp,
    PARSER_CHAT,
    pasteIntoHostCli,
    cancelWake,
    scheduleWake,
    wakeOf,
    wakePrompt,
    type Tab,
  } from '../sessions.svelte'
  import { registerBackHandler, ui } from '../state.svelte'
  import { askText, confirm } from '../confirm.svelte'
  import { chatBars } from '../chatbar.svelte'
  import { hostColors } from '../design/tokens'
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte'
  import DiffViewer from './DiffViewer.svelte'
  import { openRemoteFile } from '../remotefile.svelte'
  import BusyDots from './BusyDots.svelte'
  import MarkdownView from './MarkdownView.svelte'
  import { whileVisible } from '../visible'
  import AgentWork from './AgentWork.svelte'
  import AgentOptions, { optionsSummary, valueName } from './AgentOptions.svelte'
  import SlashMenu, { matchCommands, type SlashItem } from './SlashMenu.svelte'
  import ModelPicker, { effortName } from './ModelPicker.svelte'
  import WakeDialog from './WakeDialog.svelte'
  import { onDestroy, untrack } from 'svelte'
  import { chatView, feedPlace, keepChatView, toFeedPlace, type FeedPlace } from '../chatview'
  import NudgeDialog from './NudgeDialog.svelte'
  import QuickActions from './QuickActions.svelte'

  interface Props {
    tab: Tab
    onSwitchCli: () => void
    onReconnect: () => void
    onRefreshPanes: () => Promise<TmuxPane[]>
    onSelectPane: (pane: TmuxPane) => void
    /** Open the pane in the CLI: the agent's own TUI (the default way in). */
    onOpenTui: (pane: TmuxPane) => void
  }


  const DRAFTS_KEY = 'omnimea.agentDrafts.v1'
  const ATTACH_PROMPT_KEY = 'omnimea.attachPrompt.v1'

  function loadAttachPrompt(): string {
    try {
      const saved = localStorage.getItem(ATTACH_PROMPT_KEY)
      if (saved && saved.trim()) return saved
    } catch {
      // ignore
    }
    return t('agent.attachPromptDefault')
  }

  let { tab, onSwitchCli, onReconnect, onRefreshPanes, onSelectPane, onOpenTui }: Props = $props()

  const panes = $derived(tab.tmuxPanes ?? [])
  // The tab's own pane only: another tab's session must never show up here (with the parsed chat
  // the first pane of the host stood in for a tab that had none).
  const pane = $derived(tab.acpId !== undefined ? null : (tab.tmuxPane ?? (PARSER_CHAT ? panes[0] : null) ?? null))
  const termId = $derived(tab.state === 'open' ? terminalIdOf(tab.key) : undefined)

  let messages = $state<ChatMessage[]>([])
  let currentCwd = $state('')
  let busy = $state(false)
  let statusLine = $state('')
  let usage = $state<UsageMetrics | null>(null)
  let liveModels = $state<ModelOption[]>([])
  let probing = $state(false)
  let probingNow = false
  let lastProbeAt = 0
  let activePrompt = $state<InteractivePrompt | null>(null)
  let keypadOpen = $state(false)
  let customAnswer = $state('')
  let answering = $state(false)
  let lastHash = $state('')
  let pollError = $state('')
  let loadingPanes = $state(false)

  let pickerOpen = $state(false)
  // Without the parsed chat an SSH tab's chat view is its session choice; the chat itself is ACP.
  const sessionPickerView = $derived(Boolean(tab.choosingSession) || (!PARSER_CHAT && tab.acpId === undefined))
  function setSessionPicker(v: boolean) {
    tab.choosingSession = v
  }

  // ── The host's sessions as cards (the session choice; A1, 2026-12-13).
  let showShells = $state(false)
  let showArchive = $state(false)
  let archiveCount = $state(6)
  let cardMenu = $state<{ x: number; y: number; items: MenuItem[]; title: string; subtitle?: string } | null>(null)
  /** The folder a card is named by: the last part of the path; nothing for the home folder. */
  function folderOf(dir?: string | null): string {
    const d = (dir ?? '').trim().replace(/\/+$/, '')
    if (!d || d === '~' || /^\/(root|home\/[^/]+)$/.test(d) || /^~\/?$/.test(d)) return ''
    return d.split('/').pop() ?? ''
  }
  /** One readable line: no markdown marks, no symbols the fonts lack (Claude's ⏵⏵ status, icon fonts). */
  function cleanLine(text?: string | null): string {
    return (text ?? '')
      .replace(/[\u23e9-\u23fa\u2580-\u259f\ue000-\uf8ff\ufffd]|[\u{f0000}-\u{10fffd}]/gu, '')
      .replace(/[*_`~#]+/g, '')
      .replace(/\s+/g, ' ')
      .trim()
  }
  /** Whether another tab of this app shows the pane already. */
  const paneInTab = (p: TmuxPane) => tmuxShownElsewhere(tab.key, p)
  /** A card's tap: to the tab that shows its session already (a second one here would mirror it,
   *  every key in both), else here. «Open here» in its menu still opens it here on purpose. */
  function openCard(p: TmuxPane) {
    setSessionPicker(false)
    if (!goToTmuxTab(tab.key, p)) onOpenTui(p)
  }

  /** A long press (touch, 500 ms without moving): the card's menu; the click after it is dropped. */
  function longPress(node: HTMLElement, open: (x: number, y: number) => void) {
    let timer: ReturnType<typeof setTimeout> | undefined
    let start = { x: 0, y: 0 }
    let fired = false
    const cancel = () => clearTimeout(timer)
    const down = (e: PointerEvent) => {
      if (e.pointerType === 'mouse') return
      fired = false
      start = { x: e.clientX, y: e.clientY }
      timer = setTimeout(() => ((fired = true), open(start.x, start.y)), 500)
    }
    const move = (e: PointerEvent) => {
      if (Math.abs(e.clientX - start.x) + Math.abs(e.clientY - start.y) > 10) cancel()
    }
    const click = (e: MouseEvent) => {
      if (fired) e.stopPropagation(), e.preventDefault(), (fired = false)
    }
    node.addEventListener('pointerdown', down)
    node.addEventListener('pointermove', move)
    node.addEventListener('pointerup', cancel)
    node.addEventListener('pointercancel', cancel)
    node.addEventListener('click', click, true)
    return {
      destroy() {
        cancel()
        node.removeEventListener('pointerdown', down)
        node.removeEventListener('pointermove', move)
        node.removeEventListener('pointerup', cancel)
        node.removeEventListener('pointercancel', cancel)
        node.removeEventListener('click', click, true)
      },
    }
  }

  function openPaneMenu(p: TmuxPane, x: number, y: number) {
    const shell = p.agent === 'tmux'
    cardMenu = {
      x,
      y,
      title: shell ? p.session_name : `${folderOf(p.cwd) || p.session_name} · ${p.agent_label}`,
      subtitle: `${p.cwd} · ${isHerdrPane(p) ? 'hc' : 'tmux'} «${p.session_name}»`,
      items: [
        { label: t('agent.openHere'), icon: SquareTerminal, run: () => (setSessionPicker(false), onOpenTui(p)) },
        ...(acpFor(p.agent) && !shell
          ? [{ label: t('agent.openAsChat'), hint: t('agent.acpUpgradeHint'), icon: MessageSquareText, disabled: acpStarting || tab.state !== 'open', run: () => void upgradeToAcp(p) }]
          : []),
        { label: t('agent.openInTab'), icon: Plus, run: () => (setSessionPicker(false), openPaneInNewTab(p, false)) },
        // herdr has no renaming; its terminals end with `hc kill` (2026-12-14: both were greyed out).
        {
          label: t('agent.rename'),
          hint: isHerdrPane(p) ? t('agent.renameHerdr') : undefined,
          icon: Pencil,
          disabled: tab.state !== 'open' || isHerdrPane(p),
          run: () => void renamePane(p),
        },
        'separator',
        {
          label: t('agent.kill'),
          hint: isHerdrPane(p) ? t('agent.killHintHerdr', { name: p.session_name }) : t('agent.killHint', { name: p.session_name }),
          icon: SquareX,
          danger: true,
          disabled: tab.state !== 'open',
          run: () => void killPane(p),
        },
      ],
    }
  }

  function openAcpMenu(a: (typeof hostAcpSessions)[number], x: number, y: number) {
    cardMenu = {
      x,
      y,
      title: `${a.title || folderOf(a.cwd) || a.label} · ${a.label}`,
      subtitle: `${a.cwd} · ACP`,
      items: [
        { label: t('agent.openHere'), icon: MessageSquareText, run: () => jumpToAcp(a.acpId) },
        ...(a.features?.title ? [{ label: t('agent.rename'), icon: Pencil, run: () => void renameChat(a) }] : []),
        'separator',
        { label: t('agent.acpClose'), hint: t('agent.acpCloseHint'), icon: X, danger: true, run: () => void closeAcpSession(a.acpId) },
      ],
    }
  }

  async function renameChat(a: AcpLiveSession) {
    const now = a.title || folderOf(a.cwd) || a.label
    const name = (await askText(t('agent.renameTitle', { name: now }), t('agent.renameChatLabel'), now, t('agent.rename')))?.trim()
    if (!name || name === a.title) return
    try {
      await api.acpSetTitle(a.acpId, name)
      a.title = name
      savedAcpChanged(a.hostId, a.sessionId, name)
    } catch (e) {
      showNotice(errorText(e))
    }
  }

  const savedName = (s: AcpSavedSession) => s.title || folderOf(s.cwd) || s.session_id.slice(0, 12)
  /** A session of the archive being renamed or deleted: the agent answers in a few seconds. */
  let changingSaved = $state('')
  async function changeSaved(s: AcpSavedSession, title: string | null) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || changingSaved) return
    changingSaved = s.session_id
    try {
      await api.acpChangeSaved(id, s.agent, s.session_id, title)
      savedAcpChanged(tab.host.id, s.session_id, title)
    } catch (e) {
      showNotice(errorText(e))
    } finally {
      changingSaved = ''
    }
  }
  function openSavedMenu(s: AcpSavedSession, x: number, y: number) {
    const name = savedName(s)
    const off = tab.state !== 'open' || !!changingSaved
    cardMenu = {
      x,
      y,
      title: `${name} · ${s.label}`,
      subtitle: s.cwd,
      items: [
        { label: t('agent.acpResume'), icon: MessageSquareText, disabled: tab.state !== 'open' || !!resumingAcpId, run: () => void resumeSavedAcp(s) },
        ...(s.can_rename
          ? [{
              label: t('agent.rename'), icon: Pencil, disabled: off,
              run: async () => {
                const next = (await askText(t('agent.renameTitle', { name }), t('agent.renameChatLabel'), name, t('agent.rename')))?.trim()
                if (next && next !== s.title) await changeSaved(s, next)
              },
            }]
          : []),
        ...(s.can_delete
          ? [
              'separator' as const,
              {
                label: t('agent.deleteSaved'), icon: Trash2, danger: true, disabled: off,
                run: async () => {
                  if (await confirm(t('agent.deleteSavedTitle', { name }), t('agent.deleteSavedText', { agent: s.label }), t('dialog.delete'))) await changeSaved(s, null)
                },
              },
            ]
          : []),
      ],
    }
  }

  async function renamePane(p: TmuxPane) {
    const id = terminalIdOf(tab.key)
    if (id === undefined) return
    const name = await askText(t('agent.renameTitle', { name: p.session_name }), t('agent.renameLabel'), p.session_name, t('agent.rename'))
    if (!name || name === p.session_name) return
    try {
      await api.tmuxRenameSession(id, p.pane_id, name)
      await refreshPanes()
    } catch (e) {
      showNotice(errorText(e))
    }
  }

  async function killPane(p: TmuxPane) {
    const id = terminalIdOf(tab.key)
    if (id === undefined) return
    const text =
      p.agent === 'tmux'
        ? t('agent.killShellText', { dir: p.cwd })
        : t('agent.killText', { agent: p.agent_label, dir: p.cwd, state: stateLabel(p.state).toLowerCase() })
    if (!(await confirm(t('agent.killTitle', { name: p.session_name }), `${text} ${t('agent.killTabHint')}`, t('agent.killOk')))) return
    try {
      await api.tmuxKillSession(id, p.pane_id)
      await refreshPanes()
    } catch (e) {
      showNotice(errorText(e))
    }
  }
  /** ACP agents another device started on this host: joined from here on a click. */
  const elsewhereAcp = $derived((tab.acpRunning ?? []).filter((r) => !r.here))
  let joiningKeep = $state('')
  async function joinElsewhere(r: RunningAcp) {
    if (joiningKeep || tab.state !== 'open') return
    joiningKeep = r.keep
    sendError = ''
    try {
      // A chat of this device on the same conversation is a stale copy: the joined one replaces it.
      const copy = hostAcpSessions.find((a) => a.sessionId === r.session_id)
      if (copy) {
        if (!(await reopenAcp(copy.tabKey, r))) throw new Error(copy.error || t('agent.disconnected'))
      } else {
        await startAcpSession(tab.key, r.agent, r.label, r.cwd, undefined, undefined, r.keep)
      }
      setSessionPicker(false)
    } catch (e) {
      sendError = errorText(e)
      showNotice(errorText(e))
    } finally {
      joiningKeep = ''
    }
  }
  const savedAcpList = $derived.by(() => {
    const activeIds = new Set([...hostAcpSessions.map((a) => a.sessionId), ...elsewhereAcp.map((r) => r.session_id)])
    // Newest first; a session with no time goes last.
    const at = (s: { updated_at: string }) => Date.parse(s.updated_at) || 0
    return (tab.acpSavedSessions ?? []).filter((s) => !activeIds.has(s.session_id)).sort((a, b) => at(b) - at(a))
  })
  /** When a saved session was last used: the time within a day, the date before that. */
  function usedAt(iso: string): string {
    const ms = Date.parse(iso)
    if (!ms) return ''
    const d = new Date(ms)
    return Date.now() - ms < 86_400_000
      ? d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
      : d.toLocaleDateString([], { day: 'numeric', month: 'short', ...(d.getFullYear() !== new Date().getFullYear() ? { year: 'numeric' } : {}) })
  }
  let resumingAcpId = $state('')
  let filesOpen = $state(false)
  let drawerTab = $state<'files' | 'diff' | 'checkpoints'>('files')
  let diffData = $state<GitDiffResult | null>(null)
  let diffLoading = $state(false)
  let diffError = $state('')
  let interactiveTui = $state<string | null>(null)
  /** The agent's quota is gone (its screen says so): when it comes back, how to switch account. */
  let quota = $state<Quota | null>(null)
  let quotaCopied = $state(false)

  // Phase 2: Per-turn Git Checkpoints
  let checkpoints = $state<GitCheckpoint[]>([])
  let cpLoading = $state(false)
  let cpError = $state('')
  let cpBusy = $state(false)

  // Phase 2: Mid-thread Handoff
  let handoffOpen = $state(false)
  let handoffAgent = $state<AgentKind>('codex')
  let handoffName = $state('')
  let handoffBusy = $state(false)
  let handoffError = $state('')

  // Phase 2: Direct ACP (JSON-RPC 2.0 over SSH stdio) — live state lives in sessions.svelte.ts
  // so it survives Editor, Files, Inbox, Hosts, Back gestures, and tab switches!
  let acpOpen = $state(false)
  let acpAgents = $state<AcpAgentInfo[]>([])
  let acpDiscovering = $state(false)
  let acpDir = $state('')
  let acpStarting = $state(false)
  let acpError = $state('')
  // The agent picked in the launcher: it starts with the «Запустить» button, like a tmux session.
  let acpPick = $state('')
  /** Agents that work in more than one folder (`additionalDirectories`). */
  const MORE_DIRS: AgentKind[] = ['claude', 'codex', 'antigravity']
  let acpDirs = $state<string[]>([])
  /** The folder being picked is one more, not the chat's own. */
  let pickingMore = $state(false)
  // Antigravity's launch flags; running without questions is asked about, and never remembered.
  let acpSandbox = $state(false)
  let acpSkip = $state(false)
  async function toggleSkip(box: HTMLInputElement) {
    if (box.checked && !(await confirm(t('agent.riskyTitle'), t('agent.riskyText', { mode: t('agent.skipPerms') }), t('agent.riskyOk')))) box.checked = false
    acpSkip = box.checked
  }
  // An agent that wants signing in on the host first: the command for it (pasted on request).
  let loginCmd = $state('')
  /** The launcher's message for a failed ACP start; a sign-in the agent asks for is spelled out. */
  function acpFailed(e: unknown): string {
    const text = errorText(e)
    const m = /ACP_LOGIN\|([^\n|]*)/.exec(text + ' ' + String((e as { message?: string })?.message ?? e))
    loginCmd = m ? m[1].trim() : ''
    return m ? t('agent.acpLogin') : text
  }

  const acpSess = $derived(acpSessionOf(tab.acpId))
  /** This chat's conversation goes on in an agent another device started: this one is a copy. */
  const staleOf = $derived(acpSess && !acpSess.closed ? elsewhereAcp.find((r) => r.session_id === acpSess.sessionId) : undefined)
  const hostAcpSessions = $derived(acpSessionsForHost(tab.host.id))
  const acpPerm = $derived(acpSess?.perm ?? null)
  const acpQuestion = $derived(acpSess?.question ?? null)

  let acpQSelections = $state<Record<number, string[]>>({})
  let acpQCustom = $state<Record<number, string>>({})
  let lastAcpQReqId = ''
  $effect(() => {
    const reqId = acpQuestion?.requestId ?? ''
    if (reqId !== lastAcpQReqId) {
      lastAcpQReqId = reqId
      acpQSelections = {}
      acpQCustom = {}
    }
  })

  const displayMessages = $derived(acpSess ? acpSess.messages : messages)
  /** A long chat opens at its end: this many of its last messages are drawn, earlier ones as it is
   *  scrolled up (all of a long conversation at once took seconds to draw). */
  const SHOW_STEP = 40
  let shown = $state(SHOW_STEP)
  const shownKey = $derived(acpSess ? `acp:${acpSess.acpId}` : `pane:${tab.key}`)
  let shownFor = ''
  $effect(() => {
    if (shownKey !== shownFor) {
      shownFor = shownKey
      shown = SHOW_STEP
    }
  })
  const firstShown = $derived(Math.max(0, displayMessages.length - shown))
  const shownMessages = $derived(firstShown ? displayMessages.slice(firstShown) : displayMessages)
  let loadingWhole = $state(false)

  /** Earlier messages drawn above, the ones on screen staying where they are. */
  function showOlder() {
    if (!feedEl || firstShown === 0) return
    const fromBottom = feedEl.scrollHeight - feedEl.scrollTop
    shown += SHOW_STEP
    requestAnimationFrame(() => {
      if (feedEl) feedEl.scrollTop = feedEl.scrollHeight - fromBottom
    })
  }

  async function loadWhole() {
    if (!acpSess || loadingWhole) return
    loadingWhole = true
    try {
      await loadWholeAcpChat(acpSess.tabKey)
    } finally {
      loadingWhole = false
    }
  }


  const isBusy = $derived(acpSess ? acpSess.busy : busy)
  /** A message written now waits for the running prompt's answer (see `acpQueues`). */
  const queues = $derived(acpQueues(acpSess))
  /** What the ACP agent is doing now: its last step not ended. */
  const currentStep = $derived(acpSess?.busy ? [...(acpSess.messages.at(-1)?.tools ?? [])].reverse().find((x) => x.endedAt === undefined) : undefined)
  const plan = $derived(acpSess?.plan ?? [])
  const planDone = $derived(plan.filter((p) => p.status === 'completed').length)
  let planOpen = $state(true)
  const effectiveAgent = $derived(acpSess?.agent ?? pane?.agent)
  const switchHow = $derived(accountSwitch(effectiveAgent))
  /** An ACP agent out of its limit: its error says so, or its last answer (Claude). */
  const acpQuota = $derived.by(() => {
    if (!acpSess) return null
    const fromError = acpSess.error ? quotaInfo(acpSess.error) : null
    if (fromError) return fromError
    const last = acpSess.messages.at(-1)
    return !acpSess.busy && last?.role === 'agent' ? quotaInfo(last.text) : null
  })
  const wake = $derived(wakeOf(tab.key))
  /** «Wake later» open: with the limit's return to offer, when known. */
  let wakeDialog = $state<{ suggested?: number } | null>(null)
  /** The wake-up: a message (the last one written, else «Continue») to this agent at `at`. */
  function wakeAt(at: number, text?: string) {
    scheduleWake({ hostId: tab.host.id, tabKey: tab.key, paneId: acpSess ? undefined : pane?.pane_id, label: acpSess?.label ?? pane?.agent_label ?? tab.host.name, at, text })
    wakeDialog = null
  }
  function wakeWhen(at: number) {
    const d = new Date(at)
    const time = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
    return d.toDateString() === new Date().toDateString() ? time : `${d.toLocaleDateString([], { day: 'numeric', month: 'short' })} ${time}`
  }
  /** The limit's return as this chat last heard it (offered in «Wake later»). */
  const limitBack = (): number | undefined => {
    const q = acpQuota ?? quota
    const at = q ? resetAt(q.reset) : null
    return at ? at + 60_000 : undefined
  }
  /** ACP adapters that come apart from their agent's CLI: how to get them on the host. */
  // Into ~/.local (on the PATH ACP starts with): no sudo. npm packages, or the vendor's own
  // installer (Goose, Mistral Vibe), as the ACP registry gives them (2026-12-12).
  const npmInstall = (pkg: string) => `npm i -g --prefix ~/.local ${pkg}`
  const ACP_INSTALL: Partial<Record<string, string>> = {
    claude: npmInstall('@agentclientprotocol/claude-agent-acp'),
    codex: npmInstall('@agentclientprotocol/codex-acp @openai/codex'),
    opencode: npmInstall('opencode-ai'),
    copilot: npmInstall('@github/copilot'),
    qwen: npmInstall('@qwen-code/qwen-code'),
    kimi: npmInstall('@moonshot-ai/kimi-code'),
    cline: npmInstall('cline'),
    auggie: npmInstall('@augmentcode/auggie'),
    grok: npmInstall('@xai-official/grok'),
    kilo: npmInstall('@kilocode/cli'),
    goose: 'curl -fsSL https://github.com/aaif-goose/goose/releases/download/stable/download_cli.sh | CONFIGURE=false bash',
    vibe: 'curl -LsSf https://mistral.ai/vibe/install.sh | bash',
  }
  // The npm agents need Node.js 22+ (Debian/Ubuntu ship 18, which they refuse): the official
  // Node 24 LTS build into ~/.local, its checksum checked, no sudo.
  const NODE_INSTALL =
    'A=$(uname -m); case $A in x86_64) A=x64;; aarch64) A=arm64;; esac; U=https://nodejs.org/dist/latest-v24.x; ' +
    '(cd /tmp && F=$(curl -fsSL $U/SHASUMS256.txt | grep -o "node-v[0-9.]*-linux-$A.tar.xz" | head -1) && curl -fsSLO $U/$F && ' +
    'curl -fsSL $U/SHASUMS256.txt | grep " $F$" | sha256sum -c - && mkdir -p ~/.local && tar -xJf $F -C ~/.local --strip-components=1 && rm -f $F) && ' +
    'export PATH=~/.local/bin:$PATH && '
  const installCmd = (ag: AcpAgentInfo) => (ag.needs_node ? NODE_INSTALL : '') + (ag.available ? '' : (ACP_INSTALL[ag.agent] ?? ''))
  let installNote = $state<{ agent: string; text: string } | null>(null)
  async function pasteLogin() {
    await pasteCmd('login', loginCmd)
  }
  async function pasteInstall(ag: AcpAgentInfo) {
    await pasteCmd(ag.agent, installCmd(ag))
  }
  async function pasteCmd(agent: string, cmd: string) {
    if (await pasteIntoHostCli(tab.key, cmd)) {
      acpOpen = false
      return
    }
    // No shell to put it in (not connected): copied instead.
    try {
      await api.writeClipboard(cmd)
      installNote = { agent, text: t('agent.acpCopied') }
    } catch {
      installNote = { agent, text: t('agent.acpCopyFail') }
    }
  }
  const effectiveCwd = $derived(acpSess?.cwd || currentCwd || pane?.cwd || '')

  const canInteract = $derived(tab.state === 'open' && ((!!acpSess && !acpSess.closed) || (!tab.acpId && !!pane)))

  // New Session / Git Worktree modal state
  let spawnOpen = $state(false)
  let spawnName = $state('')
  let spawnDir = $state('')
  let spawnAgent = $state<AgentKind>('antigravity')
  let spawnWorktree = $state(false)
  let spawnBranch = $state('')
  let spawnBase = $state('')
  let spawnPrompt = $state('')
  let spawnRunSetup = $state(false)
  let spawnBusy = $state(false)
  let spawnError = $state('')
  let repoInfo = $state<GitRepoInfo | null>(null)
  let filesDir = $state('')
  let filesEntries = $state<EntryView[]>([])
  let filesLoading = $state(false)
  let filesError = $state('')
  let filesFilter = $state('')

  let draft = $state('')
  let sendAsFilePref = $state<boolean | null>(null)
  let sending = $state(false)
  let sendError = $state('')

  const draftLines = $derived(draft ? draft.split('\n').length : 0)
  const isLongDraft = $derived(draft.length >= 1000 || draftLines >= 14)
  const effectiveSendAsFile = $derived(
    sendAsFilePref !== null ? sendAsFilePref : draft.length >= 2000 || draftLines >= 22,
  )
  // The next message's files: kept by the draft's key outside this view, so a rebuilt view (a
  // reconnect, a tab switch) still has them, as it has the draft.
  const attachKey = $derived(draftStorageKey())
  const attachments = $derived(attachmentsOf(attachKey))
  let zoomed = $state<string | null>(null)
  $effect(() => {
    if (!zoomed) return
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), (zoomed = null))
    window.addEventListener('keydown', esc, true)
    return () => window.removeEventListener('keydown', esc, true)
  })
  let attachPrompt = $state(loadAttachPrompt())
  let attachPromptOpen = $state(false)
  let selectedModelHint = $state('')
  const effectiveModels = $derived(acpSess ? acpSess.models : liveModels)
  const effectiveModelHint = $derived(acpSess ? acpSess.currentModel : selectedModelHint)
  const effectiveUsage = $derived.by((): UsageMetrics | null => {
    if (!acpSess) return effectiveAgent ? withLimits(usage, tab.host.id, effectiveAgent, usage?.model ?? '') : usage
    const ctxPct = acpSess.usageSize > 0 ? Math.min(100, Math.round((acpSess.usageUsed / acpSess.usageSize) * 1000) / 10) : null
    const fmtTok = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)}M` : n >= 1000 ? `${Math.round(n / 1000)}k` : String(n))
    const own: UsageMetrics = {
      model: acpSess.currentModel || null,
      context_pct: ctxPct,
      context_detail: acpSess.usageSize > 0 ? `${fmtTok(acpSess.usageUsed)} / ${fmtTok(acpSess.usageSize)}` : null,
      limit_5h_pct: null,
      limit_5h_detail: null,
      limit_weekly_pct: null,
      limit_weekly_detail: null,
    }
    return withLimits(own, tab.host.id, acpSess.agent, acpSess.currentModel)
  })
  let dragOver = $state(false)
  let notice = $state('')

  // Single-line reasoning group toggle per agent message + individual tool expansion inside it.
  let expandedTools = $state<Record<string, boolean>>({})

  let feedEl = $state<HTMLDivElement | null>(null)
  let inputEl = $state<HTMLTextAreaElement | null>(null)
  let fileInputEl = $state<HTMLInputElement | null>(null)
  let galleryInputEl = $state<HTMLInputElement | null>(null)
  let cameraInputEl = $state<HTMLInputElement | null>(null)
  let stickBottom = $state(true)
  let activePaneKey = ''

  // Typing performance guards: avoid synchronous reflow & storage writes mid-keystroke.
  let lastTypedAt = 0
  let draftSaveTimer: ReturnType<typeof setTimeout> | undefined
  let resizeRaf = 0
  let lastLineEst = 1

  const uploadingCount = $derived(attachments.filter((a) => a.uploading).length)
  const uploadedCount = $derived(attachments.filter((a) => !a.uploading && a.remotePath).length)

  const agentColor = (kind?: AgentKind): string => {
    switch (kind) {
      case 'claude': return '#d97757'
      case 'codex': return '#10a37f'
      case 'antigravity': return '#6366f1'
      case 'opencode': return '#0ea5e9'
      case 'aider': return '#22c55e'
      case 'gemini': return '#3b82f6'
      case 'goose': return '#f59e0b'
      case 'copilot': return '#8b5cf6'
      case 'qwen': return '#615ced'
      case 'kimi': return '#0f172a'
      case 'cline': return '#2563eb'
      case 'auggie': return '#14b8a6'
      case 'grok': return '#111827'
      case 'kilo': return '#eab308'
      case 'vibe': return '#fa500f'
      default: return '#64748b'
    }
  }

  function showNotice(msg: string) {
    notice = msg
    setTimeout(() => {
      if (notice === msg) notice = ''
    }, 4500)
  }

  // ---- Persistent unsent draft storage (survives accidental app close!) ----

  function draftStorageKey(): string {
    if (acpSess) return acpDraftKey(tab.host.id, acpSess.sessionId)
    const p = pane
    return `${tab.host.id}::${p ? `${p.session_name}::${p.pane_id}` : 'default'}`
  }

  function scheduleDraftSave() {
    clearTimeout(draftSaveTimer)
    const key = draftStorageKey()
    const val = draft
    draftSaveTimer = setTimeout(() => writeDraft(key, val), 250)
  }

  // Android Back gesture: close overlays first, then return to the Tmux Session Picker screen,
  // and only from the Tmux Session Picker return to Hosts (and then exit the app).
  $effect(() =>
    registerBackHandler(() => {
      if (zoomed) {
        zoomed = null
        return true
      }
      if (spawnOpen) {
        spawnOpen = false
        return true
      }
      if (handoffOpen) {
        handoffOpen = false
        return true
      }
      if (acpOpen) {
        acpOpen = false
        return true
      }
      if (filesOpen) {
        filesOpen = false
        return true
      }
      if (pickerOpen) {
        pickerOpen = false
        return true
      }
      if (keypadOpen) {
        keypadOpen = false
        return true
      }
      if (!sessionPickerView) {
        setSessionPicker(true)
        if (tab.state === 'open') void refreshPanes()
        return true
      }
      return false
    }),
  )

  // Flush draft immediately if app is backgrounded or closed!
  $effect(() => {
    const flush = () => writeDraft(draftStorageKey(), draft)
    const onVis = () => {
      if (document.visibilityState === 'hidden') flush()
    }
    window.addEventListener('pagehide', flush)
    window.addEventListener('beforeunload', flush)
    document.addEventListener('visibilitychange', onVis)
    return () => {
      clearTimeout(draftSaveTimer)
      flush()
      window.removeEventListener('pagehide', flush)
      window.removeEventListener('beforeunload', flush)
      document.removeEventListener('visibilitychange', onVis)
    }
  })

  // Auto-scroll when live ACP chunks arrive, and restore ACP draft when switching into an ACP tab.
  $effect(() => {
    if (!acpSess) return
    void acpSess.messages.length
    void acpSess.messages.at(-1)?.text.length
    void acpSess.question?.requestId
    void acpSess.perm?.requestId
    if (stickBottom) scrollBottom()
  })
  $effect(() => {
    if (!acpSess) return
    const key = `${tab.host.id}::acp::${acpSess.sessionId}`
    if (key === activePaneKey) return
    if (activePaneKey) writeDraft(activePaneKey, draft)
    activePaneKey = key
    draft = readDraft(key)
    queueMicrotask(() => scheduleResize(true))
  })

  // Load cached history & persisted draft whenever active pane changes (tmux tabs only).
  $effect(() => {
    if (tab.acpId !== undefined) return
    const p = pane
    if (!p) {
      activePaneKey = ''
      return
    }
    const key = `${tab.host.id}::${p.session_name}::${p.pane_id}`
    if (key === activePaneKey) return
    if (activePaneKey) writeDraft(activePaneKey, draft)
    activePaneKey = key
    lastHash = ''
    pollError = ''
    currentCwd = p.cwd || '/'
    filesDir = p.cwd || '/'
    usage = null
    liveModels = []
    lastProbeAt = 0
    activePrompt = null
    customAnswer = ''
    selectedModelHint = ''
    const saved = loadSessionHistory(tab.host.id, p.session_name, p.pane_id)
    messages = saved?.messages ?? []
    draft = readDraft(key)
    busy = false
    statusLine = ''
    queueMicrotask(() => scheduleResize(true))
    scrollBottom(true)
  })

  // Panes listed once the connection is up, if nothing listed them yet (non-ACP tabs only). Once:
  // a host with no tmux listed again and again while the menu was open.
  $effect(() => {
    if (tab.acpId !== undefined) return
    if (tab.state === 'open' && termId !== undefined && !tab.tmuxChecked && !loadingPanes) {
      refreshPanes()
    }
  })

  async function refreshPanes() {
    loadingPanes = true
    try {
      const list = await onRefreshPanes()
      if (tab.acpId !== undefined) {
        tab.tmuxPanes = list
      } else if (PARSER_CHAT && tab.view === 'chat' && !tab.tmuxPane && !tab.choosingSession && !tab.restoringSession && list.length > 0) {
        // Only the parsed chat (off) shows a pane by itself. Before, a terminal chosen while the
        // list was on its way went into the first tmux session: the one another tab already showed.
        onSelectPane(list[0])
      }
    } finally {
      loadingPanes = false
    }
  }

  // Live capture polling without stalling active typing.
  async function pollOnce(force = false) {
    if (!PARSER_CHAT) return
    const id = terminalIdOf(tab.key)
    const p = pane
    if (id === undefined || !p || tab.state !== 'open' || tab.acpId !== undefined) return
    // Skip live capture while probing or while browsing the session picker screen.
    if (probingNow || (!force && sessionPickerView)) return
    // While actively typing on mobile, skip non-forced polls for 450ms so keyboard input stays 60/120fps.
    if (!force && Date.now() - lastTypedAt < 450) return
    try {
      const cap = await api.tmuxCapture(id, p.pane_id, 600)
      pollError = ''
      if (cap.cwd) {
        currentCwd = cap.cwd
        if (!filesDir) filesDir = cap.cwd
      }
      if (cap.usage) usage = mergeUsage(usage, cap.usage)
      if (!force && cap.hash === lastHash) {
        busy = cap.busy
        return
      }
      lastHash = cap.hash
      const parsed = parseTranscript(cap.content, cap.agent || p.agent)
      busy = cap.busy || parsed.busy
      statusLine = parsed.statusLine
      activePrompt = parsed.prompt ?? null
      interactiveTui = cap.interactive_tui ?? null
      quota = parsed.prompt ? null : quotaInfo(cap.content)
      const asks = parsed.prompt && parsed.prompt.kind !== 'agents'
      const liveState: AgentState = asks
        ? 'blocked'
        : cap.state ?? (busy ? 'working' : 'idle')
      reportAgentState(
        tab.host.id,
        tab.host.name,
        p,
        liveState,
        (asks ? parsed.prompt?.question : undefined) ?? cap.state_reason ?? parsed.statusLine ?? '',
      )
      const prevCount = messages.length
      const prevLastLen = messages[messages.length - 1]?.text.length ?? 0
      const merged = mergeMessages(messages, parsed.messages)
      messages = merged
      saveSessionHistory({
        hostId: tab.host.id,
        sessionName: p.session_name,
        paneId: p.pane_id,
        agent: cap.agent || p.agent,
        agentLabel: cap.agent_label || p.agent_label,
        cwd: cap.cwd || p.cwd,
        messages: merged,
      })
      const grew = merged.length !== prevCount || (merged[merged.length - 1]?.text.length ?? 0) !== prevLastLen
      const activelyTyping = Date.now() - lastTypedAt < 4000
      if (grew && !activelyTyping) scrollBottom()
    } catch (e) {
      pollError = errorText(e)
    }
  }

  function mergeUsage(prev: UsageMetrics | null, next: UsageMetrics): UsageMetrics {
    return {
      model: next.model ?? prev?.model ?? null,
      context_pct: next.context_pct ?? prev?.context_pct ?? null,
      context_detail: next.context_detail ?? prev?.context_detail ?? null,
      limit_5h_pct: next.limit_5h_pct ?? prev?.limit_5h_pct ?? null,
      limit_5h_detail: next.limit_5h_detail ?? prev?.limit_5h_detail ?? null,
      limit_weekly_pct: next.limit_weekly_pct ?? prev?.limit_weekly_pct ?? null,
      limit_weekly_detail: next.limit_weekly_detail ?? prev?.limit_weekly_detail ?? null,
    }
  }

  // Silent background SSH probe for live context tokens, 5h/weekly quota & real model list (never writes to tmux!).
  async function probeAgent(force = false) {
    const id = terminalIdOf(tab.key)
    const p = pane
    // An ACP session reports its context itself; its 5h/weekly limits come from this probe too.
    const acp = acpSess && !acpSess.closed ? acpSess : null
    if ((!acp && (id === undefined || !p)) || tab.state !== 'open' || probingNow) return
    // An ACP agent tells its limits after each turn by itself; asked now and then for the rest.
    if (!force && Date.now() - lastProbeAt < (acp ? 110_000 : 40_000)) return
    probingNow = true
    probing = true
    lastProbeAt = Date.now()
    try {
      if (acp) {
        // The agent's own answer first (half a second, no request of ours to the service).
        const model = acp.currentModel || ''
        const told = await api.acpQuota(acp.acpId).catch(() => null)
        if (told) keepLimits(tab.host.id, acp.agent, model, told)
        else if (id !== undefined) keepLimits(tab.host.id, acp.agent, model, (await api.tmuxProbeAgent(id, '', acp.agent, acp.cwd || '', model)).usage)
        return
      }
      const res = await api.tmuxProbeAgent(id!, p!.pane_id, p!.agent, currentCwd || p!.cwd || '', usage?.model ?? selectedModelHint)
      if (res.usage) {
        usage = mergeUsage(usage, res.usage)
        keepLimits(tab.host.id, p!.agent, usage.model ?? '', res.usage)
      }
      if (res.models && res.models.length > 0) liveModels = res.models
    } catch {
      // silent background probe never interrupts chat UX
    } finally {
      probingNow = false
      probing = false
    }
  }

  $effect(() => {
    const id = termId
    const paneId = pane?.pane_id ?? (acpSess && !acpSess.closed ? `acp:${acpSess.acpId}` : undefined)
    const open = tab.state === 'open'
    const acpAgent = acpSess?.agent
    if ((id === undefined && !acpAgent) || !paneId || !open) return
    // Back on a tab whose limits are of this minute: nothing to ask.
    const fresh = acpAgent && untrack(() => Date.now() - limitsAt(tab.host.id, acpAgent, acpSess?.currentModel ?? '') < 60_000)
    const initTimer = setTimeout(() => !fresh && void probeAgent(true), 80)
    const stop = whileVisible(() => void probeAgent(false), 45_000)
    return () => {
      clearTimeout(initTimer)
      stop()
    }
  })

  async function answerPromptOption(opt: PromptOption) {
    const id = terminalIdOf(tab.key)
    const p = pane
    const pr = activePrompt
    if (id === undefined || !p || !pr || answering) return
    answering = true
    sendError = ''
    try {
      if (pr.kind === 'confirm' && opt.key) {
        await api.tmuxSendKeys(id, p.pane_id, [opt.key, 'Enter'])
      } else {
        const curIdx = Math.max(0, pr.options.findIndex((o) => o.selected))
        const targetIdx = pr.options.findIndex((o) => o.index === opt.index)
        const keys: string[] = []
        if (targetIdx >= 0) {
          const delta = targetIdx - curIdx
          for (let i = 0; i < Math.abs(delta); i++) keys.push(delta > 0 ? 'Down' : 'Up')
        }
        keys.push(pr.multiSelect ? 'Space' : 'Enter')
        await api.tmuxSendKeys(id, p.pane_id, keys)
      }
      setTimeout(() => void pollOnce(true), 220)
    } catch (e) {
      sendError = errorText(e)
    } finally {
      answering = false
    }
  }

  async function submitCustomAnswer() {
    const id = terminalIdOf(tab.key)
    const p = pane
    const pr = activePrompt
    const val = customAnswer.trim()
    if (id === undefined || !p || !val || answering) return
    answering = true
    sendError = ''
    try {
      const otherOpt = pr?.options.find((o) => o.isOther)
      if (pr && otherOpt) {
        const curIdx = Math.max(0, pr.options.findIndex((o) => o.selected))
        const targetIdx = pr.options.findIndex((o) => o.index === otherOpt.index)
        const keys: string[] = []
        const delta = targetIdx - curIdx
        for (let i = 0; i < Math.abs(delta); i++) keys.push(delta > 0 ? 'Down' : 'Up')
        keys.push('Enter')
        await api.tmuxSendKeys(id, p.pane_id, keys)
        await new Promise((r) => setTimeout(r, 150))
      }
      await api.tmuxSend(id, p.pane_id, val, true)
      customAnswer = ''
      setTimeout(() => void pollOnce(true), 260)
    } catch (e) {
      sendError = errorText(e)
    } finally {
      answering = false
    }
  }

  $effect(() => {
    const id = termId
    const p = pane
    const open = tab.state === 'open'
    if (id === undefined || !p || !open) return
    let stopped = false
    let timer: ReturnType<typeof setTimeout> | undefined
    const loop = async () => {
      if (stopped) return
      await pollOnce(false)
      if (stopped) return
      timer = setTimeout(loop, busy || sending ? 750 : 1600)
    }
    loop()
    return () => {
      stopped = true
      if (timer) clearTimeout(timer)
    }
  })

  // Tauri native OS file drag-and-drop onto the chat window.
  $effect(() => {
    let off: (() => void) | undefined
    let gone = false
    api
      .onFileDrop((e) => {
        if (e.kind === 'over') dragOver = true
        else if (e.kind === 'leave') dragOver = false
        else if (e.kind === 'drop') {
          dragOver = false
          if (e.paths.length) void attachLocalPaths(e.paths)
        }
      })
      .then((fn) => (gone ? fn() : (off = fn)))
      .catch(() => {})
    return () => {
      gone = true
      off?.()
    }
  })

  /** Text of the feed is selected: it stays under the finger while the agent writes on. */
  function selecting() {
    const s = getSelection()
    return !!s && !s.isCollapsed && !!feedEl?.contains(s.anchorNode)
  }

  function scrollBottom(force = false) {
    if (!force && (!stickBottom || selecting())) return
    queueMicrotask(() => {
      if (feedEl) feedEl.scrollTop = feedEl.scrollHeight
    })
  }

  // ---- The chat's opening: its place kept, its drawing hidden until it settles ----
  /** The chat as `chatview.ts` keeps its place: its session (ACP) or its pane (tmux). */
  const viewKey = $derived(
    acpSess
      ? `acp:${tab.host.id}:${acpSess.sessionId || acpSess.acpId}`
      : pane
        ? `pane:${tab.host.id}:${pane.session_name}:${pane.pane_id}`
        : '',
  )
  /** The feed is being drawn (messages, their text and pictures laying out, the chat's past read):
   *  a veil with a ring over it, the composer free. */
  let settling = $state(false)
  /** Where the feed is held while it settles: a scroll from the top, or (null) its end. */
  let holdAt: number | FeedPlace | null = null
  let settleTick: ReturnType<typeof setInterval> | undefined
  let viewFor = ''
  const chatLoading = $derived(displayMessages.length > 0 && settling)

  function holdPlace() {
    if (!feedEl) return
    if (typeof holdAt === 'number') feedEl.scrollTop = holdAt
    else if (holdAt) toFeedPlace(feedEl, holdAt)
    else if (stickBottom) feedEl.scrollTop = feedEl.scrollHeight
  }

  /** Held in place until the feed's height stays the same a moment (at most a few seconds; while
   *  the chat's past is read, until it is). */
  function settle(at: number | FeedPlace | null) {
    holdAt = at
    settling = true
    clearInterval(settleTick)
    const started = performance.now()
    let lastH = -1
    let quietSince = started
    holdPlace()
    settleTick = setInterval(() => {
      if (!feedEl) return
      const now = performance.now()
      if (feedEl.scrollHeight !== lastH) {
        lastH = feedEl.scrollHeight
        quietSince = now
        holdPlace()
      }
      const reading = (!!acpSess?.replaying && !acpSess.closed) || !!tab.restoringSession
      if ((!reading && now - quietSince > 300) || now - started > 15_000) endSettle()
    }, 50)
  }

  function endSettle() {
    clearInterval(settleTick)
    settleTick = undefined
    holdPlace()
    holdAt = null
    settling = false
    if (feedEl && !stickBottom) {
      place = feedPlace(feedEl)
      putAt = feedEl.scrollTop
    }
  }
  onDestroy(() => clearInterval(settleTick))

  // Once per chat shown, when its messages are there: back where it was left, else at its end.
  $effect(() => {
    const key = viewKey
    const n = displayMessages.length
    if (!feedEl || !key || viewFor === key) return
    if (!n) {
      // A new chat, empty on screen: its first messages are news, not a past to lay out unseen.
      if (acpSess && !acpSess.replaying && !tab.restoringSession && !chatView(key)) viewFor = key
      return
    }
    viewFor = key
    const v = chatView(key)
    untrack(() => {
      if (v && !v.stick && v.first < n) {
        shown = n - v.first
        stickBottom = false
        settle(v.at)
      } else {
        stickBottom = true
        settle(null)
      }
    })
  })

  // The chat's past read and laid out at once (ACP `ready`): the feed changes all over, so it is
  // hidden again while it settles where it was looked at.
  // It starts to be read (joined again, resumed) with the chat on screen: hidden from then on too.
  let wasReplaying = false
  $effect(() => {
    const now = !!acpSess?.replaying
    if (wasReplaying !== now && feedEl && !settling && viewFor) untrack(() => settle(stickBottom ? null : feedEl!.scrollTop))
    wasReplaying = now
  })

  function onFeedScroll() {
    // The feed got another size and is not put in its place yet: not the user's scroll.
    if (!feedEl || feedEl.clientWidth !== feedSize.w || feedEl.clientHeight !== feedSize.h) return
    const dist = feedEl.scrollHeight - feedEl.scrollTop - feedEl.clientHeight
    // What came below while text is selected is not the user's scroll up: followed again after.
    stickBottom = dist < 64 || (stickBottom && selecting() && feedEl.scrollTop >= lastTop)
    if (!settling && viewKey && displayMessages.length) {
      // Where the feed was put after a turn of the screen is the same place: taken anew each time,
      // it would drift, and near the end a turn and back would lose it.
      if (putAt < 0 || Math.abs(feedEl.scrollTop - putAt) > feedEl.clientHeight / 2) {
        place = feedPlace(feedEl)
        putAt = -1
      }
      keepChatView(viewKey, { first: firstShown, at: place?.place ?? null, stick: stickBottom })
    }
    // Scrolled up by the user to near the top: the earlier messages. Not when the feed changed
    // (the browser moves the view as messages come and go) nor in a short chat (all at once).
    const same = feedEl.scrollHeight === lastHeight
    if (same && feedEl.scrollTop < lastTop && feedEl.scrollTop < 300 && firstShown > 0) showOlder()
    lastTop = feedEl.scrollTop
    lastHeight = feedEl.scrollHeight
  }
  let lastTop = 0
  let lastHeight = 0

  // ---- The place read stays at a turn of the screen, and at the turn back ----
  let place: ReturnType<typeof feedPlace> = null
  /** The scroll at which the feed was put back (-1: the user has touched it since). */
  let putAt = -1
  let feedSize = { w: 0, h: 0 }
  $effect(() => {
    const feed = feedEl
    if (!feed) return
    feedSize = { w: feed.clientWidth, h: feed.clientHeight }
    const ro = new ResizeObserver(() => {
      const turned = feed.clientWidth !== feedSize.w
      if (!turned && feed.clientHeight === feedSize.h) return
      feedSize = { w: feed.clientWidth, h: feed.clientHeight }
      // Hidden (another tab in front): measured when shown.
      if (!feedSize.w || !feedSize.h) return
      if (settling) return holdPlace()
      if (stickBottom && (turned || !selecting())) feed.scrollTop = feed.scrollHeight
      else if (turned && place) {
        toFeedPlace(feed, place.place, place.el)
        putAt = feed.scrollTop
      }
      lastTop = feed.scrollTop
      lastHeight = feed.scrollHeight
    })
    ro.observe(feed)
    const touched = () => (putAt = -1)
    const by = ['pointerdown', 'wheel', 'keydown'] as const
    for (const e of by) feed.addEventListener(e, touched, { passive: true })
    return () => {
      ro.disconnect()
      for (const e of by) feed.removeEventListener(e, touched)
    }
  })

  // ---- Copy a whole message ----
  let copiedMsg = $state('')
  async function copyMsg(key: string, text: string) {
    try {
      await api.writeClipboard(text)
      copiedMsg = key
      setTimeout(() => copiedMsg === key && (copiedMsg = ''), 1500)
    } catch (e) {
      sendError = errorText(e)
    }
  }

  let composerHeight = 40
  let lastDraftLen = 0

  // Quick Actions: a result lands in the draft (the user still decides to send it).
  function quickToAgent(text: string) {
    draft = draft.trim() ? `${draft.trimEnd()}\n\n${text}` : text
    requestAnimationFrame(() => {
      scheduleResize(true)
      inputEl?.focus()
    })
  }

  async function quickOpenCli(paneId: string) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.acpId !== undefined) return
    try {
      // An hc action is no agent, so not listed: `hc attach` needs only its address.
      const target =
        (await api.tmuxList(id)).find((p) => p.pane_id === paneId) ??
        (paneId.startsWith('hc:') && pane ? { ...pane, pane_id: paneId, session_name: paneId.slice(3) } : undefined)
      if (!target) return
      tab.view = 'cli'
      tab.choosingSession = false
      tab.draft = false
      await syncCliToPane(tab.key, target)
    } catch (e) {
      sendError = errorText(e)
    }
  }

  // Jump-free textarea resize: never collapse a tall scrolled textarea to 40px while typing!
  function scheduleResize(force = false) {
    if (!inputEl) return
    const len = draft.length
    const growing = len >= lastDraftLen
    lastDraftLen = len
    if (!force && len > 0 && composerHeight >= 180 && growing) return
    const nl = (draft.match(/\n/g)?.length ?? 0) + 1
    const est = Math.max(nl, Math.ceil(len / 32))
    if (!force && est === lastLineEst && len > 0) return
    lastLineEst = est
    if (resizeRaf) cancelAnimationFrame(resizeRaf)
    resizeRaf = requestAnimationFrame(() => {
      resizeRaf = 0
      if (!inputEl) return
      if (!draft) {
        if (composerHeight !== 40) {
          composerHeight = 40
          inputEl.style.height = '40px'
        }
        return
      }
      const prevScroll = inputEl.scrollTop
      if (growing && !force) {
        // Growing: read scrollHeight directly without shrinking first (prevents Android WebView scroll jump).
        const next = Math.min(180, Math.max(composerHeight, inputEl.scrollHeight))
        if (next !== composerHeight) {
          composerHeight = next
          inputEl.style.height = `${next}px`
          inputEl.scrollTop = prevScroll
        }
        return
      }
      // Shrinking or forced reset: measure cleanly and immediately restore scrollTop.
      inputEl.style.height = '40px'
      const next = Math.min(180, Math.max(40, inputEl.scrollHeight))
      composerHeight = next
      inputEl.style.height = `${next}px`
      inputEl.scrollTop = prevScroll
    })
  }

  // ---- Slash commands (ACP): the agent's own list, and the app's for what the terminal has menus for ----

  type AppCommand = SlashItem & { alias: string[] }
  const appCommands = $derived.by((): AppCommand[] => {
    if (!acpSess) return []
    const all: AppCommand[] = [
      { text: '/model', alias: ['/effort'], description: t('agent.cmd.model'), hint: '', run: () => (modelOpen = true) },
      ...(acpSess.options.length ? [{ text: '/permissions', alias: ['/mode', '/approvals'], description: t('agent.cmd.permissions'), hint: '', run: () => (optionsOpen = true) }] : []),
      { text: '/new', alias: ['/clear'], description: t('agent.cmd.new'), hint: '', run: () => void newAcpChat() },
      ...(acpSess.features?.fork ? [{ text: '/fork', alias: ['/branch'], description: t('agent.forkHint'), hint: '', run: () => void forkChat() }] : []),
      { text: '/resume', alias: ['/sessions'], description: t('agent.cmd.resume'), hint: '', run: () => setSessionPicker(true) },
      { text: '/diff', alias: [], description: t('agent.cmd.diff'), hint: '', run: openDiffDrawer },
    ]
    // The agent's own command of that name is the agent's.
    return all.filter((c) => !agentCommands.some((a) => a.text === c.text))
  })
  const agentCommands = $derived(
    (acpSess?.commands ?? []).map((c): SlashItem => ({ text: c.name.startsWith('$') ? c.name : `/${c.name}`, description: c.description, hint: c.hint })),
  )
  /** Closed with Esc for the word as typed. */
  let slashOff = $state<string | null>(null)
  let slashAt = $state(0)
  const slashItems = $derived(acpSess && canInteract && slashOff !== draft ? (matchCommands(draft, [...appCommands, ...agentCommands]) ?? []) : [])
  /** What the command typed takes, while nothing is typed after it. */
  const slashHint = $derived(/^[/$]\S+ $/.test(draft) ? agentCommands.find((c) => c.text === draft.trim())?.hint : undefined)

  function runAppCommand(typed: string): boolean {
    const c = appCommands.find((c) => c.text === typed || c.alias.includes(typed))
    if (!c || agentCommands.some((a) => a.text === typed)) return false
    draft = ''
    writeDraft(draftStorageKey(), '')
    queueMicrotask(() => scheduleResize(true))
    c.run?.()
    return true
  }

  function pickSlash(c: SlashItem) {
    slashAt = 0
    if (c.run) return void runAppCommand(c.text)
    draft = `${c.text} `
    scheduleDraftSave()
    inputEl?.focus()
  }

  /** The commands' button: the list for a finger, with no `/` to look for on the keyboard. */
  function toggleSlash() {
    if (slashItems.length) {
      if (draft === '/') draft = ''
      else slashOff = draft
      return
    }
    slashOff = null
    slashAt = 0
    if (!draft.trim()) draft = '/'
    else sendError = t('agent.commandsFirst')
    inputEl?.focus()
  }

  /** Another chat with this agent, in the same folders. */
  async function openBeside(note: string, how: AcpStartHow) {
    const acp = acpSess
    if (!acp || acpStarting) return
    acpStarting = true
    showNotice(note)
    try {
      const f = acp.features
      await startAcpSession(tab.key, acp.agent, acp.label, acp.cwd || '~', null, undefined, undefined, undefined, { dirs: f?.dirs, sandbox: f?.sandbox, ...how })
      notice = ''
    } catch (e) {
      notice = ''
      sendError = acpFailed(e)
    } finally {
      acpStarting = false
    }
  }

  const newAcpChat = () => openBeside(t('agent.newChatStarting', { agent: acpSess?.label ?? '' }), {})

  // ---- A copy of the chat, whole or up to a message; the agent's goal and background tasks ----

  const forkChat = (cursor?: string, text?: string) => openBeside(t('agent.forking'), { fork: acpSess, cursor, draft: text })
  /** The agent tells the places a copy can end at (Claude, Codex); others copy the whole chat. */
  const cuts = $derived(!!acpSess?.features?.fork && acpSess.messages.some((m) => m.cursor))
  /** Back to before a message of the user's: its text waits in the new chat's composer. */
  function backTo(msg: ChatMessage, first: boolean) {
    const text = splitUserAttachments(msg.text).body
    // Before the very first message there is nothing to copy.
    if (first) void openBeside(t('agent.forking'), { draft: text })
    else void forkChat(msg.cursor, text)
  }

  const hasGoal = $derived(!!acpSess && ['claude', 'codex'].includes(acpSess.agent) && acpSess.commands.some((c) => c.name === 'goal'))
  /** `/goal …` as a message: setting and resuming start a turn of the agent's. */
  async function sayGoal(words: string) {
    const acp = acpSess
    if (!acp) return
    const text = `/goal ${words}`
    if (acpQueues(acp)) queueAcpPrompt(acp.acpId, text, text)
    else await sendAcpPrompt(acp.acpId, text, text)
  }
  async function askGoal() {
    const acp = acpSess
    if (!acp) return
    const text = (await askText(t('agent.goalTitle', { agent: acp.label }), t('agent.goalLabel'), acp.goal?.objective ?? '', t('agent.goalOk')))?.trim()
    if (text) await sayGoal(text.replace(/\s+/g, ' ')).catch((e) => (sendError = errorText(e)))
  }
  async function goalAction(action: 'pause' | 'resume' | 'clear') {
    const acp = acpSess
    if (!acp) return
    try {
      if (action === 'resume') await sayGoal('resume')
      else await api.acpGoal(acp.acpId, action)
    } catch (e) {
      sendError = errorText(e)
    }
  }
  async function stopTask(id: string) {
    if (!acpSess) return
    await api.acpStopTask(acpSess.acpId, id).catch((e) => (sendError = errorText(e)))
  }

  // ---- The agent's permission mode and other options (ACP) ----

  let optionsOpen = $state(false)
  /** The agent's options; Antigravity's with its launch flag as one more permission mode. */
  const options = $derived.by((): AcpOption[] => {
    const all = acpSess?.options ?? []
    const f = acpSess?.features
    if (acpSess?.agent !== 'antigravity' || !f) return all
    const mode = all.find((o) => o.category === 'mode') ?? { id: 'mode', name: 'Mode', category: 'mode', current: 'default', values: [{ id: 'default', label: 'Default', description: '' }] }
    const values = [...mode.values, { id: SKIP_MODE, label: 'Full access', description: '' }]
    return [{ ...mode, values, current: f.skip_permissions ? SKIP_MODE : mode.current }, ...all.filter((o) => o !== mode)]
  })
  const optionsText = $derived(optionsSummary(options))
  const optionFacts = $derived.by(() => {
    const f = acpSess?.features
    return [
      ...(f?.dirs.length ? [{ text: t('agent.factDirs', { dirs: f.dirs.join(', ') }) }] : []),
      ...(f?.sandbox ? [{ text: t('agent.factSandbox') }] : []),
    ]
  })
  const optionsRisky = $derived(options.some((o) => o.category === 'mode' && risky(o.current)))

  async function chooseOption(o: AcpOption, value: string) {
    const acp = acpSess
    const v = o.values.find((v) => v.id === value)
    if (!acp || !v) return
    if (o.category === 'mode' && risky(value) && !(await confirm(t('agent.riskyTitle'), t('agent.riskyText', { mode: valueName(o, v) }), t('agent.riskyOk')))) return
    sendError = ''
    try {
      if (o.category === 'mode' && (value === SKIP_MODE || acp.features?.skip_permissions)) {
        if (await restartAcp(acp.acpId, value === SKIP_MODE, value === SKIP_MODE ? 'default' : value)) rememberMode(acp.agent, value)
        return
      }
      await setAcpOption(acp.acpId, o.id, value)
      if (o.category === 'mode') rememberMode(acp.agent, value)
    } catch (e) {
      sendError = errorText(e)
    }
  }

  function onComposerInput() {
    slashAt = 0
    if (slashOff !== null && slashOff !== draft) slashOff = null
    lastTypedAt = Date.now()
    scheduleResize(false)
    scheduleDraftSave()
  }

  // CRITICAL INPUT ERGONOMICS:
  // - Ctrl+Enter / Cmd+Enter / Shift+Enter MUST insert '\n' and NEVER send!
  // - Plain Enter (desktop, not IME composing) sends the message.
  // - Ctrl+C / Ctrl+V / Ctrl+X / Ctrl+A remain 100% native.
  function onComposerKeydown(e: KeyboardEvent) {
    if (e.isComposing) return
    if (slashItems.length) {
      const at = Math.min(slashAt, slashItems.length - 1)
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault()
        slashAt = (at + (e.key === 'ArrowDown' ? 1 : slashItems.length - 1)) % slashItems.length
        return
      }
      if (e.key === 'Escape') {
        e.preventDefault()
        e.stopPropagation()
        slashOff = draft
        return
      }
      const plain = !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey
      // The name in full is sent as it is; a part of it is completed first.
      if (plain && (e.key === 'Tab' || (e.key === 'Enter' && !mobile && !slashItems.some((c) => c.text === draft)))) {
        e.preventDefault()
        pickSlash(slashItems[at])
        return
      }
    }
    if (e.key === 'Enter') {
      if (e.ctrlKey || e.metaKey) {
        e.preventDefault()
        insertNewlineAtCursor()
        return
      }
      if (e.shiftKey) {
        queueMicrotask(() => scheduleResize(true))
        return
      }
      if (e.altKey) {
        e.preventDefault()
        void sendMessage(true)
        return
      }
      if (!mobile) {
        e.preventDefault()
        void sendMessage()
      }
    }
  }

  function insertNewlineAtCursor() {
    const el = inputEl
    if (!el) {
      draft += '\n'
      scheduleDraftSave()
      return
    }
    const start = el.selectionStart ?? draft.length
    const end = el.selectionEnd ?? draft.length
    draft = draft.slice(0, start) + '\n' + draft.slice(end)
    scheduleDraftSave()
    queueMicrotask(() => {
      el.focus()
      el.setSelectionRange(start + 1, start + 1)
      scheduleResize(true)
    })
  }

  function onComposerPaste(e: ClipboardEvent) {
    const items = e.clipboardData?.files
    if (items && items.length > 0) {
      e.preventDefault()
      void attachBrowserFiles(Array.from(items))
    }
  }

  function onHtmlDragOver(e: DragEvent) {
    if (e.dataTransfer?.types?.includes('Files')) {
      e.preventDefault()
      dragOver = true
    }
  }

  function onHtmlDragLeave(e: DragEvent) {
    if (e.currentTarget === e.target) dragOver = false
  }

  function onHtmlDrop(e: DragEvent) {
    e.preventDefault()
    dragOver = false
    const files = e.dataTransfer?.files
    if (files && files.length > 0) {
      void attachBrowserFiles(Array.from(files))
    }
  }

  async function pickDesktopFiles() {
    if (inTauri && !mobile) {
      try {
        const paths = await api.tmuxPickFiles()
        if (paths.length) await attachLocalPaths(paths)
        return
      } catch (e) {
        sendError = errorText(e)
        return
      }
    }
    fileInputEl?.click()
  }

  // Enqueue ALL chosen files upfront so Send stays locked until EVERY file (e.g. 6/6) finishes uploading!
  async function attachLocalPaths(paths: string[]) {
    const key = attachKey
    const id = terminalIdOf(tab.key)
    if (id === undefined) {
      sendError = t('agent.disconnected')
      return
    }
    const cwd = currentCwd || pane?.cwd || '/tmp'
    const batch = paths.map((localPath, idx) => ({
      localPath,
      att: {
        id: `${Date.now()}-${idx}-${Math.random().toString(36).slice(2)}`,
        name: baseName(localPath),
        size: 0,
        uploading: true,
      } satisfies PendingAttachment,
    }))
    addAttachments(key, batch.map((b) => b.att))

    if (acpSess?.features?.image) {
      for (const { localPath, att } of batch) {
        if (!isImageName(att.name)) continue
        const file = api.localImage(localPath).then((b64) => base64File(b64, att.name))
        updateAttachment(att.id, { image: file.then(messageImage).catch(() => null) })
        void file.then((b) => updateAttachment(att.id, { previewUrl: URL.createObjectURL(b) })).catch(() => {})
      }
    }
    for (const { localPath, att } of batch) {
      try {
        const remotePath = await api.tmuxUploadLocal(id, cwd, localPath)
        updateAttachment(att.id, { uploading: false, remotePath })
      } catch (e) {
        const err = errorText(e)
        updateAttachment(att.id, { uploading: false, error: err })
        sendError = err
      }
    }
  }

  /** Base64 as a file of the type its name tells. */
  function base64File(b64: string, name: string): Blob {
    const bin = atob(b64)
    const bytes = new Uint8Array(bin.length)
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
    const ext = name.split('.').pop()?.toLowerCase() ?? ''
    return new Blob([bytes], { type: `image/${ext === 'jpg' ? 'jpeg' : ext}` })
  }

  /** The pictures attached, to go inside the message to an agent that takes them. */
  async function messageImages(acp: AcpLiveSession | undefined): Promise<AcpImage[]> {
    if (!acp?.features?.image) return []
    const found = await Promise.all(attachments.filter((a) => a.remotePath && a.image).slice(0, MAX_IMAGES).map((a) => a.image))
    return found.filter((i): i is AcpImage => !!i)
  }

  function readFileBytes(file: File): Promise<Uint8Array> {
    return file.arrayBuffer().then(
      (ab) => new Uint8Array(ab),
      () =>
        new Promise<Uint8Array>((resolve, reject) => {
          const reader = new FileReader()
          reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer))
          reader.onerror = () => reject(reader.error ?? new Error('Failed to read selected file'))
          reader.readAsArrayBuffer(file)
        }),
    )
  }

  function uint8ToBase64(bytes: Uint8Array): string {
    let bin = ''
    const step = 0x8000
    for (let i = 0; i < bytes.length; i += step) {
      bin += String.fromCharCode(...bytes.subarray(i, i + step))
    }
    return btoa(bin)
  }

  async function attachBrowserFiles(files: File[], onReadDone?: () => void) {
    const key = attachKey
    const id = terminalIdOf(tab.key)
    if (id === undefined) {
      onReadDone?.()
      sendError = t('agent.disconnected')
      return
    }
    const cwd = effectiveCwd || '/tmp'
    const CHUNK_SIZE = 1024 * 1024 // 1 MiB base64 chunks — streams 100+ MB videos with 0 UI freeze!
    const SMALL_LIMIT = 2 * 1024 * 1024 // <= 2 MiB: read eagerly before clearing input.value for thumbnails
    const batch = files.map((file, idx) => ({
      file,
      small: file.size <= SMALL_LIMIT,
      att: {
        id: `${Date.now()}-${idx}-${Math.random().toString(36).slice(2)}`,
        name: file.name || `capture-${Date.now()}.jpg`,
        size: file.size,
        bytesUploaded: 0,
        // Any size: the preview reads the file itself (screenshots are often over 2 MiB).
        previewUrl: isImageName(file.name, file.type) ? URL.createObjectURL(file) : undefined,
        image: acpSess?.features?.image && isImageName(file.name, file.type) ? messageImage(file) : undefined,
        uploading: true,
      } satisfies PendingAttachment,
    }))
    addAttachments(key, batch.map((b) => b.att))

    const smallReads = new Map<string, Uint8Array>()
    await Promise.all(
      batch
        .filter((b) => b.small)
        .map(async ({ file, att }) => {
          try {
            const bytes = await readFileBytes(file)
            smallReads.set(att.id, bytes)
            updateAttachment(att.id, { size: bytes.byteLength || att.size })
          } catch (e) {
            const err = errorText(e)
            updateAttachment(att.id, { uploading: false, error: err })
            sendError = err
          }
        }),
    )

    const hasLarge = batch.some((b) => !b.small)
    if (!hasLarge) onReadDone?.()

    for (const { file, small, att } of batch) {
      if (small) {
        const bytes = smallReads.get(att.id)
        if (!bytes) continue
        try {
          let remotePath: string | null = null
          if (bytes.length === 0) {
            remotePath = await api.tmuxUploadChunk(id, cwd, att.name, null, '')
          } else {
            for (let off = 0; off < bytes.length; off += CHUNK_SIZE) {
              const slice = bytes.subarray(off, Math.min(off + CHUNK_SIZE, bytes.length))
              remotePath = await api.tmuxUploadChunk(id, cwd, att.name, remotePath, uint8ToBase64(slice))
              const done = Math.min(off + CHUNK_SIZE, bytes.length)
              updateAttachment(att.id, { bytesUploaded: done })
            }
          }
          updateAttachment(att.id, { uploading: false, bytesUploaded: bytes.length, remotePath: remotePath ?? undefined })
        } catch (e) {
          const err = errorText(e)
          updateAttachment(att.id, { uploading: false, error: err })
          sendError = err
        }
      } else {
        try {
          let remotePath: string | null = null
          for (let off = 0; off < file.size; off += CHUNK_SIZE) {
            const end = Math.min(off + CHUNK_SIZE, file.size)
            const buf = await file.slice(off, end).arrayBuffer()
            const b64 = uint8ToBase64(new Uint8Array(buf))
            remotePath = await api.tmuxUploadChunk(id, cwd, att.name, remotePath, b64)
            updateAttachment(att.id, { bytesUploaded: end })
          }
          updateAttachment(att.id, { uploading: false, bytesUploaded: file.size, remotePath: remotePath ?? undefined })
        } catch (e) {
          const err = errorText(e)
          updateAttachment(att.id, { uploading: false, error: err })
          sendError = err
        }
      }
    }
    if (hasLarge) onReadDone?.()
  }

  function removeAttachment(id: string) {
    dropAttachment(attachKey, id)
  }

  function onFileInputChange(e: Event) {
    const input = e.currentTarget as HTMLInputElement
    const files = input.files ? Array.from(input.files) : []
    if (!files.length) {
      input.value = ''
      return
    }
    void attachBrowserFiles(files, () => {
      input.value = ''
    })
  }

  /** Send the composer's message; while an ACP agent works it is queued (sent when the turn
   *  ends), or with `now` sent at once (the running turn is stopped for it). */
  async function sendMessage(now = false) {
    const id = terminalIdOf(tab.key)
    const p = pane
    const acp = acpSess
    if (id === undefined || (!p && !acp) || tab.state !== 'open' || acp?.closed) {
      sendError = t('agent.disconnected')
      return
    }
    if (attachments.some((a) => a.uploading)) {
      sendError = t('agent.waitUpload')
      return
    }
    const readyPaths = attachments.filter((a) => a.remotePath).map((a) => a.remotePath!)
    const textPart = draft.replace(/\r\n/g, '\n').trimEnd()
    if (!textPart.trim() && readyPaths.length === 0) return
    if (acp && !readyPaths.length && runAppCommand(textPart.trim())) return

    sending = true
    sendError = ''
    let payload: string
    if (isLongDraft && effectiveSendAsFile && textPart.trim()) {
      try {
        const cwd = effectiveCwd || '/tmp'
        const encoded = Array.from(new TextEncoder().encode(textPart))
        const txtPath = await api.tmuxUploadBytes(id, cwd, 'message.txt', encoded)
        const allPaths = [txtPath, ...readyPaths]
        const firstLine = textPart.split('\n').find((l) => l.trim())?.trim() ?? ''
        const preview = firstLine.length > 120 ? firstLine.slice(0, 119) + '…' : firstLine
        const promptHeader = t('agent.longFilePrompt', {
          lines: textPart.split('\n').length,
          chars: textPart.length,
        })
        payload = formatAgentPrompt(preview, allPaths, promptHeader)
      } catch (e) {
        sendError = errorText(e)
        sending = false
        return
      }
    } else {
      payload = formatAgentPrompt(textPart, readyPaths, attachPrompt)
    }

    const images = await messageImages(acp)
    draft = ''
    sendAsFilePref = null
    writeDraft(draftStorageKey(), '')
    takeAttachments(attachKey)
    attachPromptOpen = false
    queueMicrotask(() => scheduleResize(true))
    scrollBottom(true)

    try {
      if (acpQueues(acp)) {
        const qid = queueAcpPrompt(acp!.acpId, payload, payload, images)
        if (now) await sendQueuedNow(acp!.acpId, qid)
        return
      }
      const cpDir = effectiveCwd
      const cpSess = acp ? `acp-${acp.agent}` : p?.session_name || 'agent'
      if (cpDir && !payload.trim().startsWith('/')) {
        const lbl = textPart.trim().split('\n')[0].slice(0, 32) || 'turn'
        void api.gitCreateCheckpoint(id, cpDir, cpSess, lbl).catch(() => {})
      }
      if (acp) {
        await sendAcpPrompt(acp.acpId, payload, payload, images)
      } else if (p) {
        const optimistic: ChatMessage = {
          id: `pending-${Date.now()}`,
          role: 'user',
          text: payload,
          tools: [],
          timestamp: Date.now(),
          pending: true,
        }
        messages = [...messages, optimistic]
        saveSessionHistory({
          hostId: tab.host.id,
          sessionName: p.session_name,
          paneId: p.pane_id,
          agent: p.agent,
          agentLabel: p.agent_label,
          cwd: currentCwd || p.cwd,
          messages,
        })
        await api.tmuxSend(id, p.pane_id, payload, true)
        busy = true
        setTimeout(() => void pollOnce(true), 220)
      }
    } catch (e) {
      sendError = errorText(e)
      busy = false
    } finally {
      sending = false
    }
  }

  function onAttachPromptInput() {
    try {
      const v = attachPrompt.trim()
      if (v) localStorage.setItem(ATTACH_PROMPT_KEY, v)
      else localStorage.removeItem(ATTACH_PROMPT_KEY)
    } catch {
      // ignore
    }
  }

  function resetAttachPrompt() {
    attachPrompt = t('agent.attachPromptDefault')
    try {
      localStorage.removeItem(ATTACH_PROMPT_KEY)
    } catch {
      // ignore
    }
  }

  /** The model as the ⋯ menu names it, with the effort in use when the agent has levels. */
  function modelWithEffort(model: string): string {
    const level = acpSess?.efforts.find((l) => l.id === acpSess?.currentEffort)
    if (!model || !level || level.id === 'default') return model
    return `${model} · ${effortName(level)}`
  }

  async function switchEffort(level: string) {
    const acp = acpSess
    if (!acp || acp.closed) {
      sendError = t('agent.disconnected')
      return
    }
    try {
      await setAcpEffort(acp.acpId, level)
      showNotice(t('agent.effortSwitched', { level: effortName(acp.efforts.find((l) => l.id === level) ?? { id: level, label: level }) }))
    } catch (e) {
      sendError = errorText(e)
    }
  }

  /** A model the host's agent does not know: its own words, and what to do about it. */
  function modelError(e: unknown, model: string): string {
    const text = errorText(e)
    return /not.?found|catalog_unknown|not_offered|unavailable/i.test(text) ? `${t('agent.modelUnknown', { model })} ${text}` : text
  }

  async function switchModel(command: string, label: string) {
    const id = terminalIdOf(tab.key)
    const acp = acpSess
    if (acp) {
      if (acp.closed) {
        sendError = t('agent.disconnected')
        return
      }
      const rawId = command.replace(/^\/model\s+/, '').trim()
      const match = acp.models.find((m) => m.id === rawId || m.id === command || m.label === label)
      const modelId = match?.id ?? command.replace(/^\/model\s+/, '').trim()
      // A TUI command is no model id (ACP answers it with «Unsupported format of modelId»).
      if (!modelId || modelId.startsWith('/')) return
      try {
        await setAcpModel(acp.acpId, modelId, match?.label || label || modelId)
        showNotice(t('agent.modelSwitched', { cmd: match?.label || label || modelId }))
        // Its Gemini and Claude models have limits apart.
        if (acp.agent === 'antigravity') void probeAgent(true)
      } catch (e) {
        sendError = modelError(e, modelId)
      }
      return
    }
    const p = pane
    if (id === undefined || !p || tab.state !== 'open') {
      sendError = t('agent.disconnected')
      return
    }
    try {
      await api.tmuxSend(id, p.pane_id, command, true)
      if (label && label !== '/model') selectedModelHint = label
      showNotice(t('agent.modelSwitched', { cmd: command }))
      setTimeout(() => void pollOnce(true), 380)
    } catch (e) {
      sendError = errorText(e)
    }
  }

  async function sendControlKey(key: string) {
    const id = terminalIdOf(tab.key)
    const p = pane
    if (id === undefined || !p) return
    try {
      await api.tmuxSendKey(id, p.pane_id, key)
      setTimeout(() => void pollOnce(true), 180)
    } catch (e) {
      sendError = errorText(e)
    }
  }

  // ---- Workspace files drawer & Artifact Viewer ----

  async function loadWorkspaceDir(dir?: string) {
    const id = terminalIdOf(tab.key)
    if (id === undefined) return
    const target = dir ?? (filesDir || currentCwd || pane?.cwd || '/')
    filesLoading = true
    filesError = ''
    try {
      const list = await api.tmuxListDir(id, target)
      list.sort((a, b) => {
        if ((a.kind === 'dir') !== (b.kind === 'dir')) return a.kind === 'dir' ? -1 : 1
        return a.name.localeCompare(b.name)
      })
      filesDir = target
      filesEntries = list
    } catch (e) {
      filesError = errorText(e)
    } finally {
      filesLoading = false
    }
  }

  function toggleFiles() {
    if (filesOpen && drawerTab !== 'files') { drawerTab = 'files' } else { drawerTab = 'files'; filesOpen = !filesOpen }
    if (filesOpen) void loadWorkspaceDir(filesDir || currentCwd || pane?.cwd || '/')
  }

  const filteredFiles = $derived(
    filesFilter.trim()
      ? filesEntries.filter((e) => e.name.toLowerCase().includes(filesFilter.trim().toLowerCase()))
      : filesEntries,
  )

  const openArtifact = (ref: ArtifactRef) => openRemoteFile(tab.key, ref, effectiveCwd || pane?.cwd || '/', showNotice)

  function openLocation(loc: string) {
    const resolved = resolveRemotePath(loc, effectiveCwd || '/')
    void openArtifact({ raw: loc, resolved, kind: classifyFilePath(resolved) })
  }

  function clickWorkspaceEntry(entry: EntryView) {
    const full = join(filesDir || '/', entry.name)
    if (entry.kind === 'dir') {
      void loadWorkspaceDir(full)
      return
    }
    void openArtifact({
      raw: entry.name,
      resolved: full,
      kind: classifyFilePath(full),
    })
  }

  function toggleTool(key: string) {
    expandedTools = { ...expandedTools, [key]: !expandedTools[key] }
  }
  // A step of the agent's work: its icon by kind, its line, how long it took.
  const stepIcons: Record<string, typeof Wrench> = {
    read: FileText, edit: Pencil, delete: Trash2, move: ArrowRightLeft, search: Search, execute: SquareTerminal, fetch: Globe, think: Brain,
  }
  function stepIcon(tb: ToolBlock): typeof Wrench {
    if (tb.kind === 'thinking') return Brain
    return stepIcons[tb.toolKind ?? ''] ?? Wrench
  }
  function stepTitle(tb: ToolBlock, live: boolean): string {
    if (tb.kind === 'thinking') return live ? t('agent.stepThinking') : t('agent.stepThought')
    return tb.title.replace(/\s*\((?:pending|in_progress|completed|failed)\)$/, '')
  }
  function stepTime(tb: ToolBlock): string {
    if (!tb.startedAt || !tb.endedAt) return ''
    const s = Math.round((tb.endedAt - tb.startedAt) / 1000)
    return s < 1 ? '' : s < 60 ? t('agent.stepSeconds', { n: s }) : t('agent.stepMinutes', { m: Math.floor(s / 60), s: s % 60 })
  }


  /** Clearing the chat asks first (it was a bare trash can next to the input, easy to hit). */
  async function clearChat() {
    if (!(await confirm(t('agent.clearTitle'), t('agent.clearText'), t('agent.clearOk')))) return
    clearHistory()
  }

  // The session header shows this chat's rings and its ⋯ items.
  let modelOpen = $state(false)
  $effect(() => {
    if (sessionPickerView || !(PARSER_CHAT || tab.acpId !== undefined)) return
    const k = tab.key
    chatBars[k] = {
      usage: effectiveUsage,
      probing,
      model: modelWithEffort(effectiveUsage?.model?.trim() || effectiveModelHint?.trim() || ''),
      canInteract,
      canClear: displayMessages.length > 0,
      refreshUsage: () => void probeAgent(true),
      openModel: () => (modelOpen = true),
      options: acpSess?.options.length ? { summary: optionsText, open: () => (optionsOpen = true) } : undefined,
      fork: acpSess?.features?.fork ? () => void forkChat() : undefined,
      rename: acpSess?.features?.title ? () => acpSess && void renameChat(acpSess) : undefined,
      goal: hasGoal ? () => void askGoal() : undefined,
      handoff: openHandoffModal,
      gitDiff: openDiffDrawer,
      artifacts: toggleFiles,
      clear: () => void clearChat(),
      nudge: effectiveAgent && NUDGE_AGENTS.includes(effectiveAgent) ? () => void setupNudges() : undefined,
      // Any time, not only when the limit runs out (a timer to wake the agent).
      wake: acpSess || pane ? () => (wake ? cancelWake(tab.key) : (wakeDialog = { suggested: limitBack() })) : undefined,
      wakeSet: wake ? wakeWhen(wake.at) : undefined,
    }
    return () => {
      delete chatBars[k]
    }
  })

  /** Agents whose usage window a daily one-word request starts (`wake::nudge_agents`). */
  const NUDGE_AGENTS: AgentKind[] = ['claude', 'codex', 'antigravity']

  /** The daily requests that start the agent's usage window at chosen times, kept in the host's
   *  crontab: they run with no device on. */
  async function setupNudges() {
    const agent = effectiveAgent
    const id = terminalIdOf(tab.sshParentKey ?? tab.key) ?? acpSess?.originTermId
    if (!agent || id === undefined) {
      notice = t('agent.disconnected')
      return
    }
    try {
      const st = await api.nudges(id)
      if (!st.cron) {
        notice = t('nudge.noCron')
        return
      }
      const off = st.utc_offset_min
      const tz = `UTC${off < 0 ? '−' : '+'}${Math.floor(Math.abs(off) / 60)}${Math.abs(off) % 60 ? `:${String(Math.abs(off) % 60).padStart(2, '0')}` : ''}`
      const set = st.nudges.find((n) => n.agent === agent)
      const label = acpSess?.label ?? pane?.agent_label ?? agent
      nudgeDialog = {
        agent: label,
        tz,
        times: set?.times ?? [],
        prompt: set?.prompt ?? '',
        defaultPrompt: st.default_prompt || 'Reply with one word: ok',
        save: async (times, prompt) => {
          await api.setNudges(id, agent, times, prompt)
          nudgeDialog = null
          notice = times.length ? t('nudge.saved', { agent: label, times: times.join(', '), tz }) : t('nudge.off', { agent: label })
        },
      }
    } catch (e) {
      notice = errorText(e)
    }
  }
  let nudgeDialog = $state<{
    agent: string
    tz: string
    times: string[]
    prompt: string
    defaultPrompt: string
    save: (times: string[], prompt: string) => Promise<void>
  } | null>(null)

  function clearHistory() {
    if (acpSess) {
      acpSess.messages = []
      clearAcpHistory(acpSess.hostId, acpSess.sessionId)
      return
    }
    if (!pane) return
    clearSessionHistory(tab.host.id, pane.session_name, pane.pane_id)
    messages = []
    lastHash = ''
  }

  /** A new tab for `p`: in the chat from the chat's own picker, in the agent's TUI otherwise. */
  function openPaneInNewTab(p: TmuxPane, inChat = true) {
    pickerOpen = false
    openAgentSession(tab.host, p, inChat)
  }

  function pickPaneHere(p: TmuxPane) {
    pickerOpen = false
    setSessionPicker(false)
    onSelectPane(p)
  }
  function stateLabel(st?: AgentState): string {
    return t(`state.${st ?? 'idle'}` as 'state.idle')
  }

  async function loadGitDiff() {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open') return
    diffLoading = true
    diffError = ''
    try {
      diffData = await api.tmuxGitDiff(id, effectiveCwd || '.')
    } catch (e) {
      diffError = errorText(e)
    } finally {
      diffLoading = false
    }
  }

  function openDiffDrawer() {
    drawerTab = 'diff'
    filesOpen = true
    void loadGitDiff()
  }

  async function loadCheckpoints() {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open') return
    cpLoading = true
    cpError = ''
    try {
      const dir = effectiveCwd || '.'
      const sess = acpSess ? `acp-${acpSess.agent}` : pane?.session_name || ''
      checkpoints = await api.gitListCheckpoints(id, dir, sess)
    } catch (e) {
      cpError = errorText(e)
    } finally {
      cpLoading = false
    }
  }

  function openCheckpointsDrawer() {
    drawerTab = 'checkpoints'
    filesOpen = true
    void loadCheckpoints()
  }

  async function createManualCheckpoint() {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || cpBusy) return
    cpBusy = true
    cpError = ''
    try {
      const dir = effectiveCwd || '.'
      const sess = acpSess ? `acp-${acpSess.agent}` : pane?.session_name || 'agent'
      const cp = await api.gitCreateCheckpoint(id, dir, sess, 'manual')
      checkpoints = [cp, ...checkpoints.filter((c) => c.ref_name !== cp.ref_name)]
      showNotice(t('agent.checkpointSaved'))
    } catch (e) {
      cpError = errorText(e)
    } finally {
      cpBusy = false
    }
  }

  async function restoreCheckpointItem(cp: GitCheckpoint) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || cpBusy) return
    const ok = await confirm(
      t('agent.checkpoints'),
      t('agent.checkpointConfirm', { label: cp.label }),
      t('agent.checkpointRestore'),
    )
    if (!ok) return
    cpBusy = true
    cpError = ''
    try {
      const dir = effectiveCwd || '.'
      const sess = acpSess ? `acp-${acpSess.agent}` : pane?.session_name || 'agent'
      await api.gitRestoreCheckpoint(id, dir, sess, cp.ref_name)
      showNotice(t('agent.checkpointRestored'))
      await loadCheckpoints()
      if (diffData) void loadGitDiff()
    } catch (e) {
      cpError = errorText(e)
    } finally {
      cpBusy = false
    }
  }

  function openHandoffModal() {
    if (!pane && !acpSess) return
    const curAgent = acpSess?.agent ?? pane?.agent ?? 'antigravity'
    handoffAgent = curAgent === 'codex' ? 'claude' : 'codex'
    handoffName = ''
    handoffError = ''
    handoffOpen = true
  }

  async function submitHandoff() {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || handoffBusy) return
    handoffBusy = true
    handoffError = ''
    try {
      const dir = effectiveCwd || '~'
      const summary = displayMessages
        .slice(-10)
        .map((m) => `### ${m.role === 'user' ? 'User' : 'Agent'}\n${m.text.slice(0, 900)}`)
        .join('\n\n')
      const created = await api.tmuxHandoff(id, {
        dir,
        source_session: acpSess ? `acp-${acpSess.agent}` : pane?.session_name || 'session',
        source_agent: acpSess?.agent ?? pane?.agent ?? 'antigravity',
        target_agent: handoffAgent,
        target_session: handoffName.trim(),
        summary_markdown: summary,
      })
      handoffOpen = false
      setSessionPicker(false)
      await refreshPanes()
      onSelectPane(created)
      showNotice(t('agent.handoffDone', { agent: created.agent_label }))
    } catch (e) {
      handoffError = errorText(e)
    } finally {
      handoffBusy = false
    }
  }

  async function openAcpLauncher(dir?: string) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open') return
    acpDir = dir || effectiveCwd || '~'
    acpError = ''
    loginCmd = ''
    acpDirs = []
    acpSandbox = acpSkip = false
    acpOpen = true
    acpDiscovering = true
    try {
      acpAgents = await api.acpDiscover(id)
      if (!acpAgents.some((a) => a.agent === acpPick && a.available)) acpPick = acpAgents.find((a) => a.available)?.agent ?? ''
    } catch (e) {
      acpError = errorText(e)
      acpAgents = []
    } finally {
      acpDiscovering = false
    }
  }

  async function launchAcpAgent(info: AcpAgentInfo) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || acpStarting) return
    acpStarting = true
    acpError = ''
    try {
      const dir = acpDir.trim() || effectiveCwd || '~'
      const agy = info.agent === 'antigravity'
      await startAcpSession(tab.key, info.agent, info.label, dir, null, undefined, undefined, undefined, {
        dirs: MORE_DIRS.includes(info.agent) ? acpDirs : [],
        sandbox: agy && acpSandbox,
        skipPermissions: agy && acpSkip,
      })
      acpOpen = false
      setSessionPicker(false)
      showNotice(t('agent.acpConnected'))
    } catch (e) {
      acpError = acpFailed(e)
    } finally {
      acpStarting = false
    }
  }

  /** The host's sessions listed again: tmux and herdr panes, ACP agents and the archive. */
  const hostRefreshing = $derived(loadingPanes || (tab.state === 'open' && !tab.tmuxChecked) || !!tab.acpChecking)
  async function refreshHost() {
    await Promise.all([refreshPanes(), discoverHostAcp(tab.key)])
  }

  function openConnLog() {
    ui.connLog = { id: tab.host.id, name: tab.host.name }
  }

  async function resumeSavedAcp(item: AcpSavedSession) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || resumingAcpId) return
    resumingAcpId = item.session_id
    sendError = ''
    try {
      await startAcpSession(tab.key, item.agent, item.label, item.cwd || '~', item.session_id)
      setSessionPicker(false)
      showNotice(t('agent.acpConnected'))
    } catch (e) {
      sendError = errorText(e)
    } finally {
      resumingAcpId = ''
    }
  }

  async function answerAcpPerm(optionId: string | null) {
    if (!acpSess || !acpPerm) return
    try {
      await answerAcpPermission(acpSess.acpId, optionId)
    } catch (e) {
      sendError = errorText(e)
    }
  }

  function toggleAcpQuestionOption(qIdx: number, opt: string, multi: boolean) {
    if (!acpSess || !acpQuestion) return
    const qs = acpQuestion.questions
    if (qs.length === 1 && !multi) {
      void sendAcpPrompt(acpSess.acpId, opt, opt).catch((e) => (sendError = errorText(e)))
      return
    }
    const cur = acpQSelections[qIdx] ?? []
    if (multi) {
      const next = cur.includes(opt) ? cur.filter((x) => x !== opt) : [...cur, opt]
      acpQSelections = { ...acpQSelections, [qIdx]: next }
    } else {
      acpQSelections = { ...acpQSelections, [qIdx]: [opt] }
    }
  }

  async function submitAcpQuestionAnswers() {
    if (!acpSess || !acpQuestion) return
    const qs = acpQuestion.questions
    const lines: string[] = []
    for (let i = 0; i < qs.length; i++) {
      const picked = [...(acpQSelections[i] ?? [])]
      const custom = (acpQCustom[i] ?? '').trim()
      if (custom) picked.push(custom)
      if (picked.length === 0) continue
      if (qs.length === 1) {
        lines.push(picked.join(', '))
      } else {
        lines.push(`${i + 1}. ${qs[i].question}: ${picked.join(', ')}`)
      }
    }
    const reply = lines.join('\n').trim()
    if (!reply) return
    try {
      await sendAcpPrompt(acpSess.acpId, reply, reply)
    } catch (e) {
      sendError = errorText(e)
    }
  }

  function hasAcpQuestionAnswer(): boolean {
    if (!acpQuestion) return false
    return acpQuestion.questions.some((_, i) => (acpQSelections[i]?.length ?? 0) > 0 || !!(acpQCustom[i] ?? '').trim())
  }

  async function exitAcp() {
    if (!acpSess) return
    await closeAcpSession(acpSess.acpId)
  }

  /** The host's ACP server for this agent, when it has one. */
  const acpFor = (agent: string) => tab.acpAgents?.find((a) => a.agent === agent && a.available)

  /** The richer way into a tmux agent: the same agent over ACP, in the session's folder. */
  async function upgradeToAcp(p: TmuxPane) {
    const info = acpFor(p.agent)
    if (!info || terminalIdOf(tab.key) === undefined || tab.state !== 'open' || acpStarting) return
    acpStarting = true
    sendError = ''
    try {
      await startAcpSession(tab.key, info.agent, info.label, p.cwd || '~', null)
      pickerOpen = false
      setSessionPicker(false)
      showNotice(t('agent.acpConnected'))
    } catch (e) {
      // Said where it can be acted on: the ACP launcher, with the sign-in command if one is asked.
      acpError = acpFailed(e)
      acpAgents = tab.acpAgents ?? []
      acpDir = p.cwd || '~'
      acpOpen = true
    } finally {
      acpStarting = false
    }
  }

  function jumpToAcp(acpId: number) {
    pickerOpen = false
    setSessionPicker(false)
    focusAcpSession(acpId)
  }

  async function sendReviewPrompt(prompt: string) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || !prompt.trim()) return
    try {
      if (mobile) filesOpen = false
      if (acpSess && !acpSess.closed) {
        await sendAcpPrompt(acpSess.acpId, prompt, prompt)
      } else if (pane) {
        await api.tmuxSend(id, pane.pane_id, prompt, true)
        setTimeout(() => void pollOnce(true), 250)
      } else {
        return
      }
      showNotice(t('agent.reviewSent'))
    } catch (e) {
      sendError = errorText(e)
    }
  }

  async function loadSpawnRepoInfo(dir: string) {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || !dir.trim()) {
      repoInfo = null
      return
    }
    try {
      repoInfo = await api.tmuxRepoInfo(id, dir.trim())
      if (repoInfo.is_repo && !spawnBase && repoInfo.current_branch) {
        spawnBase = repoInfo.current_branch
      }
    } catch {
      repoInfo = null
    }
  }

  // The new-agent dialog: one folder for both ways to run (ACP keeps its own, tmux its own).
  let folderPicking = $state(false)
  function setAgentDir(dir: string) {
    if (acpOpen && pickingMore) {
      if (!acpDirs.includes(dir) && dir !== acpDir) acpDirs = [...acpDirs, dir]
    } else if (acpOpen) acpDir = dir
    else spawnDir = dir
  }
  function switchAgentMode(mode: 'acp' | 'tmux') {
    if (mode === 'acp' && !acpOpen) {
      const dir = spawnDir
      spawnOpen = false
      void openAcpLauncher(dir)
    } else if (mode === 'tmux' && !spawnOpen) {
      const dir = acpDir
      acpOpen = false
      openSpawnModal(dir)
    }
  }

  function openSpawnModal(dir?: string) {
    const baseDir = dir || currentCwd || pane?.cwd || '~'
    spawnDir = baseDir
    spawnName = `agent-${Math.floor(Date.now() % 1000)}`
    spawnAgent = pane?.agent && pane.agent !== 'tmux' ? pane.agent : 'antigravity'
    spawnWorktree = false
    spawnBranch = ''
    spawnBase = ''
    spawnPrompt = ''
    spawnRunSetup = false
    spawnError = ''
    repoInfo = null
    spawnOpen = true
    void loadSpawnRepoInfo(baseDir)
  }

  async function submitSpawn() {
    const id = terminalIdOf(tab.key)
    if (id === undefined || tab.state !== 'open' || spawnBusy) return
    spawnBusy = true
    spawnError = ''
    try {
      const created = await api.tmuxSpawn(id, {
        session_name: spawnName.trim(),
        dir: spawnDir.trim(),
        agent: spawnAgent,
        create_worktree: spawnWorktree,
        branch_name: spawnBranch.trim(),
        base_branch: spawnBase.trim(),
        run_setup_script: spawnRunSetup,
        initial_prompt: spawnPrompt.trim(),
      })
      spawnOpen = false
      setSessionPicker(false)
      await refreshPanes()
      onSelectPane(created)
    } catch (e) {
      spawnError = errorText(e)
    } finally {
      spawnBusy = false
    }
  }

</script>

<div
  class="agent-shell"
  role="region"
  aria-label={t('agent.chat')}
  class:drag={dragOver}
  ondragover={onHtmlDragOver}
  ondragleave={onHtmlDragLeave}
  ondrop={onHtmlDrop}
>
  {#if zoomed}
    <!-- A pasted or sent image, full size: a click, Esc or Back closes it. -->
    <div class="lightbox" role="dialog" aria-modal="true" aria-label={t('agent.imagePreview')}>
      <button type="button" class="lb-back" onclick={() => (zoomed = null)} aria-label={t('dialog.close')}></button>
      <img src={zoomed} alt={t('agent.imagePreview')} />
      <button type="button" class="btn icon lb-close" onclick={() => (zoomed = null)} aria-label={t('dialog.close')}><X size={18} /></button>
    </div>
  {/if}
  <!-- The chat's toolbar is the session header's row (Session.svelte, through chatBars); the model
       list opens from its ⋯ menu. -->
  {#if !sessionPickerView && (PARSER_CHAT || tab.acpId !== undefined)}
    <ModelPicker
      bare
      acp={!!acpSess}
      bind:open={modelOpen}
      agent={effectiveAgent}
      usage={effectiveUsage}
      liveModels={effectiveModels}
      {probing}
      selectedHint={effectiveModelHint}
      disabled={!canInteract}
      onSelect={(cmd, lbl) => void switchModel(cmd, lbl)}
      onRefresh={() => void probeAgent(true)}
      efforts={acpSess?.efforts ?? []}
      effort={acpSess?.currentEffort ?? ''}
      onEffort={acpSess ? switchEffort : undefined}
    />
  {/if}

  {#if tab.state === 'closed'}
    <div class="banner offline">
      <!-- History is shown only where there is some: the session menu has none. -->
      <span class="grow">
        {t(sessionPickerView || !displayMessages.length ? 'agent.noConnection' : 'agent.disconnectedCached')}
        {#if tab.failure}<small class="why">{tab.failure}</small>{/if}
      </span>
      <button type="button" class="btn ghost small" onclick={openConnLog}>
        <ScrollText size={13} /><span>{t('connlog.open')}</span>
      </button>
      <button type="button" class="btn primary small" onclick={onReconnect}>
        <RotateCw size={13} /><span>{t('session.reconnect')}</span>
      </button>
    </div>
  {:else if tab.state === 'connecting' && acpSess}
    <div class="banner info" role="status">
      <LoaderCircle size={14} class="spin" /><span class="grow">{t('agent.reconnecting')}{#if tab.stage}<small class="why">{tab.stage}</small>{/if}</span>
      <button type="button" class="btn ghost small" onclick={openConnLog}><ScrollText size={13} /><span>{t('connlog.open')}</span></button>
    </div>
  {:else if acpSess?.closed}
    <div class="banner offline"><span>{t('agent.acpClosed')}</span></div>
  {:else if staleOf}
    <div class="banner warn" role="status">
      <MonitorSmartphone size={14} /><span class="grow">{t('agent.staleCopy')}</span>
      <button type="button" class="btn primary small" disabled={!!joiningKeep} onclick={() => staleOf && void joinElsewhere(staleOf)}>
        {#if joiningKeep}<LoaderCircle size={13} class="spin" />{/if}<span>{t('agent.switchToRunning')}</span>
      </button>
    </div>
  {:else if pollError}
    <div class="banner warn">
      <span>{pollError}</span>
    </div>
  {/if}

  {#if acpSess?.note && !sessionPickerView}
    <div class="banner info" role="status">
      <GitFork size={14} /><span class="grow">{acpSess.note}</span>
      <button type="button" class="btn ghost icon small" aria-label={t('dialog.close')} onclick={() => acpSess && (acpSess.note = undefined)}><X size={13} /></button>
    </div>
  {/if}

  {#if notice}
    <div class="banner info" role="status">
      <span>{notice}</span>
      <button type="button" class="btn ghost icon small" onclick={() => (notice = '')}><X size={13} /></button>
    </div>
  {/if}

  {#snippet wakeControls(q: Quota)}
    {@const at = resetAt(q.reset)}
    <span class="wake">
      {#if wake}
        <span class="wake-set"><AlarmClock size={13} />{t(wake.onHost ? 'wake.setHost' : 'wake.set', { when: wakeWhen(wake.at), text: (wake.text?.trim() || wakePrompt()).slice(0, 60) })}</span>
        <button type="button" class="btn ghost small" onclick={() => cancelWake(tab.key)}>{t('wake.cancel')}</button>
      {:else}
        {#if at}
          <button type="button" class="btn primary small" onclick={() => wakeAt(at + 60_000)}><AlarmClock size={13} /><span>{t('wake.at', { when: wakeWhen(at + 60_000) })}</span></button>
        {/if}
        <button type="button" class="btn ghost small" onclick={() => (wakeDialog = { suggested: at ? at + 60_000 : undefined })}>
          {#if !at}<AlarmClock size={13} />{/if}<span>{t(at ? 'wake.other' : 'wake.later')}</span>
        </button>
      {/if}
    </span>
  {/snippet}
  {#if nudgeDialog}
    {@const n = nudgeDialog}
    <NudgeDialog agent={n.agent} tz={n.tz} times={n.times} prompt={n.prompt} defaultPrompt={n.defaultPrompt} onclose={() => (nudgeDialog = null)} onsave={n.save} />
  {/if}
  {#if wakeDialog}<WakeDialog suggested={wakeDialog.suggested} onclose={() => (wakeDialog = null)} onset={(at, text) => wakeAt(at, text)} />{/if}

  {#if acpQuota && !acpSess?.error && !acpSess?.closed}
    <div class="banner warn quota-banner" role="status">
      <span>{acpQuota.reset ? t('agent.quotaGoneReset', { when: acpQuota.reset }) : t('agent.quotaGone')}</span>
      {@render wakeControls(acpQuota)}
    </div>
  {/if}

  {#if quota && !sessionPickerView && tab.state === 'open'}
    <div class="banner warn quota-banner" role="status">
      <span>
        {quota.reset ? t('agent.quotaGoneReset', { when: quota.reset }) : t('agent.quotaGone')}
        {#if switchHow}
          · {t(switchHow.inTui ? 'agent.switchAccountTui' : 'agent.switchAccountShell')} <code>{switchHow.cmd}</code>
        {/if}
      </span>
      {#if switchHow?.inTui}
        <button type="button" class="btn ghost small" onclick={() => (draft = switchHow.cmd)}>{t('agent.toDraft')}</button>
      {:else if switchHow}
        <button
          type="button"
          class="btn ghost small"
          onclick={() => void api.writeClipboard(switchHow.cmd).then(() => (quotaCopied = true), () => {})}
        >
          {quotaCopied ? t('agent.copied') : t('agent.copyCmd')}
        </button>
      {/if}
      {@render wakeControls(quota)}
    </div>
  {/if}

  {#if interactiveTui && !sessionPickerView && tab.state === 'open'}
    <div class="banner warn" role="status">
      <span>{t('agent.interactiveTuiBanner', { prog: interactiveTui })}</span>
      <button type="button" class="btn primary small" onclick={onSwitchCli}>
        <SquareTerminal size={13} /><span>{t('agent.openInCli')}</span>
      </button>
    </div>
  {/if}

  {#if sessionPickerView}
    <div class="tmux-screen" role="region" aria-label={t('agent.choiceTitle')}>
      {#if resumingAcpId || acpStarting}<div class="loading-bar" role="progressbar" aria-label={t('agent.opening')}></div>{/if}
      <div class="tmux-screen-head">
        <div class="tmux-screen-titles">
          <!-- The host's sessions (opened from «host ▾» over the tabs too). -->
          <h3><span class="hd" style:background={hostColors[tab.host.color]}></span>{tab.host.name}</h3>
          <!-- Whether the host's agents and sessions are still being listed. -->
          {#if tab.state === 'connecting'}
            <span class="refresh-state" role="status"><LoaderCircle size={13} class="spin" />{tab.stage ?? t('session.connecting')}</span>
          {:else if hostRefreshing}
            <span class="refresh-state" role="status"><LoaderCircle size={13} class="spin" />{t('agent.refreshing')}</span>
          {:else if tab.refreshedAt && tab.state === 'open'}
            <span class="refresh-state muted">{t('agent.refreshedAt', { time: new Date(tab.refreshedAt).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) })}</span>
          {/if}
        </div>
        <div class="tmux-screen-actions">
          <button
            type="button"
            class="btn ghost small"
            disabled={hostRefreshing || tab.state !== 'open'}
            onclick={() => void refreshHost()}
          >
            <RefreshCw size={14} class={hostRefreshing ? 'spin' : ''} />
            <span class="hide-sm">{t('files.refresh')}</span>
          </button>
          {#if tab.draft}
            <!-- Nothing chosen: no tab is made, the connection behind the menu closes. -->
            <button type="button" class="btn ghost icon small" title={t('agent.newConnCancel')} aria-label={t('agent.newConnCancel')} onclick={() => void closeSession(tab.key)}>
              <X size={15} />
            </button>
          {/if}
        </div>
      </div>

      <!-- No hints here: the host's name, then what can be chosen; what
           is open already is marked «вкладка» on its card. -->
      <!-- A new agent or the host's own shell; then the host's sessions as cards (A1, 2026-12-13):
           the folder on top, what the agent does, then agent · tmux session; the state in words.
           A tap opens; ⋯, a long press or a right click has the rest (new tab, ACP, rename, end). -->
      <div class="sess-actions">
        <button type="button" class="btn sess-new new-agent-btn" disabled={tab.state !== 'open'} onclick={() => void openAcpLauncher()}>
          <Plus size={18} /><span>{t('agent.newAgent')}</span>
        </button>
        <div class="std-cli-card">
          <button type="button" class="btn sess-term" onclick={() => chooseStandardCli(tab.key)}>
            <SquareTerminal size={18} /><span>{t('agent.terminalShort')}</span>
          </button>
        </div>
      </div>

      {#snippet stateChip(st: AgentState | undefined)}
        {#if st && st !== 'idle'}
          <span class="tmux-st st-{st}">
            {#if st === 'working'}<LoaderCircle size={13} />{:else if st === 'done'}<CircleCheck size={13} />{:else}<CircleAlert size={13} />{/if}
            {stateLabel(st)}
          </span>
        {/if}
      {/snippet}
      {#snippet moreBtn(label: string, open: (e: MouseEvent) => void)}
        <button type="button" class="btn ghost icon card-more" aria-label="{t('agent.more')}: {label}" title={t('agent.more')} onclick={(e) => open(e)}>
          <EllipsisVertical size={18} />
        </button>
      {/snippet}

      {#if tab.state === 'closed' && panes.length + hostAcpSessions.length + elsewhereAcp.length + savedAcpList.length === 0}
        <!-- The banner above says there is no connection and why. -->
      {:else if panes.length + hostAcpSessions.length + elsewhereAcp.length + savedAcpList.length === 0}
        <p class="muted agents-empty">
          {#if tab.state !== 'open' || loadingPanes || !tab.tmuxChecked}<LoaderCircle size={14} class="spin" />{/if}
          {tab.state !== 'open' ? (tab.stage ?? t('session.connecting')) : loadingPanes || !tab.tmuxChecked ? t('agent.lookingForAgents') : t('agent.noAgentsYet')}
        </p>
      {:else}
        {@const agentPanes = panes.filter((p) => p.agent !== 'tmux')}
        {@const shellPanes = panes.filter((p) => p.agent === 'tmux')}
        <div class="sess-sec"><span>{t('agent.running')}</span><span class="n">{agentPanes.length + hostAcpSessions.length + elsewhereAcp.length}</span></div>
        <div class="tmux-grid compact">
          {#each agentPanes as p (p.pane_id)}
            {@const inTab = paneInTab(p)}
            <div
              class="tmux-card"
              class:active={!acpSess && pane?.pane_id === p.pane_id}
              use:longPress={(x, y) => openPaneMenu(p, x, y)}
              oncontextmenu={(e) => (e.preventDefault(), openPaneMenu(p, e.clientX, e.clientY))}
              role="group"
            >
              <button type="button" class="tmux-card-main" onclick={() => openCard(p)}>
                <div class="tmux-card-info">
                  <div class="tmux-card-top">
                    <strong class="card-title">{folderOf(p.cwd) || p.session_name}</strong>
                    {@render stateChip(p.state)}
                  </div>
                  {#if cleanLine(p.state_reason || p.preview)}
                    <div class="tmux-card-prev">{cleanLine(p.state_reason || p.preview)}</div>
                  {/if}
                  <div class="tmux-card-sub">
                    <Sparkles size={13} /><span class="tmux-agent">{p.agent_label}</span>
                    <span>· {isHerdrPane(p) ? 'hc' : 'tmux'} «<span class="sess-name">{p.session_name}</span>»</span>
                    {#if inTab}<span class="in-tab">· {t('agent.inTab')}</span>{/if}
                  </div>
                </div>
              </button>
              {#if PARSER_CHAT}
                <button type="button" class="btn ghost small chat-beta-btn" title={t('agent.chatBetaHint')} aria-label="{t('agent.chatBeta')} {p.session_name}" onclick={() => pickPaneHere(p)}>
                  <MessageSquareText size={14} /><span class="beta">β</span>
                </button>
              {/if}
              {@render moreBtn(p.session_name, (e) => openPaneMenu(p, e.clientX, e.clientY))}
            </div>
          {/each}
          {#each hostAcpSessions as a (a.acpId)}
            <div
              class="tmux-card acp-card"
              class:active={acpSess?.acpId === a.acpId}
              use:longPress={(x, y) => openAcpMenu(a, x, y)}
              oncontextmenu={(e) => (e.preventDefault(), openAcpMenu(a, e.clientX, e.clientY))}
              role="group"
            >
              <button type="button" class="tmux-card-main" onclick={() => jumpToAcp(a.acpId)}>
                <div class="tmux-card-info">
                  <div class="tmux-card-top">
                    <strong class="card-title sess-name">{a.title || folderOf(a.cwd) || a.label}</strong>
                    {@render stateChip(a.state)}
                  </div>
                  {#if cleanLine(a.stateReason || a.messages.at(-1)?.text)}
                    <div class="tmux-card-prev">{cleanLine(a.stateReason || a.messages.at(-1)?.text)}</div>
                  {/if}
                  <div class="tmux-card-sub">
                    <Zap size={13} /><span class="tmux-agent">{a.label}</span><span>· ACP</span>
                    {#if folderOf(a.cwd) && a.title}<span>· {folderOf(a.cwd)}</span>{/if}
                    {#if connectionsOf(tab.host.id).some((x) => x.acpId === a.acpId)}<span class="in-tab">· {t('agent.inTab')}</span>{/if}
                  </div>
                </div>
              </button>
              {@render moreBtn(a.label, (e) => openAcpMenu(a, e.clientX, e.clientY))}
            </div>
          {/each}
          {#each elsewhereAcp as r (r.keep)}
            <div class="tmux-card acp-card elsewhere-card" class:opening={joiningKeep === r.keep} aria-busy={joiningKeep === r.keep} role="group">
              <button type="button" class="tmux-card-main" disabled={!!joiningKeep || tab.state !== 'open'} onclick={() => void joinElsewhere(r)}>
                <div class="tmux-card-info">
                  <div class="tmux-card-top">
                    <strong class="card-title sess-name">{(tab.acpSavedSessions ?? []).find((x) => x.session_id === r.session_id)?.title || folderOf(r.cwd) || r.label}</strong>
                    {#if joiningKeep === r.keep}
                      <span class="tmux-tag opening-tag"><LoaderCircle size={13} class="spin" />{t('agent.opening')}</span>
                    {:else}
                      <span class="tmux-tag">{t('agent.join')}</span>
                    {/if}
                  </div>
                  <div class="tmux-card-sub">
                    <Zap size={13} /><span class="tmux-agent">{r.label}</span><span>· ACP</span>
                    {#if folderOf(r.cwd)}<span>· {folderOf(r.cwd)}</span>{/if}
                    <span class="in-tab">· {t('agent.onOtherDevice')}</span>
                  </div>
                </div>
              </button>
            </div>
          {/each}
        </div>

        {#if shellPanes.length}
          <button type="button" class="sess-sec sess-toggle" aria-expanded={showShells} onclick={() => (showShells = !showShells)}>
            <span>{t('agent.tmuxShells')}</span><span class="n">{shellPanes.length}</span>
            <span class="tog">{showShells ? t('agent.hide') : t('agent.show')}{#if showShells}<ChevronUp size={15} />{:else}<ChevronDown size={15} />{/if}</span>
          </button>
          {#if showShells}
            <div class="tmux-grid compact">
              {#each shellPanes as p (p.pane_id)}
                <div
                  class="tmux-card shell-card"
                  use:longPress={(x, y) => openPaneMenu(p, x, y)}
                  oncontextmenu={(e) => (e.preventDefault(), openPaneMenu(p, e.clientX, e.clientY))}
                  role="group"
                >
                  <button type="button" class="tmux-card-main" onclick={() => openCard(p)}>
                    <div class="tmux-card-info">
                      <div class="tmux-card-top">
                        <strong class="card-title sess-name">{p.session_name}</strong>
                        <span class="shell-dir mono">{p.cwd}</span>
                      </div>
                    </div>
                  </button>
                  {@render moreBtn(p.session_name, (e) => openPaneMenu(p, e.clientX, e.clientY))}
                </div>
              {/each}
            </div>
          {/if}
        {/if}

        {#if savedAcpList.length}
          <button type="button" class="sess-sec sess-toggle" aria-expanded={showArchive} onclick={() => (showArchive = !showArchive)}>
            <span>{t('agent.archive')}</span><span class="n">{savedAcpList.length}</span>
            <span class="tog">{showArchive ? t('agent.hide') : t('agent.show')}{#if showArchive}<ChevronUp size={15} />{:else}<ChevronDown size={15} />{/if}</span>
          </button>
          {#if showArchive}
            <div class="tmux-grid compact">
              {#each savedAcpList.slice(0, archiveCount) as item (item.session_id)}
                {@const busyCard = resumingAcpId === item.session_id || changingSaved === item.session_id}
                <div
                  class="tmux-card saved-acp-card"
                  class:opening={busyCard}
                  aria-busy={busyCard}
                  use:longPress={(x, y) => openSavedMenu(item, x, y)}
                  oncontextmenu={(e) => (e.preventDefault(), openSavedMenu(item, e.clientX, e.clientY))}
                  role="group"
                >
                  <button type="button" class="tmux-card-main" disabled={!!resumingAcpId || tab.state !== 'open'} onclick={() => void resumeSavedAcp(item)}>
                    <div class="tmux-card-info">
                      <div class="tmux-card-top">
                        <strong class="card-title sess-name">{savedName(item)}</strong>
                        {#if resumingAcpId === item.session_id}
                          <span class="tmux-tag opening-tag"><LoaderCircle size={13} class="spin" />{t('agent.opening')}</span>
                        {:else}
                          <span class="tmux-tag">{t('agent.acpResume')}</span>
                        {/if}
                      </div>
                      <div class="tmux-card-sub">
                        <Zap size={13} /><span class="tmux-agent">{item.label}</span><span>· ACP</span>
                        {#if item.cwd && item.title}<span>· {folderOf(item.cwd) || item.cwd}</span>{/if}
                        {#if usedAt(item.updated_at)}<span class="used-at">· {usedAt(item.updated_at)}</span>{/if}
                      </div>
                    </div>
                  </button>
                  {#if changingSaved === item.session_id}<LoaderCircle size={15} class="spin" />{/if}
                  {#if item.can_rename || item.can_delete}{@render moreBtn(savedName(item), (e) => openSavedMenu(item, e.clientX, e.clientY))}{/if}
                </div>
              {/each}
              {#if savedAcpList.length > archiveCount}
                <button type="button" class="btn ghost sess-more" onclick={() => (archiveCount += 10)}>{t('nav.more', { n: savedAcpList.length - archiveCount })}</button>
              {/if}
            </div>
          {/if}
        {/if}
      {/if}
      {#if cardMenu}
        <ContextMenu x={cardMenu.x} y={cardMenu.y} items={cardMenu.items} title={cardMenu.title} subtitle={cardMenu.subtitle} label={cardMenu.title} onclose={() => (cardMenu = null)} />
      {/if}
    </div>
  {:else}
  {#snippet copyBtn(key: string, text: string, what: 'ctx.copyMessage' | 'agent.copyOutput' = 'ctx.copyMessage')}
    {@const done = copiedMsg === key}
    <button type="button" class="btn ghost icon small msg-act copy-msg" title={t(done ? 'agent.copied' : what)} aria-label={t(done ? 'agent.copied' : what)} onclick={() => void copyMsg(key, text)}>
      {#if done}<Check size={14} />{:else}<Copy size={14} />{/if}
    </button>
  {/snippet}
  <div class="workspace">
    <div class="chat-col">
      <div class="feed-box">
      <div class="feed" bind:this={feedEl} onscroll={onFeedScroll} aria-busy={chatLoading}>
        {#if tab.restoringSession && !acpSess && displayMessages.length === 0}
          <div class="empty-chat">
            <LoaderCircle size={30} class="spin muted" />
            <h3>{t('agent.acpRestoring')}</h3>
          </div>
        {:else if !pane && !acpSess && displayMessages.length === 0}
          <div class="empty-chat">
            <Bot size={36} class="muted" />
            <h3>{t('agent.noTmux')}</h3>
            <p class="muted">{t('agent.noTmuxDesc')}</p>
            <div class="empty-actions">
              <button type="button" class="btn primary" onclick={refreshPanes} disabled={loadingPanes}>
                <RefreshCw size={15} /><span>{t('agent.rescan')}</span>
              </button>
              <button type="button" class="btn ghost" onclick={onSwitchCli}>
                <Terminal size={15} /><span>{t('agent.toCli')}</span>
              </button>
            </div>
          </div>
        {:else if displayMessages.length === 0}
          <div class="empty-chat">
            {#if acpSess}
              <Zap size={32} style="color: {agentColor(acpSess.agent)}" />
              <h3>⚡ {acpSess.label} · ACP</h3>
              <p class="muted">{t('agent.acpEmptyHint')}</p>
            {:else}
              <Bot size={32} style="color: {agentColor(pane?.agent)}" />
              <h3>{pane?.agent_label} · {pane?.session_name}</h3>
              <p class="muted">{t('agent.emptyHint')}</p>
            {/if}
          </div>
        {:else}
          <div class="thread">
            {#if firstShown > 0}
              <button type="button" class="older-btn" onclick={showOlder}>{t('agent.showOlder', { n: firstShown })}</button>
            {:else if acpSess?.partial}
              <button type="button" class="older-btn" disabled={loadingWhole} onclick={() => void loadWhole()}>
                {#if loadingWhole}<LoaderCircle size={12} class="spin" />{/if}
                {t('agent.loadWholeChat')}
              </button>
            {/if}
            {#each shownMessages as msg, i (msg.id + '-' + (firstShown + i))}
              {@const mIdx = firstShown + i}
              {#if msg.role === 'system'}
                <div class="sys-notice" role="status">
                  <Bell size={13} />
                  <div class="sys-body">
                    <span class="sys-lbl">{t('agent.systemNotice')}</span>
                    <span class="sys-txt">{msg.text}</span>
                  </div>
                </div>
              {:else if msg.role === 'user' && isCompaction(msg.text)}
                {@const cKey = `${msg.id}:compact`}
                <ol class="steps compact-note" aria-label={t('agent.compacted')}>
                  <li class="step thought">
                    <button type="button" class="step-head" aria-expanded={!!expandedTools[cKey]} onclick={() => toggleTool(cKey)}>
                      <span class="step-ico"><Archive size={13} /></span>
                      <span class="step-title">{t('agent.compacted')}</span>
                      {#if expandedTools[cKey]}<ChevronDown size={12} />{:else}<ChevronRight size={12} />{/if}
                    </button>
                    {#if expandedTools[cKey]}<div class="thought-text">{msg.text}</div>{/if}
                  </li>
                </ol>
              {:else if msg.role === 'user'}
                {@const split = splitUserAttachments(msg.text)}
                {@const first = mIdx === 0 && !acpSess?.partial}
                <article class="msg user" class:pending={msg.pending} data-copy={msg.text}>
                  <div class="user-col">
                  <div class="bubble user-bubble">
                    {#if split.body}
                      <div class="user-text">{split.body}</div>
                    {/if}
                    {#if split.attachments.length > 0}
                      <div class="user-atts">
                        <span class="user-att-note" title={split.systemNote ?? ''}>
                          <Paperclip size={11} />
                          {t('agent.attachedSent', { n: split.attachments.length })}
                        </span>
                        <div class="user-att-chips">
                          {#each split.attachments as ap}
                            {@const preview = sentPreview(ap)}
                            {#if preview}
                              <button type="button" class="user-att-thumb" title={ap} onclick={() => (zoomed = preview)} aria-label={t('agent.zoomImage', { name: baseName(ap) })}>
                                <img src={preview} alt={baseName(ap)} />
                              </button>
                            {:else}
                            <button
                              type="button"
                              class="user-att-chip"
                              title={ap}
                              onclick={() =>
                                void openArtifact({
                                  raw: baseName(ap),
                                  resolved: ap,
                                  kind: classifyFilePath(ap),
                                })}
                            >
                              {baseName(ap)}
                            </button>
                            {/if}
                          {/each}
                        </div>
                      </div>
                    {/if}
                  </div>
                    <div class="msg-acts">
                      {#if cuts && (msg.cursor || first)}
                        <button type="button" class="btn ghost icon small msg-act back-to" title={t('agent.backTo')} aria-label={t('agent.backTo')} disabled={acpStarting || !canInteract} onclick={() => backTo(msg, first)}>
                          <Undo2 size={14} />
                        </button>
                      {/if}
                      {@render copyBtn(`${msg.id}:${mIdx}`, split.body || msg.text)}
                    </div>
                  </div>
                </article>
              {:else}
                {@const refs = messagePaths(`${msg.id}:${mIdx}`, msg.text, effectiveCwd || '/')}
                <article class="msg agent" data-copy={msg.text}>
                  <div class="agent-avatar" style:border-color={agentColor(effectiveAgent)} style:color={agentColor(effectiveAgent)}>
                    <Bot size={14} />
                  </div>
                  <div class="agent-body">
                    {#if msg.tools.length > 0}
                      <!-- What the agent did, in order: thinking, reading, editing, running… -->
                      <ol class="steps" aria-label={t('agent.steps')}>
                        {#each msg.tools as tb, tIdx}
                          {@const tKey = `${msg.id}:${tIdx}`}
                          {@const open = !!expandedTools[tKey]}
                          {@const live = isBusy && mIdx === displayMessages.length - 1 && tb.endedAt === undefined && tb.status !== 'completed' && tb.status !== 'failed'}
                          {@const Icon = stepIcon(tb)}
                          <li class="step" class:live class:fail={tb.status === 'failed'} class:thought={tb.kind === 'thinking'}>
                            <div class="step-line">
                            <button type="button" class="step-head" aria-expanded={tb.output ? open : undefined} disabled={!tb.output} onclick={() => toggleTool(tKey)}>
                              <span class="step-ico"><Icon size={13} /></span>
                              <span class="step-title">{stepTitle(tb, live)}</span>
                              {#if stepTime(tb)}<span class="step-time muted">{stepTime(tb)}</span>{/if}
                              <span class="step-state">
                                {#if live}<LoaderCircle size={12} class="spin" />
                                {:else if tb.status === 'failed'}<X size={12} />
                                {:else if tb.kind === 'tool' && tb.status}<Check size={12} />{/if}
                              </span>
                              {#if tb.output}{#if open}<ChevronDown size={12} />{:else}<ChevronRight size={12} />{/if}{/if}
                            </button>
                            {#if tb.locations?.length}
                              {@const loc = tb.locations[0]}
                              <button type="button" class="step-loc mono" title={tb.locations.join('\n')} onclick={() => openLocation(loc)}>{baseName(loc)}</button>
                            {/if}
                            </div>
                            {#if open && tb.output}
                              {#if tb.kind === 'thinking'}
                                <div class="thought-text">{tb.output}</div>
                              {:else}
                                <div class="out-box">
                                {@render copyBtn(`${tKey}:out`, tb.output, 'agent.copyOutput')}
                                <pre class="tool-out">{#each tb.output.split('\n').slice(0, 400) as line}<span class:add={/^\+(?!\+\+ )/.test(line)} class:del={/^-(?!-- )/.test(line)}>{line}</span>{'\n'}{/each}</pre>
                                </div>
                              {/if}
                            {:else if live && tb.kind === 'thinking' && tb.output.trim()}
                              <div class="thought-peek">{tb.output.trim().split('\n').at(-1)}</div>
                            {/if}
                          </li>
                        {/each}
                      </ol>
                    {/if}

                    {#if msg.text}
                      <MarkdownView
                        text={msg.text}
                        cwd={effectiveCwd || '/'}
                        onOpenPath={(ref) => void openArtifact(ref)}
                      />
                    {/if}

                    {#if refs.length > 0}
                      <div class="artifact-bar">
                        {#each refs.slice(0, 8) as ref (ref.resolved)}
                          <button
                            type="button"
                            class="artifact-pill"
                            data-href={ref.resolved}
                            onclick={() => void openArtifact(ref)}
                          >
                            {#if ref.kind === 'image'}
                              <FileImage size={12} />
                            {:else if ref.kind === 'binary'}
                              <ExternalLink size={12} />
                            {:else}
                              <FileCode2 size={12} />
                            {/if}
                            <span>{baseName(ref.resolved)}</span>
                          </button>
                        {/each}
                      </div>
                    {/if}
                    {#if !(isBusy && mIdx === displayMessages.length - 1) && (msg.text || (cuts && msg.cursor))}
                      <div class="msg-acts">
                        {#if msg.text}{@render copyBtn(`${msg.id}:${mIdx}`, msg.text)}{/if}
                        {#if cuts && msg.cursor}
                          <button type="button" class="btn ghost icon small msg-act fork-from" title={t('agent.forkFrom')} aria-label={t('agent.forkFrom')} disabled={acpStarting || !canInteract} onclick={() => void forkChat(msg.cursor)}>
                            <GitFork size={14} />
                          </button>
                        {/if}
                      </div>
                    {/if}
                  </div>
                </article>
              {/if}
            {/each}

            {#if isBusy}
              <div class="thinking-card" role="status" aria-live="polite">
                <span class="thinking-orb">
                  <Sparkles size={14} />
                </span>
                <div class="thinking-copy">
                  <span class="thinking-title">{t('agent.thinkingAnim')}</span>
                  {#if statusLine && !acpSess}
                    <span class="thinking-sub muted">{statusLine}</span>
                  {:else if acpSess && currentStep}
                    <span class="thinking-sub muted">{stepTitle(currentStep, true)}</span>
                  {/if}
                </div>
                <BusyDots />
                {#if tab.state === 'open'}
                  <button
                    type="button"
                    class="thinking-stop"
                    title="Ctrl+C"
                    aria-label={t('agent.stop')}
                    onclick={() => (acpSess ? void cancelAcpTurn(acpSess.acpId) : void sendControlKey('C-c'))}
                  >
                    <Square size={11} />
                  </button>
                {/if}
              </div>
            {/if}
          </div>
        {/if}

        {#if !stickBottom && displayMessages.length > 0}
          <button
            type="button"
            class="jump-bottom"
            onclick={() => ((stickBottom = true), scrollBottom(true))}
            aria-label={t('agent.scrollBottom')}
          >
            <ArrowDown size={15} />
          </button>
        {/if}
      </div>
      {#if chatLoading}
        <!-- The feed drawing itself: covered, not jumping; the composer below stays usable. -->
        <div class="feed-veil" role="status" aria-label={t('agent.chatLoading')}>
          <LoaderCircle size={28} class="spin" />
        </div>
      {/if}
      </div>

      {#if acpPerm}
        <div class="acp-perm-card" role="region" aria-label={acpPerm.title}>
          <div class="acp-perm-head">
            <ShieldCheck size={15} />
            <strong>{acpPerm.title}</strong>
          </div>
          {#if acpPerm.description}
            <!-- svelte-ignore a11y_no_noninteractive_tabindex (a region to scroll with the keys) -->
            <pre class="acp-perm-desc mono" tabindex="0">{acpPerm.description}</pre>
          {/if}
          <div class="acp-perm-actions">
            {#each acpPerm.options as opt (opt.option_id)}
              <button
                type="button"
                class="btn small {opt.kind.startsWith('reject') ? 'ghost' : 'primary'}"
                onclick={() => void answerAcpPerm(opt.option_id)}
              >
                {opt.name}
              </button>
            {/each}
          </div>
        </div>
      {/if}

      {#snippet ownAnswer(q: AcpQuestionItem, qIdx: number)}
          <form
            class="q-custom"
            onsubmit={(e) => {
              e.preventDefault()
              void submitAcpQuestionAnswers()
            }}
          >
            <input
              type="text"
              class="q-in"
              value={acpQCustom[qIdx] ?? ''}
              oninput={(e) => (acpQCustom = { ...acpQCustom, [qIdx]: (e.currentTarget as HTMLInputElement).value })}
              placeholder={t('agent.otherPlaceholder')}
            />
            {#if acpQuestion?.questions.length === 1}
              <button type="submit" class="btn accent small q-send" disabled={!hasAcpQuestionAnswer()}>
                {t('agent.sendAnswer')}
              </button>
            {/if}
          </form>
      {/snippet}
      {#if acpQuestion && acpSess && !acpSess.closed}
        {@const alone = acpQuestion.questions.length === 1}
        <div class="acp-question-card" role="region" aria-label={t('agent.questionTitle')}>
          <div class="acp-q-top">
            <HelpCircle size={15} />
            <strong>{t('agent.questionTitle')}</strong>
            <span class="spacer"></span>
            <button
              type="button"
              class="btn ghost small"
              onclick={() => dismissAcpQuestion(acpSess.acpId)}
            >
              {t('agent.acpDismissQuestion')}
            </button>
          </div>
          <!-- Long questions scroll in here: the answer's button stays on screen. -->
          <div class="acp-q-body">
          {#each acpQuestion.questions as q, qIdx (qIdx)}
            {@const chosen = acpQSelections[qIdx] ?? []}
            <div class="acp-q-block">
              <div class="acp-q-prompt">{q.question}</div>
              <div class="q-opts">
                {#each q.options as opt, oIdx (oIdx)}
                  {@const isSel = chosen.includes(opt)}
                  <button
                    type="button"
                    class="q-opt"
                    class:selected={isSel}
                    class:checked={q.is_multi_select && isSel}
                    onclick={() => toggleAcpQuestionOption(qIdx, opt, q.is_multi_select)}
                  >
                    <span class="q-num mono">{q.is_multi_select ? (isSel ? '✓' : '○') : `${oIdx + 1}.`}</span>
                    <span class="q-lbl">{opt}</span>
                  </button>
                {/each}
              </div>
              {#if !alone}{@render ownAnswer(q, qIdx)}{/if}
            </div>
          {/each}
          </div>
          {#if alone}{@render ownAnswer(acpQuestion.questions[0], 0)}{/if}
          {#if !alone}
            <div class="q-actions">
              <button
                type="button"
                class="btn accent small q-send"
                disabled={!hasAcpQuestionAnswer()}
                onclick={() => void submitAcpQuestionAnswers()}
              >
                {t('agent.sendAnswer')}
              </button>
            </div>
          {/if}
        </div>
      {/if}

      <div class="composer-wrap">
        {#if activePrompt && tab.state === 'open'}
          <div class="question-card" role="region" aria-label={t('agent.questionTitle')}>
            <div class="q-head">
              <HelpCircle size={14} />
              <strong>{activePrompt.kind === 'agents' ? t('agent.agentsViewTitle') : activePrompt.question || t('agent.questionTitle')}</strong>
            </div>
            {#if activePrompt.kind === 'agents'}
              <p class="q-hint">{t(activePrompt.options.length ? 'agent.agentsViewHint' : 'agent.agentsViewEmpty')}</p>
            {/if}
            <div class="q-opts">
              {#each activePrompt.options as opt (opt.index)}
                <button
                  type="button"
                  class="q-opt"
                  class:selected={opt.selected}
                  class:checked={opt.checked}
                  disabled={answering}
                  onclick={() => void answerPromptOption(opt)}
                >
                  <span class="q-num mono">{opt.checked === true ? '✓' : opt.checked === false ? '○' : `${opt.index}.`}</span>
                  {#if opt.group}<span class="q-grp">{opt.group}</span>{/if}
                  <span class="q-lbl">{opt.label}</span>
                </button>
              {/each}
            </div>
            {#if activePrompt.multiSelect}
              <div class="q-actions">
                <button type="button" class="btn accent small" disabled={answering} onclick={() => void sendControlKey('Enter')}>
                  {t('agent.confirmSelection')}
                </button>
                <button type="button" class="btn ghost small" disabled={answering} onclick={() => void sendControlKey('Escape')}>
                  {t('agent.cancelPrompt')}
                </button>
              </div>
            {/if}
            {#if activePrompt.options.some((o) => o.isOther)}
              <form
                class="q-custom"
                onsubmit={(e) => {
                  e.preventDefault()
                  void submitCustomAnswer()
                }}
              >
                <input
                  type="text"
                  class="q-in"
                  bind:value={customAnswer}
                  placeholder={t('agent.otherPlaceholder')}
                  disabled={answering}
                />
                <button type="submit" class="btn accent small" disabled={answering || !customAnswer.trim()}>
                  {t('agent.sendAnswer')}
                </button>
              </form>
            {/if}
            <div class="tui-keypad">
              <button type="button" class="kp-btn" onclick={() => void sendControlKey('Up')}>↑</button>
              <button type="button" class="kp-btn" onclick={() => void sendControlKey('Down')}>↓</button>
              <button type="button" class="kp-btn" onclick={() => void sendControlKey('Space')}>Space</button>
              <button type="button" class="kp-btn" onclick={() => void sendControlKey('Tab')}>Tab</button>
              <button type="button" class="kp-btn accent-kp" onclick={() => void sendControlKey('Enter')}>Enter</button>
              <button type="button" class="kp-btn" onclick={() => void sendControlKey('Escape')}>Esc</button>
            </div>
          </div>
        {:else if keypadOpen && tab.state === 'open'}
          <div class="tui-keypad standalone" role="toolbar" aria-label={t('agent.keypad')}>
            <button type="button" class="kp-btn" onclick={() => void sendControlKey('Up')}>↑</button>
            <button type="button" class="kp-btn" onclick={() => void sendControlKey('Down')}>↓</button>
            <button type="button" class="kp-btn" onclick={() => void sendControlKey('Space')}>Space</button>
            <button type="button" class="kp-btn" onclick={() => void sendControlKey('Tab')}>Tab</button>
            <button type="button" class="kp-btn accent-kp" onclick={() => void sendControlKey('Enter')}>Enter</button>
            <button type="button" class="kp-btn" onclick={() => void sendControlKey('Escape')}>Esc</button>
          </div>
        {/if}

        {#if acpSess?.queue.length}
          {@const acpId = acpSess.acpId}
          <section class="queue-card" aria-label={t('agent.queue')}>
            <div class="queue-head">{t('agent.queue')} · {acpSess.queue.length}</div>
            <ol class="queue-list">
              {#each acpSess.queue as q, i (q.id)}
                {@const shown = splitUserAttachments(q.text)}
                <li class="queue-item">
                  <span class="queue-n muted">{i + 1}</span>
                  <span class="queue-text">{shown.body || t('agent.attachedSent', { n: shown.attachments.length })}</span>
                  {#if shown.attachments.length && shown.body}<span class="muted queue-att"><Paperclip size={11} />{shown.attachments.length}</span>{/if}
                  <button type="button" class="btn ghost small" onclick={() => void sendQueuedNow(acpId, q.id)} title={t(acpSess?.canSteer ? 'agent.steerHint' : 'agent.sendNowHint')}><Zap size={12} />{t('agent.sendNow')}</button>
                  <button type="button" class="btn ghost icon small" onclick={() => dropQueued(acpId, q.id)} aria-label={t('agent.unqueue')} title={t('agent.unqueue')}><X size={13} /></button>
                </li>
              {/each}
            </ol>
          </section>
        {/if}

        {#if acpSess && !acpSess.closed}
          <AgentWork
            goal={acpSess.goal ?? null}
            tasks={acpSess.tasks}
            pausable={acpSess.agent === 'codex'}
            disabled={!canInteract}
            onGoal={goalAction}
            onStop={stopTask}
          />
        {/if}

        {#if plan.length && (isBusy || planDone < plan.length)}
          <section class="plan-card" aria-label={t('agent.plan')}>
            <button type="button" class="plan-head" aria-expanded={planOpen} onclick={() => (planOpen = !planOpen)}>
              {#if planOpen}<ChevronDown size={13} />{:else}<ChevronRight size={13} />{/if}
              <span>{t('agent.plan')}</span>
              <span class="muted">{planDone}/{plan.length}</span>
            </button>
            {#if planOpen}
              <ol class="plan-list">
                {#each plan as p, i (i)}
                  <li class="plan-item" class:done={p.status === 'completed'} class:now={p.status === 'in_progress'}>
                    {#if p.status === 'completed'}<CircleCheck size={13} />{:else if p.status === 'in_progress'}<LoaderCircle size={13} class="spin" />{:else}<Circle size={13} />{/if}
                    <span>{p.content}</span>
                  </li>
                {/each}
              </ol>
            {/if}
          </section>
        {/if}

        {#if sendError || acpSess?.error}
          <div class="send-err" role="alert">
            <span>{sendError || acpSess?.error}</span>
            <button type="button" class="btn ghost icon small" onclick={() => ((sendError = ''), acpSess && (acpSess.error = ''))}><X size={13} /></button>
            {#if !sendError && acpQuota}<div class="err-actions">{@render wakeControls(acpQuota)}</div>{/if}
          </div>
        {/if}

        {#if attachments.length > 0}
          <div class="att-row">
            {#if uploadingCount > 0}
              <div class="att-progress muted">
                <LoaderCircle size={12} class="spin" />
                <span>{t('agent.uploadingCount', { done: uploadedCount, total: attachments.length })}</span>
              </div>
            {/if}
            {#each attachments as att (att.id)}
              <div class="att-chip" class:err={!!att.error}>
                {#if att.previewUrl}
                  {@const url = att.previewUrl}
                  <button type="button" class="att-thumb-btn" onclick={() => (zoomed = url)} aria-label={t('agent.zoomImage', { name: att.name })}>
                    <img src={url} alt={att.name} class="att-thumb" />
                  </button>
                {:else}
                  <FileIcon size={14} />
                {/if}
                <div class="att-info">
                  <span class="att-name" title={att.remotePath ?? att.name}>{att.name}</span>
                  <span class="att-sub muted">
                    {#if att.uploading}
                      {att.bytesUploaded && att.size > 0 ? `${formatBytes(att.bytesUploaded)} / ${formatBytes(att.size)}` : t('agent.uploading')}
                    {:else if att.error}
                      {att.error}
                    {:else}
                      {att.size ? formatBytes(att.size) : 'SFTP OK'}
                    {/if}
                  </span>
                </div>
                <button type="button" class="att-rm" onclick={() => removeAttachment(att.id)} aria-label={t('dialog.delete')}>
                  <X size={12} />
                </button>
              </div>
            {/each}
          </div>

          <div class="sys-prompt-wrap">
            <button
              type="button"
              class="sys-prompt-pill"
              aria-expanded={attachPromptOpen}
              onclick={() => (attachPromptOpen = !attachPromptOpen)}
            >
              <Sparkles size={11} />
              <span class="sys-prompt-lbl">{t('agent.attachPromptLabel', { n: attachments.length })}:</span>
              <span class="sys-prompt-preview">{attachPrompt}</span>
              <span class="sys-prompt-act">
                <Pencil size={10} />
                {attachPromptOpen ? t('agent.attachPromptDone') : t('agent.attachPromptEdit')}
              </span>
            </button>

            {#if attachPromptOpen}
              <div class="sys-prompt-editor">
                <textarea
                  bind:value={attachPrompt}
                  class="sys-prompt-input"
                  rows="2"
                  oninput={onAttachPromptInput}
                ></textarea>
                <div class="sys-prompt-foot">
                  <span class="muted">{t('agent.attachPromptHint')}</span>
                  <button type="button" class="btn ghost small" onclick={resetAttachPrompt}>
                    {t('agent.attachPromptReset')}
                  </button>
                </div>
              </div>
            {/if}
          </div>
        {/if}

        {#if isLongDraft && tab.state === 'open'}
          <button
            type="button"
            class="long-file-pill"
            class:on={effectiveSendAsFile}
            onclick={() => (sendAsFilePref = !effectiveSendAsFile)}
          >
            <FileText size={12} />
            <span class="lf-txt">
              {effectiveSendAsFile
                ? t('agent.sendAsFileOn', { lines: draftLines })
                : t('agent.sendAsFileOff', { lines: draftLines })}
            </span>
            <span class="lf-act">{effectiveSendAsFile ? t('agent.sendAsText') : '.txt'}</span>
          </button>
        {/if}

        {#if tab.state === 'open'}
          <QuickActions
            termId={termId}
            cwd={effectiveCwd}
            canRun={canInteract}
            herdr={!!pane && isHerdrPane(pane)}
            onToAgent={quickToAgent}
            onOpenCli={tab.acpId === undefined ? quickOpenCli : undefined}
          />
        {/if}

        {#if acpSess}
          <AgentOptions {options} facts={optionFacts} bind:open={optionsOpen} onSelect={chooseOption} />
          {#if slashItems.length}
            <SlashMenu
              items={slashItems}
              about={acpSess.features?.version ? t('agent.slashAbout', { agent: acpSess.label, version: acpSess.features.version, n: agentCommands.length }) : undefined}
              at={Math.min(slashAt, slashItems.length - 1)}
              onpick={pickSlash} />
          {:else if slashHint}
            <div class="slash-hint muted"><span class="mono">{draft.trim()}</span> {slashHint}</div>
          {/if}
        {/if}

        <div class="composer-box">
          <textarea
            bind:this={inputEl}
            bind:value={draft}
            class="composer-input"
            rows="1"
            enterkeyhint={mobile ? 'enter' : 'send'}
            placeholder={acpSess ? t('agent.placeholder', { agent: acpSess.label }) : pane ? t('agent.placeholder', { agent: pane.agent_label }) : t('agent.noTmux')}
            disabled={!canInteract}
            onfocus={() => {
              if (ui.side === 'themes' || (mobile && ui.side)) ui.side = ''
            }}
            onpointerdown={() => {
              if (ui.side === 'themes' || (mobile && ui.side)) ui.side = ''
            }}
            oninput={onComposerInput}
            onkeydown={onComposerKeydown}
            onpaste={onComposerPaste}
          ></textarea>

          <div class="composer-foot">
            <div class="composer-tools">
              <button
                type="button"
                class="btn ghost icon small"
                title={t('agent.attachFile')}
                aria-label={t('agent.attachFile')}
                disabled={!canInteract}
                onclick={pickDesktopFiles}
              >
                <Paperclip size={16} />
              </button>
              <button
                type="button"
                class="btn ghost icon small"
                title={t('agent.attachMedia')}
                aria-label={t('agent.attachMedia')}
                disabled={!canInteract}
                onclick={() => galleryInputEl?.click()}
              >
                <ImageIcon size={16} />
              </button>
              <button
                type="button"
                class="btn ghost icon small"
                title={t('agent.takePhoto')}
                aria-label={t('agent.takePhoto')}
                disabled={!canInteract}
                onclick={() => cameraInputEl?.click()}
              >
                <Camera size={16} />
              </button>
              {#if acpSess}
                <!-- No keys to send over ACP: the agent's commands in the keypad's place. -->
                <button
                  type="button"
                  class="btn ghost icon small slash-btn"
                  class:on={slashItems.length > 0}
                  title={t('agent.commands')}
                  aria-label={t('agent.commands')}
                  disabled={!canInteract}
                  onpointerdown={(e) => e.preventDefault()}
                  onclick={toggleSlash}
                >
                  <SquareSlash size={16} />
                </button>
                {#if optionsText}
                  <button
                    type="button"
                    class="opts-chip"
                    class:risky={optionsRisky}
                    class:tight={queues}
                    aria-expanded={optionsOpen}
                    title={t('agent.options')}
                    disabled={!canInteract}
                    onclick={() => (optionsOpen = !optionsOpen)}
                  >
                    <ShieldCheck size={13} /><span>{optionsText}</span>
                  </button>
                {/if}
              {:else}
              <button
                type="button"
                class="btn ghost icon small"
                class:on={keypadOpen}
                title={t('agent.keypad')}
                aria-label={t('agent.keypad')}
                disabled={!canInteract}
                onclick={() => (keypadOpen = !keypadOpen)}
              >
                <Keyboard size={15} />
              </button>
              {/if}
              <span class="hint muted hide-sm">{queues ? t('agent.inputHintBusy') : t('agent.inputHint')}</span>
            </div>

            {#if queues}
              <button
                type="button"
                class="btn send-now-btn"
                disabled={sending || !canInteract || uploadingCount > 0 || (!draft.trim() && uploadedCount === 0)}
                onclick={() => void sendMessage(true)}
                title={t(acpSess?.canSteer ? 'agent.steerHint' : 'agent.sendNowHint')}
                aria-label={t('agent.sendNow')}
              >
                <Zap size={14} /><span class="hide-sm">{t('agent.sendNow')}</span>
              </button>
            {/if}
            <button
              type="button"
              class="btn primary send-btn"
              disabled={sending || !canInteract || uploadingCount > 0 || (!draft.trim() && uploadedCount === 0)}
              onclick={() => void sendMessage()}
              title={queues ? t('agent.queueHint') : undefined}
              aria-label={queues ? t('agent.toQueue') : t('agent.send')}
            >
              {#if sending || uploadingCount > 0}
                <LoaderCircle size={15} class="spin" />
              {:else if queues}
                <ListPlus size={15} />
              {:else}
                <ArrowUp size={15} />
              {/if}
              <span class="hide-sm">{queues ? t('agent.toQueue') : t('agent.send')}</span>
            </button>
          </div>
        </div>
      </div>

      <input bind:this={fileInputEl} type="file" multiple class="hidden-input" onchange={onFileInputChange} />
      <input bind:this={galleryInputEl} type="file" accept="image/*,video/*" multiple class="hidden-input" onchange={onFileInputChange} />
      <input bind:this={cameraInputEl} type="file" accept="image/*" capture="environment" class="hidden-input" onchange={onFileInputChange} />
    </div>

    {#if filesOpen}
      <aside class="files-drawer" aria-label={t('agent.artifacts')}>
        <div class="drawer-head">
          <div class="drawer-tabs">
            <button
              type="button"
              class="dtab"
              class:on={drawerTab === 'files'}
              onclick={() => (drawerTab = 'files')}
            >{t('agent.sessionFiles')}</button>
            <button
              type="button"
              class="dtab"
              class:on={drawerTab === 'diff'}
              onclick={openDiffDrawer}
            >{t('agent.gitDiff')}</button>
            <button
              type="button"
              class="dtab"
              class:on={drawerTab === 'checkpoints'}
              onclick={openCheckpointsDrawer}
            >{t('agent.checkpoints')}</button>
          </div>
          <div class="drawer-acts">
            {#if drawerTab === 'files'}
              <button
                type="button"
                class="btn ghost icon small"
                title="Up"
                disabled={!filesDir || filesDir === '/'}
                onclick={() => void loadWorkspaceDir(parent(filesDir))}
              >
                <CornerUpLeft size={14} />
              </button>
              <button
                type="button"
                class="btn ghost icon small"
                title={t('files.refresh')}
                onclick={() => void loadWorkspaceDir(filesDir)}
              >
                <RefreshCw size={14} />
              </button>
            {/if}
            <button type="button" class="btn ghost icon small" onclick={() => (filesOpen = false)} aria-label={t('dialog.close')}>
              <X size={14} />
            </button>
          </div>
        </div>
        {#if drawerTab === 'diff'}
          <DiffViewer
            {diffData}
            loading={diffLoading}
            error={diffError}
            onRefresh={() => void loadGitDiff()}
            onSendReview={(prompt) => void sendReviewPrompt(prompt)}
          />
        {:else if drawerTab === 'checkpoints'}
          <div class="cp-pane">
            <div class="cp-bar">
              <button type="button" class="btn primary small" disabled={cpBusy} onclick={() => void createManualCheckpoint()}>
                <History size={13} /><span>{t('agent.checkpointSave')}</span>
              </button>
              <button type="button" class="btn ghost icon small" disabled={cpLoading} onclick={() => void loadCheckpoints()} aria-label={t('files.refresh')}>
                <RefreshCw size={13} class={cpLoading ? 'spin' : ''} />
              </button>
            </div>
            {#if cpError}
              <div class="drawer-state err">{cpError}</div>
            {:else if cpLoading}
              <div class="drawer-state muted">{t('agent.loadingFile')}</div>
            {:else if checkpoints.length === 0}
              <div class="drawer-state muted">{t('agent.checkpointEmpty')}</div>
            {:else}
              <div class="cp-list">
                {#each checkpoints as cp (cp.ref_name)}
                  <div class="cp-card">
                    <div class="cp-top">
                      <strong class="cp-lbl">{cp.label}</strong>
                      <span class="cp-sha mono">{cp.short_sha}</span>
                    </div>
                    <div class="cp-meta muted">
                      <span class="mono">{cp.branch}</span>
                      {#if cp.summary}<span>· {cp.summary}</span>{/if}
                    </div>
                    <button
                      type="button"
                      class="btn ghost small cp-restore"
                      disabled={cpBusy}
                      onclick={() => void restoreCheckpointItem(cp)}
                    >
                      <CornerUpLeft size={12} /><span>{t('agent.checkpointRestore')}</span>
                    </button>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {:else}
        <div class="drawer-path mono muted" title={filesDir}>{filesDir || '/'}</div>
        <input
          type="search"
          class="drawer-filter"
          placeholder={t('agent.filterFiles')}
          bind:value={filesFilter}
        />
        <div class="drawer-list">
          {#if filesLoading}
            <div class="drawer-state muted">{t('agent.loadingFile')}</div>
          {:else if filesError}
            <div class="drawer-state err">{filesError}</div>
          {:else if filteredFiles.length === 0}
            <div class="drawer-state muted">{t('files.empty')}</div>
          {:else}
            {#each filteredFiles as entry (entry.name)}
              {@const fKind = entry.kind === 'dir' ? 'dir' : classifyFilePath(entry.name)}
              <button type="button" class="file-row" onclick={() => clickWorkspaceEntry(entry)}>
                {#if fKind === 'dir'}
                  <Folder size={14} class="f-dir" />
                {:else if fKind === 'image'}
                  <FileImage size={14} />
                {:else if fKind === 'binary'}
                  <ExternalLink size={14} />
                {:else}
                  <FileCode2 size={14} />
                {/if}
                <span class="f-name">{entry.name}</span>
                {#if entry.kind !== 'dir'}
                  <span class="f-size muted">{formatBytes(entry.size)}</span>
                {/if}
              </button>
            {/each}
          {/if}
        </div>
        {/if}
      </aside>
    {/if}
  </div>

  {/if}

  {#if dragOver}
    <div class="drop-overlay">
      <Upload size={34} />
      <strong>{t('agent.dropFiles')}</strong>
      <span class="muted">{currentCwd ? `${currentCwd}/.omnimea-uploads/` : '/tmp/omnimea-uploads/'}</span>
    </div>
  {/if}
</div>


{#if spawnOpen || acpOpen}
  <!-- A new agent on this host: one folder, then how it runs: a chat over ACP, or its own TUI in a
       tmux session (with a Git worktree if wanted). -->
  <div class="spawn-backdrop" role="dialog" aria-modal="true" aria-label={t('agent.newAgentTitle')}>
    <div class="spawn-dialog new-agent" class:acp-dialog={acpOpen}>
      <div class="spawn-head">
        <strong>{t('agent.newAgentTitle')}</strong>
        <button type="button" class="btn ghost icon small" onclick={() => ((spawnOpen = false), (acpOpen = false))} aria-label={t('dialog.close')}>
          <X size={15} />
        </button>
      </div>

      <label class="sf">
        <span>{t('agent.workDir')}</span>
        <div class="sf-row">
          <input
            type="text"
            class="input mono"
            value={acpOpen ? acpDir : spawnDir}
            oninput={(e) => ((pickingMore = false), setAgentDir(e.currentTarget.value))}
            onchange={() => spawnOpen && void loadSpawnRepoInfo(spawnDir)}
            required
            placeholder="~/project"
          />
          <button type="button" class="btn ghost small browse-btn" onclick={() => ((pickingMore = false), (folderPicking = true))} disabled={tab.state !== 'open'}>
            <FolderOpen size={14} /><span>{t('folder.browse')}</span>
          </button>
        </div>
      </label>

      <div class="sf">
        <span>{t('agent.runMode')}</span>
        <div class="run-modes" role="radiogroup" aria-label={t('agent.runMode')}>
          <button type="button" role="radio" class="run-mode" class:on={acpOpen} aria-checked={acpOpen} onclick={() => switchAgentMode('acp')}>
            <MessageSquareText size={16} />
            <span><strong>{t('agent.runAcp')}</strong><span class="muted">{t('agent.runAcpHint')}</span></span>
          </button>
          <button type="button" role="radio" class="run-mode" class:on={spawnOpen} aria-checked={spawnOpen} onclick={() => switchAgentMode('tmux')}>
            <SquareTerminal size={16} />
            <span><strong>{t('agent.runTmux')}</strong><span class="muted">{t('agent.runTmuxHint')}</span></span>
          </button>
        </div>
      </div>

      {#if acpOpen}
        {#if acpDiscovering}
          <div class="drawer-state muted">{t('agent.loadingFile')}</div>
        {:else}
          {#if acpAgents.filter((a) => a.available).length === 0}
            <div class="drawer-state muted">{t('agent.acpNotFound')}</div>
          {/if}
          <div class="acp-agent-list">
            {#each acpAgents as ag (ag.agent)}
              <div class="acp-agent-item">
                <button
                  type="button"
                  role="radio"
                  class="acp-agent-row"
                  class:on={acpPick === ag.agent}
                  aria-checked={acpPick === ag.agent}
                  disabled={!ag.available || acpStarting}
                  onclick={() => (acpPick = ag.agent)}
                >
                  <div>
                    <strong>{ag.label}</strong>
                    <div class="mono muted" style="font-size:11px">{ag.command}</div>
                  </div>
                  <span class="tmux-st {ag.available ? 'st-done' : 'st-idle'}">{ag.available ? 'ACP' : '—'}</span>
                </button>
                {#if (!ag.available && ACP_INSTALL[ag.agent]) || ag.needs_node}
                  <div class="acp-install muted">
                    <span>{ag.needs_node ? t('agent.acpNeedsNode') : t('agent.acpInstall')}</span>
                    <code>{installCmd(ag)}</code>
                    <button type="button" class="btn ghost small acp-install-btn" onclick={() => void pasteInstall(ag)}>{t('agent.acpPaste')}</button>
                    {#if installNote?.agent === ag.agent}<span class="acp-install-note">{installNote.text}</span>{/if}
                  </div>
                {/if}
                {#if acpPick === ag.agent && MORE_DIRS.includes(ag.agent)}
                  <div class="sf more-dirs">
                    <span>{t('agent.moreDirs')}</span>
                    {#each acpDirs as d (d)}
                      <div class="more-dir">
                        <Folder size={14} /><span class="mono">{d}</span>
                        <button type="button" class="btn ghost icon small" aria-label="{t('agent.removeDir')}: {d}" onclick={() => (acpDirs = acpDirs.filter((x) => x !== d))}><X size={13} /></button>
                      </div>
                    {/each}
                    <button type="button" class="btn ghost small add-dir" disabled={tab.state !== 'open'} onclick={() => ((pickingMore = true), (folderPicking = true))}>
                      <FolderPlus size={14} /><span>{t('agent.addDir')}</span>
                    </button>
                  </div>
                {/if}
                {#if acpPick === 'antigravity' && ag.agent === 'antigravity'}
                  <label class="sf-check acp-flag">
                    <input type="checkbox" bind:checked={acpSandbox} />
                    <span>{t('agent.sandbox')}<small class="muted">{t('agent.sandboxHint')}</small></span>
                  </label>
                  <label class="sf-check acp-flag risky">
                    <input type="checkbox" checked={acpSkip} onchange={(e) => void toggleSkip(e.currentTarget)} />
                    <span>{t('agent.skipPerms')}<small class="muted">{t('agent.skipPermsHint')}</small></span>
                  </label>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
        {#if acpError}
          <div class="spawn-err">{acpError}</div>
          {#if loginCmd}
            <div class="acp-install acp-login muted">
              <code>{loginCmd}</code>
              <button type="button" class="btn ghost small acp-install-btn" onclick={() => void pasteLogin()}>{t('agent.acpPaste')}</button>
              {#if installNote?.agent === 'login'}<span class="acp-install-note">{installNote.text}</span>{/if}
            </div>
          {/if}
        {/if}
        <div class="spawn-foot acp-foot">
          <button type="button" class="btn ghost" onclick={() => (acpOpen = false)}>{t('dialog.cancel')}</button>
          <button
            type="button"
            class="btn accent"
            disabled={acpStarting || acpDiscovering || !acpDir.trim() || !acpAgents.some((a) => a.agent === acpPick && a.available)}
            onclick={() => {
              const ag = acpAgents.find((a) => a.agent === acpPick && a.available)
              if (ag) void launchAcpAgent(ag)
            }}
          >
            {acpStarting ? t('agent.spawning') : t('agent.spawn')}
          </button>
        </div>
      {:else}
        <form
          class="spawn-form"
          onsubmit={(e) => {
            e.preventDefault()
            void submitSpawn()
          }}
        >
          <label class="sf">
            <span>{t('agent.sessionName')}</span>
            <input type="text" class="input" bind:value={spawnName} required placeholder="feat-auth" />
          </label>


          <label class="sf">
            <span>{t('agent.agentKind')}</span>
            <select class="input" bind:value={spawnAgent}>
              <option value="antigravity">Antigravity CLI (agy)</option>
              <option value="claude">Claude Code (claude)</option>
              <option value="codex">Codex CLI (codex)</option>
              <option value="opencode">OpenCode (opencode)</option>
              <option value="gemini">Gemini CLI (gemini)</option>
              <option value="aider">Aider (aider)</option>
              <option value="goose">Goose (goose)</option>
              <option value="tmux">Shell (bash)</option>
            </select>
          </label>

          {#if repoInfo?.is_repo}
            <label class="sf-check">
              <input type="checkbox" bind:checked={spawnWorktree} />
              <span>{t('agent.createWorktree')} ({repoInfo.current_branch})</span>
            </label>

            {#if spawnWorktree}
              <div class="sf-grid">
                <label class="sf">
                  <span>{t('agent.branchName')}</span>
                  <input type="text" class="input mono" bind:value={spawnBranch} required placeholder="feat/new-task" />
                </label>
                <label class="sf">
                  <span>{t('agent.baseBranch')}</span>
                  <input type="text" class="input mono" bind:value={spawnBase} placeholder={repoInfo.current_branch || 'main'} />
                </label>
              </div>
            {/if}

            {#if repoInfo.setup_script_path}
              <div class="setup-box">
                <div class="setup-title">{t('agent.setupScriptFound')}</div>
                <pre class="setup-pre mono">{repoInfo.setup_script_preview || ''}</pre>
                <label class="sf-check">
                  <input type="checkbox" bind:checked={spawnRunSetup} />
                  <span>{t('agent.setupScriptApprove')}</span>
                </label>
              </div>
            {/if}
          {/if}

          <label class="sf">
            <span>{t('agent.initialPrompt')}</span>
            <textarea class="input sf-ta" rows="2" bind:value={spawnPrompt}></textarea>
          </label>

          {#if spawnError}
            <div class="spawn-err" role="alert">{spawnError}</div>
          {/if}

          <div class="spawn-foot">
            <button type="button" class="btn ghost" onclick={() => (spawnOpen = false)}>{t('dialog.cancel')}</button>
            <button type="submit" class="btn accent" disabled={spawnBusy || !spawnName.trim() || !spawnDir.trim() || (spawnWorktree && !spawnBranch.trim())}>
              {spawnBusy ? t('agent.spawning') : t('agent.spawn')}
            </button>
          </div>
        </form>
      {/if}
    </div>
  </div>
{/if}

{#if folderPicking}
  <FolderPicker
    start={(acpOpen ? acpDir : spawnDir) || effectiveCwd || '~'}
    list={(dir) => {
      const id = terminalIdOf(tab.key)
      return id === undefined ? Promise.reject(new Error(t('agent.disconnected'))) : api.tmuxListDir(id, dir)
    }}
    onpick={(dir) => {
      folderPicking = false
      setAgentDir(dir)
      if (spawnOpen) void loadSpawnRepoInfo(dir)
    }}
    onclose={() => (folderPicking = false)}
  />
{/if}

{#if handoffOpen}
  <div class="spawn-backdrop" role="dialog" aria-modal="true" aria-label={t('agent.handoffTitle')}>
    <form
      class="spawn-dialog handoff-dialog"
      onsubmit={(e) => {
        e.preventDefault()
        void submitHandoff()
      }}
    >
      <div class="spawn-head">
        <strong>{t('agent.handoffTitle')}</strong>
        <button type="button" class="btn ghost icon small" onclick={() => (handoffOpen = false)} aria-label={t('dialog.close')}>
          <X size={15} />
        </button>
      </div>
      <p class="muted" style="margin:0;font-size:12.5px">{t('agent.handoffHint')}</p>
      <label class="sf">
        <span>{t('agent.handoffTarget')}</span>
        <select class="input" bind:value={handoffAgent}>
          <option value="antigravity">Antigravity CLI (agy)</option>
          <option value="claude">Claude Code (claude)</option>
          <option value="codex">Codex CLI (codex)</option>
          <option value="opencode">OpenCode (opencode)</option>
          <option value="gemini">Gemini CLI (gemini)</option>
          <option value="aider">Aider (aider)</option>
          <option value="goose">Goose (goose)</option>
        </select>
      </label>
      <label class="sf">
        <span>{t('agent.sessionName')}</span>
        <input type="text" class="input" bind:value={handoffName} placeholder="codex-handoff" />
      </label>
      {#if handoffError}
        <div class="spawn-err">{handoffError}</div>
      {/if}
      <div class="spawn-foot">
        <button type="button" class="btn ghost" onclick={() => (handoffOpen = false)}>{t('dialog.cancel')}</button>
        <button type="submit" class="btn primary" disabled={handoffBusy}>
          {#if handoffBusy}<LoaderCircle size={14} class="spin" />{/if}
          <span>{t('agent.handoffRun')}</span>
        </button>
      </div>
    </form>
  </div>
{/if}

<style>
  .agent-shell {
    position: relative;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    min-height: 0;
  }
  .spacer {
    flex: 1;
  }
  .danger-txt {
    color: var(--danger);
  }
  .banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 14px;
    font-size: 12.8px;
    border-bottom: 1px solid var(--border);
  }
  .banner.offline {
    background: color-mix(in srgb, var(--danger) 12%, var(--surface));
    color: var(--text);
  }
  .banner .grow {
    flex: 1 1 180px;
    min-width: 0;
  }
  /* On a phone the text gets a line of its own and the buttons wrap below it
     instead of squeezing it into a one-word column. */
  .banner.offline {
    flex-wrap: wrap;
    row-gap: 6px;
  }
  .banner.offline > .btn {
    flex: none;
    white-space: nowrap;
  }
  .banner .why {
    display: block;
    margin-top: 2px;
    color: var(--muted);
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }
  .refresh-state {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--font-size-xs);
    color: var(--text-2);
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .agents-empty {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  /* Opening an archived session takes seconds: the card says so, the others wait. */
  .saved-acp-card.opening {
    border-color: var(--accent);
  }
  .opening-tag {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    color: var(--accent);
  }
  .banner.warn {
    background: color-mix(in srgb, var(--accent) 12%, var(--surface));
    color: var(--text);
  }
  .banner.info {
    background: color-mix(in srgb, var(--ok, #22c55e) 12%, var(--surface));
    color: var(--text);
  }
  .workspace {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .chat-col {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
  }
  .feed-box {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    position: relative;
    /* Squeezed to nothing (a question over a tablet's keyboard), it must not show over the card. */
    overflow: hidden;
  }
  .feed-veil {
    position: absolute;
    inset: 0;
    z-index: 6;
    display: flex;
    align-items: center;
    justify-content: center;
    background: color-mix(in srgb, var(--bg) 70%, transparent);
    backdrop-filter: blur(2px);
    color: var(--accent);
  }
  .feed {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 16px 14px 20px;
    position: relative;
    overscroll-behavior: contain;
  }
  .thread {
    max-width: 780px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .msg {
    min-width: 0;
  }
  .empty-chat {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    gap: 8px;
    max-width: 440px;
    margin: 0 auto;
    padding: 20px;
  }
  .empty-chat h3 {
    margin: 4px 0 0;
    font-size: 17px;
  }
  .empty-chat p {
    margin: 0 0 8px;
    font-size: 13.5px;
    line-height: 1.5;
  }
  .empty-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    justify-content: center;
  }
  .sys-notice {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 8px 12px;
    border-radius: var(--radius-md);
    border: 1px solid color-mix(in srgb, var(--warning, #f59e0b) 35%, var(--border));
    background: color-mix(in srgb, var(--warning, #f59e0b) 9%, var(--surface));
    color: var(--text-2);
    font-size: 12.2px;
    line-height: 1.45;
  }
  .sys-notice :global(svg) {
    color: var(--warning, #f59e0b);
    flex: none;
    margin-top: 2px;
  }
  .sys-body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .sys-lbl {
    font-weight: 600;
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--warning, #f59e0b);
  }
  .sys-txt {
    color: var(--text-2);
    word-break: break-word;
  }
  .msg.user {
    display: flex;
    justify-content: flex-end;
  }
  .msg.user.pending {
    opacity: 0.72;
  }
  .msg-act {
    flex: none;
    align-self: flex-end;
    color: var(--text-2);
    opacity: 0.75;
  }
  .msg-act:hover {
    opacity: 1;
  }
  .msg-acts {
    display: flex;
    gap: 2px;
    margin-top: 2px;
  }
  .agent-body > .msg-acts {
    margin: 4px 0 -6px -8px;
  }
  .user-col {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    min-width: 0;
    max-width: min(86%, 620px);
  }
  .more-dir {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12.5px;
  }
  .more-dir .mono {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .more-dirs,
  .acp-flag {
    margin: 8px 4px 0;
  }
  .add-dir {
    align-self: flex-start;
  }
  .acp-flag small {
    display: block;
    font-size: 11.5px;
  }
  .acp-flag.risky {
    color: var(--danger);
  }
  .user-bubble {
    max-width: 100%;
    box-sizing: border-box;
    padding: 10px 14px;
    border-radius: 16px 16px 4px 16px;
    background: color-mix(in srgb, var(--accent) 16%, var(--surface-2));
    border: 1px solid color-mix(in srgb, var(--accent) 30%, var(--border));
    color: var(--text);
    user-select: text;
    -webkit-user-select: text;
  }
  .user-text {
    font-family: var(--font-sans, 'Inter', system-ui, sans-serif);
    font-size: 14.5px;
    line-height: 1.5;
    white-space: pre-wrap;
    word-break: break-word;
  }
  .user-atts {
    margin-top: 8px;
    padding-top: 7px;
    border-top: 1px dashed color-mix(in srgb, var(--accent) 30%, var(--border));
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .user-att-note {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    color: var(--text-2);
  }
  .user-att-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .user-att-chip {
    padding: 2px 7px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    color: var(--text-2);
    font-family: var(--font-mono, monospace);
    font-size: 11px;
    cursor: pointer;
    max-width: 220px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .user-att-chip:hover {
    color: var(--accent);
    border-color: var(--accent);
  }
  .msg.agent {
    display: flex;
    align-items: flex-start;
    gap: 10px;
  }
  .agent-avatar {
    width: 26px;
    height: 26px;
    flex: none;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface);
    display: grid;
    place-items: center;
    margin-top: 2px;
  }
  .agent-body {
    flex: 1;
    min-width: 0;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 4px 16px 16px 16px;
    padding: 12px 15px;
  }
  .reasoning-bar {
    margin-bottom: 10px;
  }
  .reasoning-toggle {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-pill, 999px);
    background: var(--surface-2);
    color: var(--text-2);
    font-size: 12px;
    cursor: pointer;
  }
  .reasoning-toggle:hover {
    color: var(--text);
    border-color: var(--accent);
  }
  .tools-stack {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-top: 8px;
    padding-left: 8px;
    border-left: 2px solid var(--border);
  }
  .tool-card {
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    overflow: hidden;
  }
  .tool-toggle {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 8px;
    border: 0;
    background: transparent;
    color: var(--text-2);
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }
  .tool-toggle:hover {
    color: var(--text);
  }
  .tool-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tool-lines {
    font-size: 11px;
    flex: none;
  }
  .tool-out {
    margin: 0;
    padding: 8px 10px;
    border-top: 1px solid var(--border);
    background: var(--bg);
    font-family: var(--font-mono, monospace);
    font-size: 11.8px;
    line-height: 1.45;
    max-height: 240px;
    overflow: auto;
    white-space: pre-wrap;
    word-break: break-word;
    user-select: text;
    -webkit-user-select: text;
  }
  .artifact-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px dashed var(--border);
  }
  .artifact-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 3px 9px;
    border: 1px solid var(--border);
    border-radius: var(--radius-pill, 999px);
    background: var(--surface-2);
    color: var(--text);
    font-family: var(--font-mono, monospace);
    font-size: 11.5px;
    cursor: pointer;
  }
  .artifact-pill:hover {
    border-color: var(--accent);
    color: var(--accent);
  }
  /* Animated thinking card while the agent is actively working */
  .thinking-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 14px;
    border-radius: 14px;
    border: 1px solid color-mix(in srgb, var(--accent) 32%, var(--border));
    background: linear-gradient(
      110deg,
      var(--surface) 30%,
      color-mix(in srgb, var(--accent) 10%, var(--surface))
    );
    align-self: flex-start;
    max-width: min(100%, 480px);
  }
  .thinking-orb {
    width: 26px;
    height: 26px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--accent) 18%, transparent);
    color: var(--accent);
    display: grid;
    place-items: center;
    flex: none;
  }
  .thinking-copy {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .thinking-title {
    font-size: 13px;
    font-weight: 500;
    color: var(--text);
  }
  .thinking-sub {
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* At the right edge, not over the middle of the text it scrolls to. */
  .jump-bottom {
    position: sticky;
    bottom: 8px;
    width: 34px;
    height: 34px;
    border-radius: 50%;
    border: 1px solid var(--border);
    background: var(--elevated, var(--surface));
    color: var(--text);
    display: grid;
    place-items: center;
    cursor: pointer;
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.35);
    margin: 0 4px 0 auto;
  }
  @media (pointer: coarse) {
    .jump-bottom {
      width: 40px;
      height: 40px;
    }
  }
  .composer-wrap {
    border-top: 1px solid var(--border);
    background: var(--surface);
    padding: 8px 12px 10px;
    contain: layout style;
  }
  .send-err {
    max-width: 780px;
    margin: 0 auto 8px;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger);
    font-size: 12.5px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
  }
  /* The wake-up under a limit error: its own row, under the message. */
  .send-err .err-actions {
    flex-basis: 100%;
    display: flex;
    margin-top: 6px;
  }
  .wake {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .wake-set {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--text-2);
  }
  .att-row {
    max-width: 780px;
    margin: 0 auto 8px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .att-progress {
    width: 100%;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    margin-bottom: 2px;
  }
  .att-chip {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 4px 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-2);
    max-width: 220px;
  }
  .att-chip.err {
    border-color: var(--danger);
  }
  .att-thumb-btn {
    padding: 0;
    border: 0;
    background: none;
    cursor: zoom-in;
    display: flex;
  }
  .user-att-thumb {
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    cursor: zoom-in;
    overflow: hidden;
    display: flex;
  }
  .user-att-thumb img {
    width: 96px;
    height: 72px;
    object-fit: cover;
  }
  .lightbox {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: grid;
    place-items: center;
    padding: 24px;
  }
  .lb-back {
    position: absolute;
    inset: 0;
    border: 0;
    background: rgb(0 0 0 / 0.78);
    cursor: zoom-out;
  }
  .lightbox img {
    position: relative;
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
    border-radius: var(--radius-sm);
    box-shadow: 0 8px 40px rgb(0 0 0 / 0.5);
    pointer-events: none;
  }
  .lb-close {
    position: absolute;
    top: 12px;
    right: 12px;
  }
  .att-thumb {
    width: 40px;
    height: 40px;
    object-fit: cover;
    border-radius: 4px;
  }
  .att-info {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .att-name {
    font-size: 12px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .att-sub {
    font-size: 10.5px;
  }
  .att-rm {
    border: 0;
    background: transparent;
    color: var(--text-2);
    cursor: pointer;
    padding: 2px;
  }
  .composer-box {
    max-width: 780px;
    margin: 0 auto;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--bg);
    padding: 7px 10px 6px;
    transition: border-color 0.15s;
  }
  .composer-box:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--accent) 45%, transparent);
  }
  .composer-input {
    width: 100%;
    height: 40px;
    min-height: 40px;
    max-height: 180px;
    resize: none;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
    font-family: var(--font-sans, 'Inter', system-ui, sans-serif);
    font-size: 14.5px;
    line-height: 1.48;
    padding: 2px 4px;
    box-sizing: border-box;
  }
  .composer-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding-top: 4px;
  }
  .composer-tools {
    display: flex;
    align-items: center;
    gap: 3px;
    min-width: 0;
  }
  .hint {
    font-size: 11.5px;
    margin-left: 6px;
    white-space: nowrap;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .opts-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    max-width: 230px;
    height: 28px;
    margin-left: 3px;
    padding: 0 9px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: transparent;
    color: var(--text-2);
    font-size: 12px;
    cursor: pointer;
  }
  .opts-chip > :global(svg) {
    flex: none;
  }
  .opts-chip > span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .opts-chip:hover {
    border-color: var(--accent);
    color: var(--text);
  }
  /* A phone while the agent works (one more button): the words before the icon. */
  @media (max-width: 480px) {
    .opts-chip {
      padding: 0 8px;
      margin-left: 0;
    }
    .opts-chip.tight {
      padding: 0 5px;
    }
    .opts-chip.tight > :global(svg) {
      display: none;
    }
  }
  .opts-chip.risky {
    border-color: var(--danger);
    color: var(--danger);
  }
  .opts-chip:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .slash-hint {
    max-width: 780px;
    margin: 0 auto 6px;
    padding: 0 10px;
    box-sizing: border-box;
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .send-btn {
    height: 30px;
    padding: 0 12px;
    border-radius: 8px;
    gap: 5px;
    font-size: 13px;
  }
  .hidden-input {
    display: none;
  }
  .files-drawer {
    width: 280px;
    flex: none;
    border-left: 1px solid var(--border);
    background: var(--surface);
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .drawer-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
    font-size: 13px;
  }
  .drawer-acts {
    display: flex;
    gap: 2px;
  }
  .drawer-path {
    padding: 6px 10px 4px;
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .drawer-filter {
    margin: 4px 10px 6px;
    height: 28px;
    padding: 0 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg);
    color: var(--text);
    font-size: 12.5px;
  }
  .drawer-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 2px 6px 10px;
  }
  .drawer-state {
    padding: 16px 8px;
    font-size: 12.5px;
    text-align: center;
  }
  .drawer-state.err {
    color: var(--danger);
  }
  .file-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 6px 8px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text);
    font-size: 12.5px;
    text-align: left;
    cursor: pointer;
  }
  .file-row:hover {
    background: var(--surface-2);
  }
  .file-row :global(.f-dir) {
    color: var(--accent);
  }
  .f-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .f-size {
    font-size: 11px;
    flex: none;
  }
  .drop-overlay {
    position: absolute;
    inset: 10px;
    z-index: 40;
    border: 2px dashed var(--accent);
    border-radius: 16px;
    background: color-mix(in srgb, var(--bg) 88%, var(--accent));
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    pointer-events: none;
  }
  .mono {
    font-family: var(--font-mono, monospace);
  }
  :global(.spin) {
    animation: agent-spin 1s linear infinite;
  }
  @keyframes agent-spin {
    to { transform: rotate(360deg); }
  }
  .btn.small {
    height: 28px;
    padding: 0 8px;
    font-size: 12.5px;
    gap: 5px;
  }
  .btn.icon.small {
    width: 28px;
    padding: 0;
  }
  .thinking-stop {
    width: 24px;
    height: 24px;
    border-radius: 7px;
    border: 1px solid color-mix(in srgb, var(--danger) 40%, var(--border));
    background: color-mix(in srgb, var(--danger) 12%, transparent);
    color: var(--danger);
    display: grid;
    place-items: center;
    cursor: pointer;
    flex: none;
  }
  .tmux-screen {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 16px 14px 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 780px;
    width: 100%;
    margin: 0 auto;
    box-sizing: border-box;
  }
  .tmux-screen-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
  }
  .tmux-screen-titles {
    flex: 1;
    min-width: 0;
  }
  .tmux-screen-titles h3 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    font-size: 17px;
    font-weight: 600;
  }
  .tmux-screen-titles .hd {
    flex: none;
    width: 10px;
    height: 10px;
    border-radius: 3px;
  }
  .tmux-screen-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .acp-active-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 14px;
  }
  .section-sub-head {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--accent);
    padding: 0 2px;
  }
  .tmux-card.acp-card {
    border-left: 3px solid var(--accent);
  }
  .tmux-card.saved-acp-card {
    border-left: 3px solid color-mix(in srgb, var(--accent) 45%, var(--border));
  }
  .acp-question-card {
    margin: 8px 12px 0;
    padding: 12px 14px;
    border: 1px solid color-mix(in srgb, var(--accent) 50%, var(--border));
    border-radius: 12px;
    background: color-mix(in srgb, var(--accent) 7%, var(--surface));
    display: flex;
    flex-direction: column;
    gap: 10px;
    /* Shrinks to what the screen has left (a phone's keyboard is up while an answer is typed). */
    flex: 0 1 auto;
    min-height: 0;
    max-height: 68%;
    box-sizing: border-box;
  }
  .acp-q-body {
    flex: 0 1 auto;
    min-height: 44px;
    overflow-y: auto;
    overscroll-behavior: contain;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .acp-q-body .acp-q-block {
    flex: none;
  }
  .acp-q-body .q-opts {
    max-height: none;
    overflow: visible;
  }
  /* A keyboard is up on a small screen: the question gets all there is. */
  @media (max-height: 520px) {
    .acp-question-card {
      max-height: 100%;
      margin-top: 2px;
      padding: 6px 10px 8px;
      gap: 5px;
    }
  }
  .acp-question-card > :global(:not(.acp-q-body)) {
    flex: none;
  }
  .acp-q-top {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 13px;
    color: var(--accent);
  }
  .acp-q-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .acp-q-prompt {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: 13.5px;
    font-weight: 500;
    color: var(--text);
  }
  .tmux-grid {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .agents-empty {
    margin: 2px 4px;
    font-size: 12.5px;
  }
  .tmux-card {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px 4px 4px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
  }
  .tmux-card.active {
    border-color: color-mix(in srgb, var(--accent) 60%, var(--border));
    background: color-mix(in srgb, var(--accent) 8%, var(--surface));
  }
  .tmux-card-main {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 8px;
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .tmux-card-info {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .tmux-card-top {
    display: flex;
    align-items: center;
    gap: 7px;
    flex-wrap: wrap;
    font-size: 13.5px;
  }
  .tmux-target {
    font-size: 12px;
    color: var(--text-2);
  }
  .tmux-tag {
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--ok, #22c55e) 15%, transparent);
    color: var(--ok, #22c55e);
    font-weight: 500;
  }
  .tmux-card-sub {
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (max-width: 720px) {
    .hide-sm {
      display: none;
    }
    .feed {
      padding: 12px 10px 16px;
    }
    .agent-avatar {
      display: none;
    }
    .agent-body {
      padding: 11px 13px;
      border-radius: 14px;
    }
    .files-drawer {
      position: absolute;
      inset: 42px 0 0 0;
      width: 100%;
      z-index: 25;
      border-left: 0;
    }
  }

  .sys-prompt-wrap {
    margin-bottom: 6px;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .sys-prompt-pill {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 4px 9px;
    border-radius: 8px;
    border: 1px dashed var(--border);
    background: color-mix(in srgb, var(--surface-2) 80%, transparent);
    color: var(--text-2);
    font: inherit;
    font-size: 11px;
    text-align: left;
    cursor: pointer;
    min-width: 0;
  }
  .sys-prompt-pill:hover {
    border-color: var(--accent);
    color: var(--text);
  }
  .sys-prompt-lbl {
    flex-shrink: 0;
    font-weight: 600;
  }
  .sys-prompt-preview {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    opacity: 0.8;
  }
  .sys-prompt-act {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 3px;
    color: var(--accent);
    font-weight: 500;
  }
  .sys-prompt-editor {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 7px 8px;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--surface-2);
  }
  .sys-prompt-input {
    width: 100%;
    resize: vertical;
    min-height: 44px;
    padding: 6px 8px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    font-size: 12px;
    line-height: 1.4;
    box-sizing: border-box;
  }
  .sys-prompt-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 10.5px;
  }

  .question-card {
    margin-bottom: 8px;
    padding: 10px 11px;
    border-radius: var(--radius-md);
    border: 1px solid color-mix(in srgb, var(--accent) 45%, var(--border));
    background: var(--surface);
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: 55dvh;
    overflow-y: auto;
  }
  .q-head {
    display: flex;
    align-items: flex-start;
    gap: 7px;
    font-size: 13px;
    line-height: 1.4;
    color: var(--text);
  }
  .q-head :global(svg) {
    flex-shrink: 0;
    margin-top: 2px;
    color: var(--accent);
  }
  .q-opts {
    display: flex;
    flex-direction: column;
    gap: 5px;
    max-height: 210px;
    overflow-y: auto;
  }
  .q-opt {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    width: 100%;
    padding: 8px 10px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
    font-size: 13px;
    line-height: 1.35;
    text-align: left;
    cursor: pointer;
  }
  .q-opt:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .q-opt.selected,
  .q-opt.checked {
    border-color: var(--accent);
    background: color-mix(in srgb, var(--accent) 16%, var(--surface-2));
  }
  .q-num {
    flex-shrink: 0;
    color: var(--accent);
    font-weight: 600;
    font-size: 12px;
    margin-top: 1px;
  }
  .sess-name {
    font-weight: 600;
  }
  .tmux-agent {
    color: var(--text-2);
    font-size: 12px;
  }
  .acp-up-btn {
    flex-shrink: 0;
    gap: 4px;
    color: var(--accent);
  }
  .acp-install {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    padding: 2px 12px 8px;
    font-size: 11px;
    user-select: text;
  }
  .acp-install code {
    word-break: break-all;
  }
  .acp-install-note {
    color: var(--warning, var(--text-2));
  }
  .chat-beta-btn {
    flex-shrink: 0;
    gap: 4px;
  }
  .chat-beta-btn .beta {
    color: var(--accent);
    font-weight: 700;
    font-size: 11px;
  }
  .q-hint {
    margin: 0;
    font-size: 12px;
    line-height: 1.4;
    color: var(--text-2);
  }
  .q-grp {
    flex-shrink: 0;
    padding: 1px 6px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
    font-size: 11px;
    font-weight: 600;
    margin-top: 1px;
  }
  .q-lbl {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .q-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .q-custom {
    display: flex;
    gap: 6px;
  }
  .q-in {
    flex: 1;
    min-width: 0;
    padding: 6px 9px;
    border-radius: 7px;
    border: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
  }
  .tui-keypad {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding-top: 2px;
  }
  .tui-keypad.standalone {
    margin-bottom: 6px;
    padding: 6px 8px;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--surface-2);
  }
  .kp-btn {
    padding: 4px 10px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text);
    font-family: var(--font-mono, monospace);
    font-size: 11.5px;
    cursor: pointer;
  }
  .kp-btn:hover {
    border-color: var(--accent);
  }
  .kp-btn.accent-kp {
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
    background: color-mix(in srgb, var(--accent) 16%, var(--surface-2));
    color: var(--accent);
    font-weight: 600;
  }

  .long-file-pill {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    margin-bottom: 6px;
    padding: 5px 9px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text-2);
    font: inherit;
    font-size: 11.5px;
    text-align: left;
    cursor: pointer;
  }
  .long-file-pill.on {
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
    background: color-mix(in srgb, var(--accent) 14%, var(--surface-2));
    color: var(--text);
  }
  .lf-txt {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .lf-act {
    flex-shrink: 0;
    color: var(--accent);
    font-weight: 600;
  }

  .tmux-st {
    font-size: 10.5px;
    padding: 1px 7px;
    border-radius: 999px;
    font-weight: 600;
  }
  .tmux-st.st-blocked { background: color-mix(in srgb, var(--danger) 18%, transparent); color: var(--danger); }
  .tmux-st.st-error { background: color-mix(in srgb, var(--warning) 18%, transparent); color: var(--warning); }
  .tmux-st.st-working { background: color-mix(in srgb, var(--info, #5ba8f5) 18%, transparent); color: var(--info, #5ba8f5); }
  .tmux-st.st-done { background: color-mix(in srgb, var(--ok, #22c55e) 16%, transparent); color: var(--ok, #22c55e); }
  .tmux-card-prev {
    font-size: 12px;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .drawer-tabs {
    display: inline-flex;
    gap: 4px;
    background: var(--bg);
    padding: 2px;
    border-radius: 7px;
    border: 1px solid var(--border);
  }
  .dtab {
    border: 0;
    background: transparent;
    color: var(--text-2);
    font-size: 11.5px;
    font-weight: 500;
    padding: 3px 8px;
    border-radius: 5px;
    cursor: pointer;
  }
  .dtab.on {
    background: var(--surface-2);
    color: var(--text);
    font-weight: 600;
  }
  .spawn-backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: var(--overlay, rgb(0 0 0 / 0.6));
    display: grid;
    place-items: center;
    padding: 14px;
  }
  .spawn-dialog {
    width: min(460px, 100%);
    max-height: calc(var(--app-h, 100dvh) * 0.88);
    overflow: auto;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    box-shadow: 0 18px 48px rgb(0 0 0 / 0.5);
  }
  .spawn-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 15px;
  }
  .sf {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-2);
  }
  .sf-row { display: flex; gap: 6px; align-items: center; }
  .sf-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .sf-check {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    font-size: 12.5px;
    color: var(--text);
    cursor: pointer;
  }
  .sf-ta { height: auto; padding: 8px; resize: vertical; }
  .setup-box {
    border: 1px solid color-mix(in srgb, var(--warning, #f59e0b) 40%, var(--border));
    background: color-mix(in srgb, var(--warning, #f59e0b) 8%, var(--bg));
    border-radius: 8px;
    padding: 8px 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .setup-title { font-size: 12px; font-weight: 600; color: var(--warning, #f59e0b); }
  .setup-pre {
    margin: 0;
    padding: 6px 8px;
    border-radius: 6px;
    background: var(--bg);
    font-size: 11px;
    max-height: 110px;
    overflow: auto;
    white-space: pre-wrap;
  }
  .spawn-err { color: var(--danger); font-size: 12.5px; }
  .spawn-foot { display: flex; justify-content: flex-end; gap: 8px; margin-top: 4px; }
  /* The agents' list can be long (install hints): the button stays in view at the dialog's foot. */
  .acp-foot {
    position: sticky;
    bottom: -16px;
    margin: 4px -16px -16px;
    padding: 10px 16px 16px;
    background: var(--surface);
    border-top: 1px solid var(--border);
  }
  .acp-perm-card {
    margin: 6px 12px 0;
    padding: 10px 12px;
    border-radius: 12px;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    background: color-mix(in srgb, var(--accent) 10%, var(--surface));
    display: flex;
    flex-direction: column;
    gap: 8px;
    flex: 0 1 auto;
    min-height: 0;
    max-height: 68%;
    box-sizing: border-box;
  }
  .acp-perm-head {
    flex: 0 1 auto;
    min-height: 20px;
    max-height: 40%;
    overflow-y: auto;
    overflow-wrap: anywhere;
  }
  .acp-perm-head {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--accent);
  }
  .acp-perm-desc {
    margin: 0;
    padding: 6px 8px;
    border-radius: 8px;
    background: var(--bg);
    font-size: 11.5px;
    white-space: pre-wrap;
    word-break: break-word;
    flex: 0 1 auto;
    min-height: 40px;
    overflow: auto;
    overscroll-behavior: contain;
  }
  .acp-perm-actions {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .cp-pane {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .cp-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
  }
  .cp-list {
    flex: 1;
    overflow: auto;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .cp-card {
    padding: 8px 10px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .cp-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    font-size: 12.5px;
  }
  .cp-lbl {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cp-sha {
    font-size: 11px;
    color: var(--accent);
    flex: none;
  }
  .cp-meta {
    font-size: 11px;
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .cp-restore {
    align-self: flex-start;
    margin-top: 2px;
  }
  .acp-agent-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .acp-agent-row {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 11px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .acp-agent-row:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .acp-agent-row.on {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .acp-agent-row:disabled {
    opacity: 0.45;
    cursor: default;
  }

  /* The agent's steps (ACP): one line each, the live one turning; output on a click. */
  .steps {
    list-style: none;
    margin: 0 0 var(--space-2);
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .step-line {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .step-head {
    display: flex;
    align-items: center;
    gap: 7px;
    flex: 1;
    min-width: 0;
    min-height: 28px;
    padding: 3px 8px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    font: inherit;
    font-size: var(--font-size-sm);
    text-align: left;
    cursor: pointer;
  }
  .step-head:disabled {
    cursor: default;
  }
  .step-head:not(:disabled):hover {
    background: var(--surface-2);
  }
  .step-ico {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    flex: none;
    border-radius: 6px;
    background: var(--surface-2);
    color: var(--text-2);
  }
  .step.live .step-ico {
    color: var(--accent);
  }
  .step.fail .step-ico,
  .step.fail .step-state {
    color: var(--danger);
  }
  .step-title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .step.live .step-title {
    color: var(--text);
  }
  .step.thought .step-title {
    font-style: italic;
  }
  .step-loc {
    flex: none;
    max-width: 40%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    padding: 1px 6px;
    border: 0;
    border-radius: 4px;
    background: var(--surface-2);
    color: var(--accent);
    font-size: var(--font-size-xs);
    cursor: pointer;
  }
  .step-loc:hover {
    text-decoration: underline;
  }
  .step-time {
    flex: none;
    font-size: var(--font-size-xs);
  }
  .step-state {
    display: flex;
    flex: none;
    margin-left: auto;
    color: var(--success);
  }
  .step.live .step-state {
    color: var(--accent);
  }
  .thought-peek,
  .thought-text {
    margin: 0 8px 4px 35px;
    color: var(--text-3);
    font-size: var(--font-size-sm);
    font-style: italic;
    white-space: pre-wrap;
    user-select: text;
    -webkit-user-select: text;
  }
  .older-btn {
    align-self: center;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    margin: 0 auto var(--space-2);
    padding: 4px 12px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface-2);
    color: var(--text-2);
    font-size: var(--font-size-sm);
    cursor: pointer;
  }
  .older-btn:disabled {
    cursor: default;
    opacity: 0.7;
  }
  .compact-note {
    margin-left: 0;
  }
  .thought-peek {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .steps .tool-out {
    margin: 2px 8px 6px 35px;
    padding-right: 38px;
  }
  .out-box {
    position: relative;
  }
  .out-box > .copy-msg {
    position: absolute;
    top: 4px;
    right: 12px;
    background: var(--bg);
  }
  .tool-out .add {
    color: var(--success);
  }
  .tool-out .del {
    color: var(--danger);
  }
  /* The agent's plan above the composer while it works. */
  .plan-card {
    max-width: 780px;
    margin: 0 auto var(--space-2);
    padding: 4px 6px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-1);
  }
  .plan-head {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    min-height: 28px;
    border: 0;
    background: none;
    color: var(--text);
    font: inherit;
    font-size: var(--font-size-sm);
    font-weight: 600;
    cursor: pointer;
  }
  .plan-list {
    list-style: none;
    margin: 0;
    padding: 0 4px 4px 20px;
    max-height: calc(var(--app-h, 100dvh) * 0.3);
    overflow: auto;
  }
  .plan-item {
    display: flex;
    gap: 7px;
    align-items: baseline;
    padding: 2px 0;
    color: var(--text-2);
    font-size: var(--font-size-sm);
  }
  .plan-item :global(svg) {
    flex: none;
    transform: translateY(2px);
  }
  .plan-item.done {
    color: var(--text-3);
    text-decoration: line-through;
  }
  .plan-item.now {
    color: var(--text);
  }

  /* Messages waiting for the agent's turn to end. */
  .queue-card {
    max-width: 780px;
    margin: 0 auto var(--space-2);
    padding: 6px 8px;
    border: 1px dashed var(--border-strong, var(--border));
    border-radius: var(--radius-sm);
  }
  .queue-head {
    font-size: var(--font-size-xs);
    font-weight: 600;
    color: var(--text-2);
    padding: 0 2px 4px;
  }
  .queue-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: calc(var(--app-h, 100dvh) * 0.25);
    overflow: auto;
  }
  .queue-item {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 30px;
    font-size: var(--font-size-sm);
  }
  .queue-n {
    width: 14px;
    text-align: right;
    flex: none;
  }
  .queue-text {
    min-width: 0;
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .queue-att {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .send-now-btn {
    margin-right: 6px;
  }

  /* The new-agent dialog: how it runs, two cards side by side. */
  .run-modes {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }
  @media (max-width: 520px) {
    .run-modes {
      grid-template-columns: 1fr;
    }
  }
  .run-mode {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .run-mode > span {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: var(--font-size-sm);
  }
  .run-mode .muted {
    font-size: var(--font-size-xs);
  }
  .run-mode.on {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .run-mode :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .spawn-form {
    display: flex;
    flex-direction: column;
    gap: inherit;
  }
  .browse-btn {
    flex: none;
  }

  /* ── The session choice as cards (A1): two buttons, then sections of cards. */
  .sess-actions {
    display: flex;
    gap: 8px;
    margin-bottom: 6px;
  }
  .sess-actions > .btn,
  .sess-actions .std-cli-card {
    flex: 1;
  }
  .sess-actions .btn {
    width: 100%;
    justify-content: center;
    min-height: 44px;
    font-size: 14.5px;
    font-weight: 600;
  }
  .sess-new {
    color: var(--accent);
  }
  .sess-sec {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 40px;
    margin-top: 10px;
    padding: 0 4px;
    border: 0;
    background: none;
    color: var(--text-3);
    font: 600 12px var(--font-ui);
    letter-spacing: 0.04em;
    text-transform: uppercase;
    text-align: left;
  }
  .sess-sec .n {
    font-weight: 500;
  }
  .sess-sec .tog {
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--accent);
    font-size: 13.5px;
    font-weight: 500;
    letter-spacing: 0;
    text-transform: none;
  }
  .sess-toggle {
    cursor: pointer;
  }
  .tmux-card {
    padding: 2px 2px 2px 4px;
    -webkit-touch-callout: none;
    user-select: none;
  }
  .tmux-card-main {
    padding: 10px 8px 10px 10px;
  }
  .tmux-card-top {
    flex-wrap: nowrap;
    gap: 8px;
  }
  .card-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 15px;
    font-weight: 600;
  }
  .tmux-card .tmux-st {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    flex: none;
    height: 24px;
    padding: 0 9px;
    font-size: 12.5px;
    font-weight: 600;
  }
  .tmux-card-prev {
    font-size: 13.5px;
    color: var(--text-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tmux-card-sub {
    display: flex;
    align-items: center;
    gap: 5px;
    color: var(--text-3);
    font-size: 12.5px;
  }
  /* «вкладка» and the time are kept whole: the line wraps on a narrow card instead of cutting them. */
  .tmux-card-sub:has(.in-tab, .used-at) {
    flex-wrap: wrap;
    white-space: normal;
  }
  .tmux-card-sub .in-tab,
  .tmux-card-sub .used-at {
    white-space: nowrap;
  }
  .tmux-card-sub :global(svg) {
    flex: none;
  }
  .tmux-card-sub .tmux-agent {
    color: var(--text-2);
  }
  .tmux-card-sub .sess-name {
    font-weight: 400;
  }
  .in-tab {
    color: var(--accent);
  }
  .card-more {
    flex: none;
    width: 40px;
    height: 40px;
    color: var(--text-2);
  }
  .shell-card .tmux-card-main {
    padding: 8px 8px 8px 10px;
  }
  .shell-dir {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-3);
    font-size: 12px;
  }
  .shell-card .card-title {
    flex: none;
    max-width: 50%;
  }
  .sess-more {
    align-self: center;
  }
  @media (pointer: coarse) {
    .card-more {
      width: 44px;
      height: 44px;
    }
    .card-title {
      font-size: 16px;
    }
    .tmux-card-prev {
      font-size: 14px;
    }
    .tmux-card-sub {
      font-size: 13px;
    }
  }
</style>
