// How ACP chats are opened: the permission mode chosen last for each agent (new chats start in it),
// and the other folders and the sandbox of each chat (resumed with them). In the encrypted store.
import type { AgentKind } from '../api'
import { agentStore } from './vaultstore'

const KEY = 'omnimea.acpOpen.v1'
const DRAFTS_KEY = 'omnimea.agentDrafts.v1'
const CHATS_KEPT = 200

export interface ChatOpen {
  dirs?: string[]
  sandbox?: boolean
}
interface Store {
  modes: Record<string, string>
  chats: Record<string, ChatOpen>
}

/** Antigravity's launch flag as one more of its permission modes: chosen in an open chat, its agent
 *  is started again with it (or without) on the same conversation. */
export const SKIP_MODE = 'dangerously-skip-permissions'

/** A mode in which the agent asks nothing: chosen only after a warning, never remembered. */
export const risky = (value: string | null | undefined) => /bypass|full.?access|yolo|danger/i.test(value ?? '')

function read(): Store {
  try {
    const v = JSON.parse(agentStore.getItem(KEY) ?? '{}') as Partial<Store>
    return { modes: v.modes ?? {}, chats: v.chats ?? {} }
  } catch {
    return { modes: {}, chats: {} }
  }
}
const write = (s: Store) => agentStore.setItem(KEY, JSON.stringify(s))

export function rememberMode(agent: AgentKind, mode: string) {
  if (!mode || risky(mode)) return
  const s = read()
  s.modes[agent] = mode
  write(s)
}
export const rememberedMode = (agent: AgentKind): string | undefined => {
  const mode = read().modes[agent]
  return risky(mode) ? undefined : mode
}

/** Running without questions is not kept: a chat resumed later asks again. */
export function keepChatOpen(hostId: string, sessionId: string, open: ChatOpen) {
  const s = read()
  const key = `${hostId}|${sessionId}`
  const had = !!s.chats[key]
  delete s.chats[key]
  if (open.dirs?.length || open.sandbox) s.chats[key] = { dirs: open.dirs?.length ? open.dirs : undefined, sandbox: open.sandbox || undefined }
  else if (!had) return
  s.chats = Object.fromEntries(Object.entries(s.chats).slice(-CHATS_KEPT))
  write(s)
}
export const chatOpen = (hostId: string, sessionId: string): ChatOpen => read().chats[`${hostId}|${sessionId}`] ?? {}

// ---- Unsent drafts, by the chat's key ----

export const acpDraftKey = (hostId: string, sessionId: string) => `${hostId}::acp::${sessionId}`

export function readDraft(key: string): string {
  try {
    const all = JSON.parse(agentStore.getItem(DRAFTS_KEY) ?? '{}') as Record<string, string>
    return typeof all[key] === 'string' ? all[key] : ''
  } catch {
    return ''
  }
}

export function writeDraft(key: string, value: string) {
  try {
    const all = JSON.parse(agentStore.getItem(DRAFTS_KEY) ?? '{}') as Record<string, string>
    if (value) all[key] = value
    else delete all[key]
    // Keep at most 40 drafts.
    const keys = Object.keys(all)
    if (keys.length > 40) {
      for (const k of keys.slice(0, keys.length - 40)) delete all[k]
    }
    agentStore.setItem(DRAFTS_KEY, JSON.stringify(all))
  } catch {
    // ignore quota errors
  }
}
