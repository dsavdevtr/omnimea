// The right button (and a long press on a phone) everywhere: what a component offers itself
// (tabs, hosts, files, the terminal), else what fits under the pointer — a link, the selected
// text, a message, a code block — and else nothing: the webview's own menu (Back, Reload, Print)
// had nothing to do here. Fields keep the system's edit menu.
import { ClipboardCopy, Copy, ExternalLink, Link } from '@lucide/svelte'
import { api, mobile } from './api'
import type { MenuItem } from './components/ContextMenu.svelte'
import { t } from './i18n'

export const ctx = $state<{ menu: { x: number; y: number; items: MenuItem[] } | null; hint: string }>({ menu: null, hint: '' })

const copy = (text: string) => void api.writeClipboard(text).catch(() => {})

/** What the pointer is over offers: a link (`data-href`), the selection, a message (`data-copy`), code. */
export function menuFor(target: Element): MenuItem[] {
  const items: MenuItem[] = []
  const link = target.closest<HTMLElement>('[data-href]')
  if (link) {
    items.push({ label: t('ctx.open'), icon: ExternalLink, run: () => link.click() })
    items.push({ label: t(link.dataset.href!.startsWith('http') ? 'ctx.copyLink' : 'ctx.copyPath'), icon: Link, run: () => copy(link.dataset.href!) })
  }
  const selected = getSelection()?.toString() ?? ''
  if (selected.trim()) items.push({ label: t('ctx.copy'), icon: Copy, keys: 'Ctrl+C', run: () => copy(selected) })
  const code = target.closest('pre')
  if (code && !selected.trim()) items.push({ label: t('ctx.copyCode'), icon: Copy, run: () => copy((code as HTMLElement).innerText) })
  const message = target.closest<HTMLElement>('[data-copy]')
  if (message && !(link && mobile)) items.push({ label: t('ctx.copyMessage'), icon: ClipboardCopy, run: () => copy(message.dataset.copy!) })
  return items
}

/** Fields and the terminal keep their own: the system's edit menu, the terminal's menu and selection. */
const own = (el: Element) => !!el.closest('input, textarea, [contenteditable=""], [contenteditable="true"], .cm-editor, .term')

/** Text to read (a message, a file's): a finger's long press on it is the system's, which selects a
 *  word and offers its own Copy (a part of a message could not be copied).
 *  Links and files in it keep our menu. */
const readable = (el: Element) => !el.closest('[data-href]') && !!el.closest('[data-copy], [data-select], .md')

/** When a finger was last on the screen: Android's `contextmenu` does not say it is a finger's. */
let touched = 0

/** The word the system selected under a long press answered by a menu of ours: only its handles
 *  would show, over the menu. The terminal's whole text has a menu for what is selected. */
function dropWord() {
  const s = getSelection()
  const at = s?.anchorNode
  if (mobile && at && !(at instanceof Element ? at : at.parentElement)?.closest('.tv-body')) s!.removeAllRanges()
}

/** The window's `contextmenu`, after the components': theirs stays; else ours or none. */
export function onContextMenu(e: MouseEvent) {
  // The system's own long-press menu during a press: that one counts, ours does not follow.
  if (e.isTrusted && press) press.fired = true
  const el = e.target instanceof Element ? e.target : null
  if (!el || own(el)) return
  // A computer's touch screen has the word selected by now, and gets our menu with its Copy.
  const finger = !e.isTrusted || Date.now() - touched < 3000
  if (!e.defaultPrevented && mobile && e.isTrusted && finger && readable(el)) return
  if (finger) dropWord()
  if (e.defaultPrevented) return
  e.preventDefault()
  const items = menuFor(el)
  ctx.menu = items.length ? { x: e.clientX, y: e.clientY, items } : null
}

// A long press on a touch screen is a right click: the element gets `contextmenu` at the finger,
// unless the system sent its own meanwhile; the tap that ends the press does nothing else.
const HOLD_MS = 550
/** Until when a system `contextmenu` is the late one of a press already answered here. */
let answered = 0

/** Before anyone's: a phone whose own long press is longer than ours sends its `contextmenu` when
 *  our menu is up, onto the menu's backdrop, which closed it in the same moment (the screen only blinked dark). */
export function onContextMenuCapture(e: Event) {
  if (!e.isTrusted || Date.now() > answered) return
  e.preventDefault()
  dropWord()
  e.stopImmediatePropagation()
}
let press: { x: number; y: number; target: Element; timer: number; fired: boolean } | null = null
/** A press that opened a menu: the click its release may make on the pressed element is not a
 *  tap (a tap on the menu that opened is). */
let swallow: { target: Element; until: number } | null = null

export function onTouchStart(e: TouchEvent) {
  touched = Date.now()
  answered = 0
  if (e.touches.length !== 1 || !(e.target instanceof Element) || own(e.target) || readable(e.target)) return void cancelPress()
  const t0 = e.touches[0]
  cancelPress()
  const p = { x: t0.clientX, y: t0.clientY, target: e.target, timer: 0, fired: false }
  p.timer = window.setTimeout(() => {
    if (press !== p || p.fired) return
    p.fired = true
    answered = Infinity
    const ev = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: p.x, clientY: p.y, button: 2 })
    p.target.dispatchEvent(ev)
    if (ev.defaultPrevented) navigator.vibrate?.(15)
  }, HOLD_MS)
  press = p
}

export function onTouchMove(e: TouchEvent) {
  if (!press) return
  const t0 = e.touches[0]
  if (!t0 || Math.hypot(t0.clientX - press.x, t0.clientY - press.y) > 10) cancelPress()
}

export function onTouchEnd(e: TouchEvent) {
  if (answered === Infinity) answered = Date.now() + 500
  if (press?.fired) {
    e.preventDefault()
    swallow = { target: press.target, until: Date.now() + 400 }
  }
  cancelPress()
}

export function onClickCapture(e: MouseEvent) {
  const s = swallow
  swallow = null
  if (!s || Date.now() > s.until || !(e.target instanceof Node) || !(s.target.contains(e.target) || e.target.contains(s.target))) return
  e.preventDefault()
  e.stopPropagation()
}

function cancelPress() {
  if (press) clearTimeout(press.timer)
  press = null
}

/** The address under the pointer, shown at the bottom of the window as in a browser (a system
 *  tooltip goes when a key is pressed, so a screenshot could not catch it). */
export function onPointerOver(e: PointerEvent) {
  if (e.pointerType === 'touch') return
  const el = e.target instanceof Element ? e.target.closest<HTMLElement>('[data-href]') : null
  ctx.hint = el?.dataset.href ?? ''
}
