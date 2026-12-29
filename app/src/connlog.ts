// The connection log in words (ConnLog.svelte) and the step a connection is at (under «Connecting…»).
import { api } from './api'
import type { ConnStep } from './api/types'
import { t } from './i18n'

export function stepText(s: ConnStep): string {
  try {
    return t(`connlog.${s.step}` as Parameters<typeof t>[0], { d: s.detail })
  } catch {
    // A step this version has no words for: as the core named it.
    return `${s.step} ${s.detail}`.trim()
  }
}

/** While a connection to `hostId` is made, the step it is at (`set`), every 300 ms; returns the
 *  stop, which clears it. */
export function watchSteps(hostId: string, set: (text: string | undefined) => void): () => void {
  const since = Date.now() - 50
  let stopped = false
  const tick = async () => {
    if (document.visibilityState === 'hidden') return
    const log = await api.connectionLog(hostId).catch(() => [] as ConnStep[])
    const last = log.filter((s) => s.at >= since).at(-1)
    if (!stopped && last) set(stepText(last))
  }
  const id = setInterval(tick, 300)
  void tick()
  return () => {
    stopped = true
    clearInterval(id)
    set(undefined)
  }
}
