// How the last connection to each host went, on this device (host id and time only): the host
// cards show it. Kept in the window's storage; nothing secret in it.
const KEY = 'shellbridge.seen'

function load(): Record<string, { ok: boolean; at: number }> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '{}')
    return v && typeof v === 'object' ? v : {}
  } catch {
    return {}
  }
}

export const seen = $state(load())

export function markSeen(host: string, ok: boolean) {
  seen[host] = { ok, at: Date.now() }
  try {
    localStorage.setItem(KEY, JSON.stringify(seen))
  } catch {
    // No storage: shown until the window closes.
  }
}
