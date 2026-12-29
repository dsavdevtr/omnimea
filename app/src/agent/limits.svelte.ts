// What was last known of an agent's use, shown at once while a fresh answer is on its way: the account's 5-hour and weekly limits by host and agent, and the context in use by
// conversation. Kept with the agent chats' data (`vaultstore`), so it is there after a restart.
import type { AgentKind, UsageMetrics } from '../api/types'
import { agentStore } from './vaultstore'

const KEY = 'omnimea.agentUsage.v1'
const MAX_CONTEXTS = 120

interface KeptLimits {
  h5: number | null
  h5Detail: string | null
  h5Reset: number | null
  week: number | null
  weekDetail: string | null
  weekReset: number | null
  /** When they were so (ms). */
  at: number
}

interface KeptContext {
  used: number
  size: number
  at: number
}

interface Store {
  limits: Record<string, KeptLimits>
  contexts: Record<string, KeptContext>
}

// Bumped on every write: what reads the kept limits follows them.
let version = $state(0)

function read(): Store {
  try {
    const s = JSON.parse(agentStore.getItem(KEY) ?? '{}') as Partial<Store>
    return { limits: s.limits ?? {}, contexts: s.contexts ?? {} }
  } catch {
    return { limits: {}, contexts: {} }
  }
}

function write(s: Store) {
  agentStore.setItem(KEY, JSON.stringify(s))
  version++
}

/** Antigravity has limits of their own for Gemini and for Claude/GPT models. */
function limitsKey(hostId: string, agent: AgentKind, model: string): string {
  const other = agent === 'antigravity' && /claude|sonnet|opus|haiku|gpt/i.test(model)
  return `${hostId}::${agent}${other ? ':claude' : ''}`
}

/** Keep the limits of `u`, if it has any newer than those kept. */
export function keepLimits(hostId: string, agent: AgentKind, model: string, u: UsageMetrics | null | undefined) {
  if (!u || (u.limit_5h_pct == null && u.limit_weekly_pct == null)) return
  const s = read()
  const key = limitsKey(hostId, agent, model)
  const at = Date.now() - (u.limits_age ?? 0) * 1000
  if (s.limits[key] && s.limits[key].at > at) return
  s.limits[key] = {
    h5: u.limit_5h_pct,
    h5Detail: u.limit_5h_detail,
    h5Reset: u.limit_5h_resets_at ?? null,
    week: u.limit_weekly_pct,
    weekDetail: u.limit_weekly_detail,
    weekReset: u.limit_weekly_resets_at ?? null,
    at,
  }
  write(s)
}

/** When the limits kept were so (ms); 0 when there are none. */
export function limitsAt(hostId: string, agent: AgentKind, model: string): number {
  void version
  return read().limits[limitsKey(hostId, agent, model)]?.at ?? 0
}

/** `base` (model and context) with the limits last known. */
export function withLimits(base: UsageMetrics | null, hostId: string, agent: AgentKind, model: string): UsageMetrics | null {
  void version
  const k = read().limits[limitsKey(hostId, agent, model)]
  if (!k) return base
  return {
    model: base?.model ?? null,
    context_pct: base?.context_pct ?? null,
    context_detail: base?.context_detail ?? null,
    limit_5h_pct: k.h5,
    limit_5h_detail: k.h5Detail,
    limit_5h_resets_at: k.h5Reset,
    limit_weekly_pct: k.week,
    limit_weekly_detail: k.weekDetail,
    limit_weekly_resets_at: k.weekReset,
    limits_at: k.at,
  }
}

/** One limit as it is at `now`: a window past its reset has started over, and the time left is
 *  counted from now, not from when it was asked. */
export function limitNow(pct: number | null, detail: string | null, resetsAt: number | null | undefined, now: number) {
  if (pct === null || !resetsAt) return { pct, detail }
  const left = resetsAt - now / 1000
  if (left <= 0) return { pct: 100, detail: '100%' }
  const mins = Math.ceil(left / 60)
  const [d, h, m] = [Math.floor(mins / 1440), Math.floor((mins % 1440) / 60), mins % 60]
  return { pct, detail: `${pct}% · ↻ ${d ? `${d}d ${h}h` : h ? `${h}h ${m}m` : `${m}m`}` }
}

export function keepContext(hostId: string, sessionId: string, used: number, size: number) {
  if (!sessionId || size <= 0) return
  const s = read()
  const key = `${hostId}::${sessionId}`
  if (s.contexts[key]?.used === used && s.contexts[key].size === size) return
  s.contexts[key] = { used, size, at: Date.now() }
  const old = Object.entries(s.contexts).sort((a, b) => b[1].at - a[1].at)
  s.contexts = Object.fromEntries(old.slice(0, MAX_CONTEXTS))
  write(s)
}

export function keptContext(hostId: string, sessionId: string): { used: number; size: number } {
  return read().contexts[`${hostId}::${sessionId}`] ?? { used: 0, size: 0 }
}
