// Conversation history of AI agents (tmux and ACP), kept in the vault's encrypted agent data.
// Bounded by 14-day TTL (or "keep all", within larger limits), per-session message cap, session cap, and total byte budget with LRU eviction.
import type { AgentKind } from '../api/types'
import type { ChatMessage } from './parser'

const STORAGE_KEY = 'omnimea.agentHistory.v2'
export const MAX_AGE_MS = 14 * 24 * 3600 * 1000
export const MAX_MESSAGES_PER_SESSION = 200
export const MAX_SESSIONS = 40
export const MAX_TOTAL_CHARS = 3_500_000

export interface SessionHistory {
  key: string
  hostId: string
  sessionName: string
  paneId: string
  agent: AgentKind
  agentLabel: string
  cwd: string
  updatedAt: number
  messages: ChatMessage[]
}

interface Store {
  version: 1
  sessions: Record<string, SessionHistory>
}

export interface StorageLike {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
}

// Where histories go: the vault's encrypted agent data (agent/vaultstore.ts sets it), never
// localStorage; none set (tests pass their own), nothing is kept.
let storageOf: StorageLike | null = null
export function setHistoryStorage(s: StorageLike | null) {
  storageOf = s
}
function defaultStorage(): StorageLike | null {
  return storageOf
}

/** How much is kept: two weeks by default, or everything ("keep all" in Settings) within limits. */
const limits = { age: MAX_AGE_MS, perSession: MAX_MESSAGES_PER_SESSION, sessions: MAX_SESSIONS, total: MAX_TOTAL_CHARS }
export function setHistoryKeepAll(all: boolean) {
  Object.assign(limits, all
    ? { age: Infinity, perSession: 5000, sessions: 1000, total: 20_000_000 }
    : { age: MAX_AGE_MS, perSession: MAX_MESSAGES_PER_SESSION, sessions: MAX_SESSIONS, total: MAX_TOTAL_CHARS })
}

export function sessionHistoryKey(hostId: string, sessionName: string, paneId: string): string {
  return `${hostId}::${sessionName}::${paneId}`
}

function readStore(storage: StorageLike | null = defaultStorage(), now = Date.now()): Store {
  if (!storage) return { version: 1, sessions: {} }
  try {
    const raw = storage.getItem(STORAGE_KEY)
    if (!raw) return { version: 1, sessions: {} }
    const parsed = JSON.parse(raw) as Partial<Store>
    if (parsed.version !== 1 || !parsed.sessions || typeof parsed.sessions !== 'object') {
      return { version: 1, sessions: {} }
    }
    const sessions: Record<string, SessionHistory> = {}
    for (const [k, v] of Object.entries(parsed.sessions)) {
      if (!v || typeof v !== 'object' || !Array.isArray(v.messages)) continue
      if (now - (v.updatedAt ?? 0) > limits.age) continue
      sessions[k] = v
    }
    return { version: 1, sessions }
  } catch {
    return { version: 1, sessions: {} }
  }
}

function pruneStore(store: Store, now = Date.now()): Store {
  const entries = Object.entries(store.sessions)
    .filter(([, s]) => now - s.updatedAt <= limits.age && s.messages.length > 0)
    .map(([k, s]) => [
      k,
      {
        ...s,
        messages: s.messages.slice(-limits.perSession),
      },
    ] as [string, SessionHistory])
    // Newest first for LRU eviction from the tail.
    .sort((a, b) => b[1].updatedAt - a[1].updatedAt)
    .slice(0, limits.sessions)

  let total = 0
  const kept: Record<string, SessionHistory> = {}
  for (const [k, s] of entries) {
    const size = JSON.stringify(s).length
    if (total + size > limits.total && Object.keys(kept).length > 0) break
    kept[k] = s
    total += size
  }
  return { version: 1, sessions: kept }
}

function writeStore(store: Store, storage: StorageLike | null = defaultStorage(), now = Date.now()) {
  if (!storage) return
  let pruned = pruneStore(store, now)
  for (let attempt = 0; attempt < 5; attempt++) {
    try {
      storage.setItem(STORAGE_KEY, JSON.stringify(pruned))
      return
    } catch {
      // Quota exceeded: drop the oldest session and retry.
      const keys = Object.keys(pruned.sessions).sort(
        (a, b) => pruned.sessions[a].updatedAt - pruned.sessions[b].updatedAt,
      )
      if (!keys.length) return
      delete pruned.sessions[keys[0]]
    }
  }
}

/** Load saved messages for `(hostId, sessionName, paneId)` with fallback to same host+sessionName after reconnect. */
export function loadSessionHistory(
  hostId: string,
  sessionName: string,
  paneId: string,
  storage: StorageLike | null = defaultStorage(),
  now = Date.now(),
): SessionHistory | null {
  const store = readStore(storage, now)
  const exact = store.sessions[sessionHistoryKey(hostId, sessionName, paneId)]
  if (exact) return exact
  // Fallback: pane ID may change if tmux restarted on the server.
  const candidates = Object.values(store.sessions)
    .filter((s) => s.hostId === hostId && s.sessionName === sessionName)
    .sort((a, b) => b.updatedAt - a.updatedAt)
  return candidates[0] ?? null
}

