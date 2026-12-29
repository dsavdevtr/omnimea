// Agent chat data (histories, drafts, last views of hosts): in memory while the vault is open and
// in an encrypted file of this device linked to the vault (`api.agentData`), never in localStorage.
// Locking wipes the memory copy; `ui.agentHistory` says how much is kept (off: memory only).
import { api } from '../api'
import { ui } from '../state.svelte'
import { setHistoryKeepAll, setHistoryStorage, type StorageLike } from './history'

/** The names kept; also the localStorage keys of versions before 0.5.1 (moved on first open). */
export const AGENT_KEYS = ['omnimea.agentHistory.v2', 'omnimea.acpHistory.v1', 'omnimea.agentDrafts.v1', 'omnimea.hostView.v1', 'omnimea.acpOpen.v1'] as const

const data = new Map<string, string>()
let loaded = false
let loading: Promise<void> | null = null
let dirty = false
let timer: ReturnType<typeof setTimeout> | null = null
let writing: Promise<void> = Promise.resolve()

/** Writes come together: at most one file write per this many ms (the rest on lock). */
const WRITE_EVERY = 1500

export const agentStore: StorageLike & { removeItem(key: string): void } = {
  getItem: (key) => data.get(key) ?? null,
  setItem(key, value) {
    data.set(key, value)
    schedule()
  },
  removeItem(key) {
    if (data.delete(key)) schedule()
  },
}

setHistoryStorage(agentStore)
// Browser tests (the mock backend) read what is kept in memory.
if (typeof window !== 'undefined' && !('__TAURI_INTERNALS__' in window)) {
  ;(globalThis as { __omnimeaAgentStore?: typeof agentStore }).__omnimeaAgentStore = agentStore
}

// Going to the background (a phone may end the app there) writes what is waiting.
if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'hidden') void flushAgentStore()
  })
}

/** Apply `ui.agentHistory` to the histories' limits (call when it changes). */
export function applyAgentHistory() {
  setHistoryKeepAll(ui.agentHistory === 'all')
}

function schedule() {
  dirty = true
  if (!loaded || timer) return
  timer = setTimeout(() => {
    timer = null
    void flushAgentStore()
  }, WRITE_EVERY)
}

/** Write what changed (none kept when the setting is off: the file goes). */
export function flushAgentStore(): Promise<void> {
  if (timer) {
    clearTimeout(timer)
    timer = null
  }
  if (!loaded || !dirty) return writing
  dirty = false
  const snapshot = ui.agentHistory === 'off' ? {} : Object.fromEntries(data)
  writing = writing.then(() => api.setAgentData(snapshot)).catch(() => {
    dirty = true
  })
  return writing
}

/**
 * Read the open vault's agent data, once per opening. Entries of older versions found in
 * localStorage move in for this vault's hosts (`hostIds`) and leave localStorage; those of other
 * vaults' hosts wait there for their vault (they expire with the history's age limit).
 */
export function loadAgentStore(hostIds: Set<string>): Promise<void> {
  if (loaded) return Promise.resolve()
  loading ??= (async () => {
    // Unreadable or locked: not loaded, so nothing written over the file (tried again next open).
    const saved = await api.agentData()
    // What was written meanwhile (rare: before the file was read) gives way to the file.
    for (const [k, v] of Object.entries(saved)) data.set(k, v)
    let moved = false
    for (const key of AGENT_KEYS) {
      let raw: string | null = null
      try {
        raw = localStorage.getItem(key)
      } catch {
        // No storage: nothing to move.
      }
      if (!raw) continue
      const { mine, rest } = splitLegacy(key, raw, hostIds)
      if (mine && ui.agentHistory !== 'off') {
        data.set(key, mergeLegacy(key, data.get(key) ?? null, mine))
        moved = true
      }
      try {
        if (rest) localStorage.setItem(key, rest)
        else localStorage.removeItem(key)
      } catch {
        // As above.
      }
    }
    loaded = true
    if (moved || dirty) {
      dirty = true
      await flushAgentStore()
    }
  })()
    .catch(() => {})
    .finally(() => (loading = null))
  return loading
}

/** Lock: the memory copy goes (write first with `flushAgentStore` while the vault is open). */
export function wipeAgentStore() {
  if (timer) clearTimeout(timer)
  timer = null
  data.clear()
  loaded = false
  dirty = false
}

/** The setting changed: off removes the file now, on writes what memory holds. */
export function agentHistoryChanged() {
  dirty = true
  void flushAgentStore()
}

/** Forget every chat kept (memory and file), keeping the setting. */
export async function clearAgentStore() {
  data.clear()
  dirty = true
  await flushAgentStore()
}

type Legacy = Record<string, unknown>

// The host's ID starts each entry's key ("<hostId>::…") in the drafts and histories; the views are
// keyed by host ID. Entries are split by whether that host is in the open vault.
function splitLegacy(key: string, raw: string, hostIds: Set<string>): { mine: string | null; rest: string | null } {
  try {
    const parsed = JSON.parse(raw) as Legacy
    const isStore = key !== 'omnimea.agentDrafts.v1' && key !== 'omnimea.hostView.v1'
    const entries = (isStore ? (parsed.sessions as Legacy | undefined) : parsed) ?? {}
    const mine: Legacy = {}
    const rest: Legacy = {}
    for (const [k, v] of Object.entries(entries)) (hostIds.has(k.split('::')[0]) ? mine : rest)[k] = v
    const wrap = (e: Legacy) => (Object.keys(e).length ? JSON.stringify(isStore ? { ...parsed, sessions: e } : e) : null)
    return { mine: wrap(mine), rest: wrap(rest) }
  } catch {
    return { mine: null, rest: null }
  }
}

function mergeLegacy(key: string, current: string | null, legacy: string): string {
  if (!current) return legacy
  try {
    const isStore = key !== 'omnimea.agentDrafts.v1' && key !== 'omnimea.hostView.v1'
    const a = JSON.parse(legacy) as Legacy
    const b = JSON.parse(current) as Legacy
    if (!isStore) return JSON.stringify({ ...a, ...b })
    return JSON.stringify({ ...b, sessions: { ...(a.sessions as Legacy), ...(b.sessions as Legacy) } })
  } catch {
    return current
  }
}
