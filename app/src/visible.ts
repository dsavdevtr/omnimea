// What repeats runs only while the window is in sight: on a phone in a pocket, or minimized, the
// same questions to the hosts and redraws were asked for nobody.

const inSight = () => document.visibilityState !== 'hidden'

/** `setInterval` for what is only shown: skipped out of sight, made up for when back. Returns its stop. */
export function whileVisible(f: () => void, ms: number): () => void {
  let timer: ReturnType<typeof setInterval> | undefined
  let last = Date.now()
  const run = () => {
    last = Date.now()
    f()
  }
  const follow = () => {
    clearInterval(timer)
    timer = undefined
    if (!inSight()) return
    if (Date.now() - last >= ms) run()
    timer = setInterval(run, ms)
  }
  follow()
  document.addEventListener('visibilitychange', follow)
  return () => {
    clearInterval(timer)
    document.removeEventListener('visibilitychange', follow)
  }
}
