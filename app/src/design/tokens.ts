// Turns tokens.json into CSS variables (--bg, --accent, --font-ui, ...) on <html>.
import tokens from './tokens.json'

export type Theme = 'dark' | 'light' | 'white'
/** Dark or light: what accents, the window's title bar and `color-scheme` go by. */
export const family = (theme: Theme): 'dark' | 'light' => (theme === 'dark' ? 'dark' : 'light')
export type Accent = keyof typeof tokens.accents

export const accents = Object.keys(tokens.accents) as Accent[]
export const hostColors = tokens['host-colors']

export function applyTheme(theme: Theme, accent: Accent) {
  const vars: Record<string, string> = {}
  for (const [k, v] of Object.entries(tokens.font)) vars[`--font-${k}`] = v
  for (const [k, v] of Object.entries(tokens.radius)) vars[`--radius-${k}`] = v
  for (const [k, v] of Object.entries(tokens.space)) vars[`--space-${k}`] = v
  for (const [k, v] of Object.entries(tokens.themes[theme])) vars[`--${k}`] = v
  vars['--font-sans'] = tokens.font.ui
  vars['--ok'] = tokens.themes[theme].success
  const a = tokens.accents[accent]
  vars['--accent'] = a[family(theme)]
  vars['--on-accent'] = theme === 'dark' ? a['on-dark'] : a['on-light']
  const root = document.documentElement
  for (const [k, v] of Object.entries(vars)) root.style.setProperty(k, v)
  root.dataset.theme = theme
  root.style.colorScheme = family(theme)
}

const rgb = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16))
const hex = (c: number[]) => '#' + c.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')
/** `a` moved `t` (0..1) of the way to `b`. */
const mix = (a: string, b: string, t: number) => hex(rgb(a).map((v, i) => v + (rgb(b)[i] - v) * t))
const luminance = (c: string) => rgb(c).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0) / 255
// WCAG 2 relative luminance and contrast ratio.
const linear = (v: number) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
const relative = (c: string) => rgb(c).reduce((s, v, i) => s + linear(v) * [0.2126, 0.7152, 0.0722][i], 0)
export function contrast(a: string, b: string) {
  const [x, y] = [relative(a), relative(b)].sort((p, q) => q - p)
  return (x + 0.05) / (y + 0.05)
}
/** `c`, moved towards black or white just enough to read on every one of `on` (WCAG `min`). */
function readable(c: string, on: string[], min: number, theme: Theme) {
  if (!/^#[0-9a-f]{6}$/i.test(c)) return c
  const to = theme === 'dark' ? '#ffffff' : '#000000'
  for (let t = 0; t < 1; t += 0.04) {
    const m = mix(c, to, t)
    if (on.every((b) => contrast(m, b) >= min)) return m
  }
  return to
}

/** A terminal scheme taken by the whole window (a session tab): surfaces and text are its
 *  background and foreground mixed, alerts its red, green, yellow and blue; the accent stays ours.
 *  Text and alerts are pulled towards black or white where the scheme is too soft to read (WCAG AA:
 *  4.5 for text and errors, 3 for secondary hints and the other alert colours). */
export function applyScheme(c: Record<string, string>, accent: Accent) {
  const bg = c.background
  const fg = c.foreground
  const theme: Theme = luminance(bg) < 0.5 ? 'dark' : 'light'
  applyTheme(theme, accent)
  const vars: Record<string, string> = {
    bg,
    sidebar: mix(bg, theme === 'dark' ? '#000000' : fg, theme === 'dark' ? 0.25 : 0.05),
    surface: mix(bg, fg, 0.04),
    'surface-2': mix(bg, fg, 0.07),
    elevated: mix(bg, fg, 0.1),
    border: mix(bg, fg, 0.14),
    'border-strong': mix(bg, fg, 0.24),
    text: fg,
    'text-2': mix(fg, bg, 0.28),
    'text-3': mix(fg, bg, 0.45),
    danger: c.red,
    success: c.green,
    warning: c.yellow,
    info: c.blue,
  }
  const on = [vars.bg, vars.sidebar, vars.surface, vars['surface-2']]
  for (const [k, min] of [['text', 4.5], ['text-2', 4.5], ['text-3', 3], ['danger', 4.5], ['success', 3], ['warning', 3], ['info', 3]] as const)
    if (vars[k]) vars[k] = readable(vars[k], on, min, theme)
  const root = document.documentElement
  for (const [k, v] of Object.entries(vars)) if (v) root.style.setProperty(`--${k}`, v)
}

/** xterm.js theme for the current app theme and accent. */
export function terminalTheme(theme: Theme, accent: Accent) {
  const t = { ...tokens.terminal[theme] } as Record<string, string>
  t.cursor = tokens.accents[accent][family(theme)]
  t.cursorAccent = t.background
  return t
}
