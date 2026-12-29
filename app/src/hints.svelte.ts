// Terminal hints: a grey suggestion after the cursor from this host's history, the snippets and
// common commands (Right arrow takes it, as in fish) and a list on Ctrl+Space (phones: the hints
// key): when the last word is a path, the files there (read over SFTP), otherwise commands.
//
// The line being typed is followed only while it is plain text: after arrows, Tab or Ctrl+R the
// shell edits it in ways not seen here, so hints wait for the next Enter. A command is kept in
// the history only if the terminal echoed it: password prompts do not echo, so passwords stay out.
import { ui } from './state.svelte'
import type { IDecoration, Terminal } from '@xterm/xterm'
import { api, windows, type EntryView } from './api'
import { commands, powerShellCommands } from './commands'

export interface Hints {
  host: string
  /** What is typed on the current line; null when the shell may have changed it. */
  line: string | null
  history: string[]
  /** From the shell's own history file (shellhistory.ts), oldest first; before `history`. */
  shell: string[]
  ghost?: IDecoration
  ghostText: string
  /** The shell's directory when it reports it (OSC 7); else paths are taken from home. */
  cwd?: string
  /** Lists a directory on the host and gives its home (the session's SFTP connection). */
  files?: { list: (dir: string) => Promise<EntryView[]>; home: () => string | undefined }
}

/** A command replaces the line; a path completes the word being typed. */
export interface Item {
  label: string
  insert: string
  replace: boolean
}

/** The open list (Ctrl+Space), for one terminal tab at a time. */
export const menu = $state({ key: 0, items: [] as Item[], sel: 0 })
/** Bumped when a command is kept in a host's history (the history panel reads it again). */
export const historyKept = $state({ n: 0 })

let snippetCommands: string[] = []

