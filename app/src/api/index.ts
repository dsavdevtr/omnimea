// Inside the Tauri window the real core answers; in a browser (preview, tests) the mock does.
import { ui } from '../state.svelte'
import { mockBackend } from './mock'
import { tauriBackend } from './tauri'
import type { ApiError, Backend } from './types'

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
// shortcut: phones have no file dialog that gives a path (Android hands out content:// links), so
// their vaults live in the app's folder and come from WebDAV; a document-provider transport would
// let them use a file from another app.
const ua = typeof navigator !== 'undefined' ? navigator.userAgent : ''
// An iPad's WebView calls itself a Mac; only its touch screen tells them apart.
const ipad = /iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)
export const ios = /iPhone/.test(ua) || ipad
export const mobile = ios || /Android/i.test(ua)
export const windows = typeof navigator !== 'undefined' && /Win/i.test(navigator.platform || navigator.userAgent)
/** Shortcut keys are shown as ⌘ on Apple computers, Ctrl elsewhere. */
export const mac = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform || navigator.userAgent) && !mobile
export type * from './types'

export const errorText = (e: unknown): string => (e as ApiError | Error | undefined)?.message ?? String(e)
export const errorCode = (e: unknown): ApiError['code'] | undefined => (e as ApiError | undefined)?.code

// Calls that change records: the sidebar recounts after them (ui.changes).
const changing = /^(save|delete|generate|import|create|recover|copyId|moveHost|duplicateHost|setHostTheme)/

// Any call that finds the vault locked sends the window to the open screen.
const backend = inTauri ? tauriBackend : mockBackend
export const api = Object.fromEntries(
  Object.entries(backend).map(([name, call]) => [
    name,
    async (...args: unknown[]) => {
      try {
        const result = await call(...args)
        if (changing.test(name)) ui.changes++
        return result
      } catch (e) {
        if (errorCode(e) === 'locked') ui.screen = 'unlock'
        throw e
      }
    },
  ]),
) as unknown as Backend
