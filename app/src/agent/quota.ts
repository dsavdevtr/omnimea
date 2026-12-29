// An agent out of its quota (plan or free limit): what its screen says about when the limit comes
// back, and how to go on under another account or profile. Gemini CLI and OpenCode have no local
// source of their limits (unlike Codex's `rate_limits`), so their own error text is all there is.

export interface Quota {
  /** When the limit comes back, as the agent put it ("13h 11m", "3pm (Europe/Moscow)", a time). */
  reset?: string
}

/** How to switch account in an agent: `inTui` commands go into the agent's own prompt, the others
 *  into a shell (the agent stopped first). */
export interface AccountSwitch {
  cmd: string
  inTui: boolean
}

// Only the screen's last lines: an answer that talks about limits is further up (and an Error state
// is asked for by the callers too).
const TAIL = 14

const EXHAUSTED = [
  /free (?:usage|limit) (?:exceeded|reached)/i,
  /usage limit reached/i,
  // «your limit», «your usage limit», «your 5-hour limit», «your weekly Opus limit» (Claude, 2026-12-14).
  /(?:you['’]ve|you have) (?:hit|reached) your (?:[\w-]+ ){0,2}limit/i,
  /\b(?:5-hour|weekly|session|daily|monthly) limit reached/i,
  /quota (?:exceeded|exhausted)/i,
  /exhausted your (?:daily |capacity |)quota/i,
  /\bRESOURCE_EXHAUSTED\b/,
  /usage limit (?:exceeded|for all)/i,
  /out of (?:credits|quota)/i,
  /insufficient (?:credits|balance|quota)/i,
]

const RESET: Array<[RegExp, (m: RegExpMatchArray) => string]> = [
  // OpenCode: "[retrying in 13h 11m attempt #1"
  [/retrying in ((?:\d+\s*[dhms]\s*){1,3})/i, (m) => m[1].trim()],
  // Codex: "Try again in 2 days 3 hours." / "try again at 3:15 PM."
  [/try again (?:in|at) ([^.\n\]]{1,40})/i, (m) => m[1].trim()],
  // Claude: "· resets 3pm (Europe/Moscow)" / "resets at 3:00 PM" / "resets in 2h"
  [/\bresets? (?:at |in |on )?((?:[0-9]|(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]* \d)[^\n·|\]]{0,40})/i, (m) => m[1].trim()],
  // Gemini: "Please retry in 41.3s" / "quota will reset after 1h"
  [/(?:retry in|reset after) (\d[\d.]*\s*(?:ms|s|m|h|d|sec|min|hours?|minutes?|seconds?))/i, (m) => m[1].trim()],
  // Old Claude: "Claude AI usage limit reached|1764000000"
  [/limit reached\|(\d{10})\b/i, (m) => new Date(Number(m[1]) * 1000).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' })],
]

/** The quota the screen (or a state reason) says is gone, with its reset time if given; null when it
 *  says nothing of the kind. */
export function quotaInfo(text: string): Quota | null {
  const lines = text
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean)
    .slice(-TAIL)
  const tail = lines.join('\n')
  if (!EXHAUSTED.some((re) => re.test(tail))) return null
  for (const [re, pick] of RESET) {
    const m = tail.match(re)
    if (m) return { reset: pick(m).replace(/[\s,;:]+$/, '') }
  }
  return {}
}

/** How to sign in to another account (or profile) in `agent`; undefined when it has no known way. */
export function accountSwitch(agent: string | undefined): AccountSwitch | undefined {
  switch (agent) {
    case 'claude':
      return { cmd: '/login', inTui: true }
    case 'gemini':
      return { cmd: '/auth', inTui: true }
    case 'codex':
      return { cmd: 'codex logout && codex login', inTui: false }
    case 'opencode':
      return { cmd: 'opencode auth login', inTui: false }
    default:
      return undefined
  }
}

const UNIT: Record<string, number> = { d: 86_400_000, h: 3_600_000, m: 60_000, s: 1000 }
const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec']

/** `tz`'s wall clock at `ms`, as if it were UTC (an invalid zone: this device's). */
function wall(ms: number, tz?: string): number {
  if (!tz) {
    const d = new Date(ms)
    return Date.UTC(d.getFullYear(), d.getMonth(), d.getDate(), d.getHours(), d.getMinutes(), d.getSeconds())
  }
  const f = new Intl.DateTimeFormat('en-US', { timeZone: tz, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric' })
  const p = Object.fromEntries(f.formatToParts(ms).map((x) => [x.type, Number(x.value)]))
  return Date.UTC(p.year, p.month - 1, p.day, p.hour % 24, p.minute, p.second)
}

/** The moment `tz` (or this device) shows `wallMs` (a wall clock written as UTC). */
function fromWall(wallMs: number, tz?: string): number {
  let t = wallMs - (wall(wallMs, tz) - wallMs)
  t = wallMs - (wall(t, tz) - t)
  return t
}

/** When a limit comes back, from what the agent said (`Quota.reset`): «13h 11m», «2 days 3 hours»,
 *  «41.3s», «3pm (Europe/Moscow)», «1:50pm», «3:15 PM», «Dec 14, 3pm». A time without a date is the
 *  next such time; one without a zone is this device's. Null when it cannot be told. */
export function resetAt(reset: string | undefined, now = Date.now()): number | null {
  if (!reset) return null
  const text = reset.trim()
  const clock = text.match(/\b(\d{1,2}):(\d{2})\s*(am|pm)?\b|\b(\d{1,2})\s*(am|pm)\b/i)
  if (clock) {
    let h = Number(clock[1] ?? clock[4])
    const min = Number(clock[2] ?? 0)
    const ampm = (clock[3] ?? clock[5])?.toLowerCase()
    if (ampm === 'pm' && h < 12) h += 12
    if (ampm === 'am' && h === 12) h = 0
    if (h > 23 || min > 59) return null
    let tz = text.match(/\(([A-Za-z]+(?:\/[A-Za-z0-9_+-]+)+|UTC|GMT)\)/)?.[1]
    try {
      if (tz) new Intl.DateTimeFormat('en-US', { timeZone: tz })
    } catch {
      tz = undefined
    }
    const today = new Date(wall(now, tz))
    const md = text.match(/\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+(\d{1,2})\b/i)
    if (md) {
      const mo = MONTHS.indexOf(md[1].toLowerCase())
      let at = fromWall(Date.UTC(today.getUTCFullYear(), mo, Number(md[2]), h, min), tz)
      // «Jan 2» said in December is next year's.
      if (at < now - 86_400_000) at = fromWall(Date.UTC(today.getUTCFullYear() + 1, mo, Number(md[2]), h, min), tz)
      return at
    }
    for (let add = 0; add < 2; add++) {
      const at = fromWall(Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate() + add, h, min), tz)
      if (at > now) return at
    }
    return null
  }
  let total = 0
  for (const m of text.matchAll(/(\d+(?:\.\d+)?)\s*(days?|d|hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)\b/gi)) {
    total += Number(m[1]) * UNIT[m[2][0].toLowerCase()]
  }
  return total > 0 ? now + total : null
}