/** Merge previously cached messages with newly captured live messages without losing scrollback or duplicating turns. */
export function mergeMessages(cached: ChatMessage[], live: ChatMessage[]): ChatMessage[] {
  if (!cached.length) return live.slice(-limits.perSession)
  if (!live.length) return cached.slice(-limits.perSession)

  const norm = (s: string) => s.replace(/\s+/g, ' ').trim().slice(0, 140)
  const sig = (m: ChatMessage) => `${m.role}::${norm(m.text)}`

  // Drop stale pending optimistic user messages that now appear in live output.
  const liveSigs = new Set(live.map(sig))
  const cleanCached = cached.filter((m) => !m.pending || !liveSigs.has(sig(m)))

  // Find overlap between the tail of cached and the head of live.
  const firstLiveSig = sig(live[0])
  let overlapStart = -1
  for (let i = cleanCached.length - 1; i >= 0; i--) {
    if (sig(cleanCached[i]) === firstLiveSig) {
      overlapStart = i
      break
    }
  }

  let merged: ChatMessage[]
  if (overlapStart >= 0) {
    merged = [...cleanCached.slice(0, overlapStart), ...live]
  } else {
    // Live capture scrolled past cached tail, or is a continuation after reconnect.
    // Avoid duplicating exact last message.
    const lastCached = cleanCached[cleanCached.length - 1]
    if (lastCached && sig(lastCached) === firstLiveSig) {
      merged = [...cleanCached.slice(0, -1), ...live]
    } else {
      merged = [...cleanCached, ...live]
    }
  }

  // Keep any still-pending optimistic user message at the end if live output hasn't echoed it yet.
  for (const m of cached) {
    if (m.pending && !liveSigs.has(sig(m)) && !merged.some((x) => sig(x) === sig(m))) {
      merged.push(m)
    }
  }

  return merged.slice(-limits.perSession)
}

/** Persist updated session history locally. */
export function saveSessionHistory(
  entry: Omit<SessionHistory, 'key' | 'updatedAt'>,
  storage: StorageLike | null = defaultStorage(),
  now = Date.now(),
): SessionHistory {
  const key = sessionHistoryKey(entry.hostId, entry.sessionName, entry.paneId)
  const store = readStore(storage, now)
  const saved: SessionHistory = {
    ...entry,
    key,
    updatedAt: now,
    messages: entry.messages.slice(-limits.perSession),
  }
  store.sessions[key] = saved
  writeStore(store, storage, now)
  return saved
}

/** Clear local cached history for one session. */
export function clearSessionHistory(
  hostId: string,
  sessionName: string,
  paneId: string,
  storage: StorageLike | null = defaultStorage(),
  now = Date.now(),
) {
  const store = readStore(storage, now)
  delete store.sessions[sessionHistoryKey(hostId, sessionName, paneId)]
  writeStore(store, storage, now)
}

const ACP_STORAGE_KEY = 'omnimea.acpHistory.v1'

export interface AcpHistoryEntry {
  key: string
  hostId: string
  sessionId: string
  agent: AgentKind
  label: string
  cwd: string
  updatedAt: number
  messages: ChatMessage[]
  title?: string
  /** Where the agent's output stood when these messages were all it had said (a joined agent's
   *  `checkpoint`): a device joins again from there instead of reading the whole conversation. */
  checkpoint?: AcpCheckpoint
}

export interface AcpCheckpoint {
  /** The agent's folder on the host (`RunningAcp.keep`): the offset is into its output. */
  keep: string
  offset: number
  /** How many of the kept messages it covers; the last of them as it was then (later output may
   *  have gone on into it). */
  count: number
  last: ChatMessage
}

interface AcpStore {
  version: 1
  sessions: Record<string, AcpHistoryEntry>
}

export function acpHistoryKey(hostId: string, sessionId: string): string {
  return `${hostId}::${sessionId}`
}

function readAcpStore(storage: StorageLike | null = defaultStorage(), now = Date.now()): AcpStore {
  if (!storage) return { version: 1, sessions: {} }
  try {
    const raw = storage.getItem(ACP_STORAGE_KEY)
    if (!raw) return { version: 1, sessions: {} }
    const parsed = JSON.parse(raw) as Partial<AcpStore>
    if (parsed.version !== 1 || !parsed.sessions || typeof parsed.sessions !== 'object') {
      return { version: 1, sessions: {} }
    }
    const sessions: Record<string, AcpHistoryEntry> = {}
    for (const [k, v] of Object.entries(parsed.sessions)) {
      if (!v || typeof v !== 'object' || !Array.isArray(v.messages)) continue
      if (now - (v.updatedAt ?? 0) > limits.age) continue
      sessions[k] = v
    }
    return { version: 1, sessions }
  } catch {
    return { version: 1, sessions: {} }
  }
}

