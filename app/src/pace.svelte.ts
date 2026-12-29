// The window in front, beside another one, or out of sight: told to the core (`sb_core::pace`),
// which then sends less often, and to the styles (`data-away`), which stop their animations.
import { api, mobile } from './api'

/** Not in front: nothing needs to move. */
export const away = $state({ now: false })

export function followPace(): () => void {
  let told = ''
  const tell = () => {
    // On a phone the focus goes to the keyboard and system dialogs: only out of sight counts.
    const pace = document.visibilityState === 'hidden' ? 'hidden' : mobile || document.hasFocus() ? 'active' : 'aside'
    if (pace === told) return
    told = pace
    away.now = pace !== 'active'
    document.documentElement.toggleAttribute('data-away', away.now)
    api.setPace(pace).catch(() => {})
  }
  tell()
  document.addEventListener('visibilitychange', tell)
  addEventListener('focus', tell)
  addEventListener('blur', tell)
  return () => {
    document.removeEventListener('visibilitychange', tell)
    removeEventListener('focus', tell)
    removeEventListener('blur', tell)
  }
}
