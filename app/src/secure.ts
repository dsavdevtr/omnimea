// Secrets on screen (the 24 words): on Android the window is kept out of screenshots, screen
// recordings and the app switcher while any of them is shown. Holds nest: the last release clears.
import { api } from './api'

let holds = 0

export function holdSecureScreen(): () => void {
  if (holds++ === 0) void api.secureScreen(true).catch(() => {})
  let released = false
  return () => {
    if (released) return
    released = true
    if (--holds === 0) void api.secureScreen(false).catch(() => {})
  }
}