export function newHints(host: string): Hints {
  const h: Hints = { host, line: '', history: [], shell: [], ghostText: '' }
  api.history(host).then((x) => (h.history = x)).catch(() => {})
  // Only plain one-line snippets are offered here: {{variables}} need their form, and dangerous
  // or multi-line ones their confirmation (the palette); a line break would run the line.
  api
    .snippets()
    .then((s) => (snippetCommands = s.filter((x) => !x.dangerous && !/[{]{2}|[\r\n]/.test(x.command)).map((x) => x.command)))
    .catch(() => {})
  return h
}

/** Follow what is typed; on Enter, keep the command if the terminal shows it. */
export function track(h: Hints, term: Terminal, data: string) {
  // A paste the program asked to have bracketed: its text, without the brackets.
  data = data.replace(/\x1b\[20[01]~/g, '')
  // The terminal's answers to the program (device attributes, cursor position, focus) are not typing.
  if (!data || /^(?:\x1b\[[?>]?[\d;]*[cRn]|\x1b\[[IO])+$/.test(data)) return
  if (data === '\r') {
    const line = h.line?.trim()
    if (line && echoed(term, h.line!)) {
      h.history = [...h.history.filter((c) => c !== line), line]
      api.addHistory(h.host, h.line!).then(() => historyKept.n++).catch(() => {})
    }
    h.line = ''
  } else if (data === '\x7f') {
    if (h.line !== null) h.line = h.line.slice(0, -1)
  } else if (data === '\x03' || data === '\x15' || (data === '\x1b' && windows && h.host === 'local')) {
    // (PowerShell's Escape clears the line.)
    h.line = ''
  } else if (/^[^\x00-\x1f\x7f]+$/.test(data)) {
    if (h.line !== null) h.line += data
  } else {
    h.line = null
  }
  clearGhost(h)
}

function echoed(term: Terminal, line: string) {
  const b = term.buffer.active
  // A long command wraps: its rows from the first one.
  let y = b.baseY + b.cursorY
  let row = b.getLine(y)?.translateToString(true) ?? ''
  while (y > 0 && b.getLine(y)?.isWrapped) row = (b.getLine(--y)?.translateToString(false) ?? '') + row
  return row.trimEnd().endsWith(line.trimEnd())
}

// The local terminal on Windows is PowerShell; elsewhere a Unix shell.
const common = (h: Hints) => (windows && h.host === 'local' ? powerShellCommands : commands)

function suggestion(h: Hints): string {
  if (!ui.hints) return ''
  const line = h.line
  if (!line || line.length < 2) return ''
  const longer = (c: string) => c.startsWith(line) && c.length > line.length
  const found = [...h.shell, ...h.history].reverse().find(longer) ?? snippetCommands.find(longer) ?? common(h).find(longer)
  return found ? found.slice(line.length) : ''
}

function clearGhost(h: Hints) {
  h.ghost?.dispose()
  h.ghost = undefined
  h.ghostText = ''
}

/** Called when the cursor moves (the echo has arrived): draw the grey rest of the suggestion. */
export function renderGhost(h: Hints, term: Terminal) {
  clearGhost(h)
  const rest = suggestion(h)
  const b = term.buffer.active
  if (!rest || b.cursorX >= term.cols - 1) return
  const marker = term.registerMarker(0)
  const deco = term.registerDecoration({ marker, x: b.cursorX, width: Math.min(rest.length, term.cols - b.cursorX) })
  if (!deco) return marker.dispose()
  deco.onRender((el) => {
    el.textContent = rest
    el.classList.add('ghost')
    el.style.fontSize = `${term.options.fontSize}px`
  })
  deco.onDispose(() => marker.dispose())
  h.ghost = deco
  h.ghostText = rest
}

/**
 * Keys the hints take before xterm does; false means handled. `type` sends text to the session.
 */
export function onKey(h: Hints, key: number, e: KeyboardEvent, type: (text: string) => void): boolean {
  // A key taken here is taken whole: xterm also acts on keypress (Enter would run the line,
  // Ctrl+Space would send NUL).
  if (e.type !== 'keydown') {
    if (e.key !== taken) return true
    if (e.type === 'keyup') taken = ''
    return false
  }
  taken = ''
  const handled = handle(h, key, e, type)
  if (handled) taken = e.key
  return !handled
}

let taken = ''

function handle(h: Hints, key: number, e: KeyboardEvent, type: (text: string) => void): boolean {
  if (menu.key === key && menu.items.length) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      menu.sel = (menu.sel + (e.key === 'ArrowDown' ? 1 : menu.items.length - 1)) % menu.items.length
      return true
    }
    if (e.key === 'Enter' || e.key === 'Tab') {
      pick(h, menu.items[menu.sel], type)
      return true
    }
    if (e.key === 'Escape') {
      closeMenu()
      return true
    }
    closeMenu()
  }
  if (e.key === 'ArrowRight' && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && acceptGhost(h, type)) return true
  if (e.ctrlKey && e.code === 'Space') {
    openList(h, key)
    return true
  }
  return false
}

/** Type the grey suggestion; false when there is none. */
export function acceptGhost(h: Hints, type: (text: string) => void): boolean {
  const rest = h.ghostText
  if (!rest) return false
  clearGhost(h)
  type(rest)
  if (h.line !== null) h.line += rest
  return true
}

/** The list for what is typed: files for a path, else commands (history first, then snippets, then common ones). */
export function openList(h: Hints, key: number) {
  const word = (h.line ?? '').split(/\s/).pop() ?? ''
  if (h.files && /^(~|\.{1,2})?\//.test(word)) return void paths(h, key, word)
  const q = (h.line ?? '').trim().toLowerCase()
  const all = [...[...h.shell, ...h.history].reverse(), ...snippetCommands, ...common(h)]
  const starts = all.filter((c) => c.toLowerCase().startsWith(q))
  const within = all.filter((c) => c.toLowerCase().includes(q))
  open(key, [...new Set([...starts, ...within])].slice(0, 8).map((c) => ({ label: c, insert: c, replace: true })))
}

function open(key: number, items: Item[]) {
  menu.items = items
  menu.sel = 0
  menu.key = items.length ? key : 0
}

/** The files in the directory of a path being typed (`/etc/ng`, `~/lo`, `./sc`), over SFTP. */
async function paths(h: Hints, key: number, word: string) {
  const slash = word.lastIndexOf('/')
  const [dir, prefix] = [word.slice(0, slash + 1), word.slice(slash + 1)]
  const home = h.files!.home()
  const base = dir.startsWith('~') ? (home ?? '') + dir.slice(1) : dir.startsWith('/') ? dir : `${h.cwd ?? home ?? ''}/${dir}`
  try {
    const entries = await h.files!.list(base.replace(/\/+$/, '') || '/')
    open(
      key,
      entries
        .filter((e) => e.name.startsWith(prefix) && (prefix.startsWith('.') || !e.name.startsWith('.')))
        .slice(0, 12)
        .map((e) => ({ label: e.name + (e.kind === 'dir' ? '/' : ''), insert: e.name.slice(prefix.length) + (e.kind === 'dir' ? '/' : ''), replace: false })),
    )
  } catch {
    closeMenu()
  }
}

/** A command replaces what is typed (when the line is known; else it is inserted); a path completes it. */
export function pick(h: Hints, item: Item, type: (text: string) => void) {
  closeMenu()
  clearGhost(h)
  if (item.replace) {
    type('\x7f'.repeat(h.line?.length ?? 0) + item.insert)
    h.line = item.insert
  } else {
    type(item.insert)
    if (h.line !== null) h.line += item.insert
  }
}

/** OSC 7 (`file://host/path`): the shell says where it is. */
export function setCwd(h: Hints, data: string) {
  try {
    h.cwd = decodeURIComponent(new URL(data).pathname)
  } catch {
    // Not a file URL: keep what was known.
  }
  return true
}

export function closeMenu() {
  menu.key = 0
  menu.items = []
}