function writeAcpStore(store: AcpStore, storage: StorageLike | null = defaultStorage(), now = Date.now()) {
  if (!storage) return
  const entries = Object.entries(store.sessions)
    .filter(([, s]) => now - s.updatedAt <= limits.age && s.messages.length > 0)
    .map(([k, s]) => [k, cutAcp(s)] as [string, AcpHistoryEntry])
    .sort((a, b) => b[1].updatedAt - a[1].updatedAt)
    .slice(0, limits.sessions)
  let total = 0
  const kept: Record<string, AcpHistoryEntry> = {}
  for (const [k, s] of entries) {
    const size = JSON.stringify(s).length
    if (total + size > limits.total && Object.keys(kept).length > 0) break
    kept[k] = s
    total += size
  }
  const pruned: AcpStore = { version: 1, sessions: kept }
  for (let attempt = 0; attempt < 5; attempt++) {
    try {
      storage.setItem(ACP_STORAGE_KEY, JSON.stringify(pruned))
      return
    } catch {
      const keys = Object.keys(pruned.sessions).sort(
        (a, b) => pruned.sessions[a].updatedAt - pruned.sessions[b].updatedAt,
      )
      if (!keys.length) return
      delete pruned.sessions[keys[0]]
    }
  }
}

/** An entry within the message limit, its checkpoint moved with the cut (gone when cut off). */
function cutAcp(e: AcpHistoryEntry): AcpHistoryEntry {
  const cut = Math.max(0, e.messages.length - limits.perSession)
  if (!cut) return e
  const cp = e.checkpoint
  return { ...e, messages: e.messages.slice(cut), checkpoint: cp && cp.count - cut >= 1 ? { ...cp, count: cp.count - cut } : undefined }
}

/** Load locally persisted ACP messages for `(hostId, sessionId)`. */
export function loadAcpHistory(
  hostId: string,
  sessionId: string,
  storage: StorageLike | null = defaultStorage(),
  now = Date.now(),
): ChatMessage[] {
  if (!hostId || !sessionId) return []
  const store = readAcpStore(storage, now)
  return store.sessions[acpHistoryKey(hostId, sessionId)]?.messages ?? []
}

/** The kept entry of `(hostId, sessionId)`, if any. */
export function loadAcpEntry(
  hostId: string,
  sessionId: string,
  storage: StorageLike | null = defaultStorage(),
  now = Date.now(),
): AcpHistoryEntry | undefined {
  if (!hostId || !sessionId) return undefined
  return readAcpStore(storage, now).sessions[acpHistoryKey(hostId, sessionId)]
}

/** The messages as they were at the entry's checkpoint into the output of agent `keep`, if it has one. */
export function checkpointMessages(entry: AcpHistoryEntry | undefined, keep: string): { offset: number; messages: ChatMessage[] } | undefined {
  const cp = entry?.checkpoint
  if (!entry || !cp || cp.keep !== keep || cp.count < 1 || cp.count > entry.messages.length || cp.offset < 1) return undefined
  return { offset: cp.offset, messages: [...entry.messages.slice(0, cp.count - 1), cp.last] }
}

/** Merge locally cached ACP messages with server `session/load` replay without duplicating turns.
 *  All of it is kept for the chat on screen; only what is saved is cut to the limit. */
export function mergeAcpReplay(cached: ChatMessage[], replayed: ChatMessage[]): ChatMessage[] {
  if (!replayed.length) return cached
  if (!cached.length) return replayed
  const norm = (s: string) => s.replace(/\s+/g, ' ').trim().slice(0, 140)
  const sig = (m: ChatMessage) => `${m.role}::${norm(m.text)}`
  const firstReplaySig = sig(replayed[0])
  const overlapIdx = cached.findIndex((m) => sig(m) === firstReplaySig)
  if (overlapIdx > 0) {
    return [...cached.slice(0, overlapIdx), ...replayed]
  }
  // Authoritative server replay wins (avoids duplicating if prompts had attachment footers).
  return replayed
}

/** Persist ACP conversation messages locally for fast restore and reconnect resilience. */
export function saveAcpHistory(
  entry: Omit<AcpHistoryEntry, 'key' | 'updatedAt'>,
  storage: StorageLike | null = defaultStorage(),
  now = Date.now(),
) {
  if (!entry.hostId || !entry.sessionId || entry.messages.length === 0) return
  const key = acpHistoryKey(entry.hostId, entry.sessionId)
  const store = readAcpStore(storage, now)
  store.sessions[key] = cutAcp({ ...entry, key, updatedAt: now })
  writeAcpStore(store, storage, now)
}

/** Clear locally cached ACP conversation history for one session. */
export function clearAcpHistory(
  hostId: string,
  sessionId: string,
  storage: StorageLike | null = defaultStorage(),
  now = Date.now(),
) {
  if (!hostId || !sessionId) return
  const store = readAcpStore(storage, now)
  delete store.sessions[acpHistoryKey(hostId, sessionId)]
  writeAcpStore(store, storage, now)
}
