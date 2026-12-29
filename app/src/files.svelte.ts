// File panes: a session's server beside its terminal (keyed by the session tab), the two sides of
// the Files tab (this computer or a host, negative keys, kept while the app is unlocked); the
// transfer queue and the editor's open files.
import { api, errorCode, errorText, mobile, type EntryView, type HostView } from './api'
import { confirm } from './confirm.svelte'
import { t } from './i18n'
import { ui } from './state.svelte'
import { shown } from './textfile'
import { trusting } from './trust.svelte'

export interface Pane {
  path: string
  entries: EntryView[]
  error: string
  busy: boolean
  selected: string
  /** A server's pane; none: this computer. */
  host?: HostView
  conn?: number
  /** The login's home directory. */
  home?: string
  /** Nothing chosen yet (a phone's second side): «choose a server» instead of the phone again. */
  choose?: boolean
  /** Files and folders chosen to copy together: Ctrl+click, Shift+click for
   *  a range, or the menu's «Select several»; they go with the folder. */
  marked?: string[]
  /** Chosen from the menu or by touch: each tap ticks (checkboxes shown). Else a plain click
   *  chooses one again, as in a desktop's file manager. */
  picking?: boolean
}

export interface Transfer {
  id: number
  /** Where it writes (pane key, path): two transfers into one file would share its .part. */
  target: string
  label: string
  /** Said once it is done: what a folder copy left out. */
  note?: string
  /** The paths left out, on hover. */
  noteDetail?: string
  done: number
  total: number
  state: 'running' | 'done' | 'failed' | 'cancelled'
  error: string
}

export interface EditorFile {
  key: number // the file pane
  host: string
  hostId: string
  path: string
  content: string
  saved: string
  /** The file's line ending (the most common one in a mixed file), kept on save; converting is an explicit edit. */
  eol: '\n' | '\r\n'
  /** The file starts with a byte order mark: not shown, written back. */
  bom: boolean
  /** As it was read, and so written. */
  encoding: string
  /** A line to show once the editor has it (from a search). */
  goto?: number
  hash: string
  error: string
  conflict: boolean
  needSudo: boolean
  busy: boolean
}

export const panes = $state<Record<number, Pane>>({})
/** The Files tab: its left and right panes (keys into `panes`); empty until first shown. */
export const workspace = $state({ sides: [] as number[], stacked: false })
export const transfers = $state<Transfer[]>([])
export const editors = $state({ files: [] as EditorFile[], active: -1 })
/** A file that is not UTF-8 (or to reopen): the editor asks which encoding it is in. */
export const askEncoding = $state({ file: null as null | { key: number; path: string; current?: string } })

// Remote paths are POSIX; local ones may be Windows paths, where Rust takes '/' as well.
// Windows: above a drive's root ("C:\\") is "/", the list of drives.
export function join(dir: string, name: string) {
  if (dir === '/' && /^[A-Za-z]:\\$/.test(name)) return name
  if (/[\\/]$/.test(dir)) return dir + name
  // A Windows folder ("C:\Users") goes on with "\": some of the system's dialogs refuse mixed ones.
  return `${dir}${/^[A-Za-z]:\\/.test(dir) ? '\\' : '/'}${name}`
}
export function parent(p: string) {
  if (/^[A-Za-z]:[\\/]?$/.test(p)) return '/'
  const up = p.replace(/[\\/][^\\/]*[\\/]?$/, '')
  return /^[A-Za-z]:$/.test(up) ? `${up}\\` : up || '/'
}
export const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p

const blank = (host?: HostView): Pane => ({ host, path: '', entries: [], error: '', busy: true, selected: '' })
let lastKey = 0
const opening = new Map<number, Promise<Pane>>()

/** A server's file connection in pane `key`, opened in the login's home directory the first time. */
export function remoteFor(key: number, host: HostView): Promise<Pane> {
  const r = panes[key]
  if (r?.conn !== undefined) return Promise.resolve(r)
  if (!opening.has(key)) {
    const p = (async () => {
      panes[key] = blank(host)
      const r = panes[key]
      try {
        const { id, home } = await trusting((accept) => api.openFiles(host.id, accept))
        // The pane closed while this connection was opening: end it instead of leaving it open.
        if (panes[key] !== r) {
          api.closeFiles(id).catch(() => {})
          return r
        }
        r.conn = id
        r.home = home
        await cd(key, home)
      } catch (e) {
        r.error = errorText(e)
        r.busy = false
      } finally {
        opening.delete(key)
      }
      return r
    })()
    opening.set(key, p)
  }
  return opening.get(key)!
}

/** Pane `key` shows `path` (this computer: its home when not given). */
export async function cd(key: number, path?: string) {
  const p = panes[key]
  if (!p || (p.host && (p.conn === undefined || path === undefined))) return
  p.busy = true
  try {
    if (p.host) p.entries = await api.listFiles(p.conn!, path!)
    else ({ path, entries: p.entries } = await api.listLocal(path))
    if (p.path !== path) {
      p.selected = ''
      unmark(key)
    }
    // Chosen ones gone from the folder are no longer chosen.
    if (p.marked?.length) setMarks(key, p.marked.filter((n) => p.entries.some((e) => e.name === n && copyable(e))))
    p.path = path!
    p.error = ''
  } catch (e) {
    p.error = errorText(e)
  } finally {
    p.busy = false
  }
}

/** The pane again: its folder re-read, or a failed connection tried once more. */
export function refresh(key: number) {
  const p = panes[key]
  if (p?.host && p.conn === undefined) return key < 0 && !opening.has(key) ? remoteFor(key, p.host) : undefined
  return cd(key, p?.path || undefined)
}

function localPane() {
  const key = --lastKey
  panes[key] = blank()
  cd(key)
  return key
}

/** A side with nothing in it yet: it asks for a server. */
function choicePane() {
  const key = --lastKey
  panes[key] = { ...blank(), busy: false, choose: true }
  return key
}

/** The Files tab's two sides, on this computer until chosen otherwise. A phone's second side asks
 *  for a server: the phone twice was two storage requests and nothing to copy between. */
export function setupWorkspace() {
  if (!workspace.sides.length) workspace.sides = [localPane(), mobile ? choicePane() : localPane()]
}

/**
 * Side `i` of the Files tab shows this computer (null), a host (a new connection of its own) or a
 * session's server pane (its key). The pane it showed closes, unsaved edits after asking.
 */
export async function setSide(i: number, source: HostView | number | null) {
  setupWorkspace()
  const old = workspace.sides[i]
  // A session's pane shows on one side at a time.
  if (old === source || (typeof source === 'number' && workspace.sides.includes(source))) return
  const u = old < 0 ? unsaved(old) : []
  if (u.length && !(await confirm(t('tabs.unsavedTitle'), t('lock.unsaved', { files: u.join(', ') }), t('tabs.closeAnyway')))) return
  let key: number
  if (source === null) key = localPane()
  else if (typeof source === 'number') key = source
  else remoteFor((key = --lastKey), source)
  workspace.sides[i] = key
  if (old < 0) dropPane(old)
}

/** The Files tab with `host` on its right side. */
export function openInFiles(source: HostView | number) {
  setSide(1, source)
  ui.screen = 'files'
}

/** Files and folders are copied; links and special files are not. */
export const copyable = (e: EntryView) => e.kind === 'file' || e.kind === 'dir'

/** Copy one file or folder into the other pane's folder (this computer and a server, or two servers). */
export function copy(from: number, to: number, name: string) {
  const src = panes[from]
  if (src) return copyPath(from, join(src.path, name), to)
}

/** The chosen ones of pane `key`; none left ends picking by taps. */
export function setMarks(key: number, names: string[]) {
  const p = panes[key]
  if (!p) return
  p.marked = names
  if (!names.length) p.picking = false
}
export const unmark = (key: number) => setMarks(key, [])

/** Chooses a file or folder of pane `key` (or takes it off); `picking`: from the menu or a tap. */
export function toggleMark(key: number, name: string, picking = false) {
  const p = panes[key]
  if (!p || !p.entries.some((e) => e.name === name && copyable(e))) return
  if (picking) p.picking = true
  const m = p.marked ?? []
  setMarks(key, m.includes(name) ? m.filter((n) => n !== name) : [...m, name])
}

/** The chosen files and folders of pane `from` into the other pane, one after another (each in the queue). */
export async function copyMarked(from: number, to: number) {
  const src = panes[from]
  const names = [...(src?.marked ?? [])]
  if (!src || !names.length) return
  unmark(from)
  const dir = src.path
  for (const name of names) await copyPath(from, join(dir, name), to)
}

const label = (key: number | null, path: string) => (key !== null && panes[key]?.host ? `${panes[key].host!.name}:${path}` : path)

/** Copy `fromPath` of pane `from` (null: a file or folder of this computer, dropped from its file
 *  manager) into the folder of pane `to`. A folder goes with everything in it, as one transfer. */
export async function copyPath(from: number | null, fromPath: string, to: number) {
  const dst = panes[to]
  const src = from === null ? undefined : panes[from]
  if (!dst?.path || from === to || (from !== null && !src)) return
  const fromConn = src?.conn
  if ((src?.host && fromConn === undefined) || (dst.host && dst.conn === undefined) || (!src?.host && !dst.host)) return
  const name = baseName(fromPath)
  const toPath = join(dst.path, name)
  const target = `${to}:${toPath}`
  // A file of a pane goes as before; a folder, or what the system's file manager dropped (either),
  // as a tree (the core tells which it is).
  const tree = from === null || src!.entries.some((e) => e.name === name && e.kind === 'dir')
  // Two copies into one file would share its .part: one at a time.
  if (transfers.some((x) => x.state === 'running' && x.target === target)) return
  // The core replaces an existing file, and copies into an existing folder: ask first.
  const there = dst.entries.find((e) => e.name === name)
  const [title, text, ok] =
    there?.kind === 'dir' ? ['files.mergeTitle', 'files.merge', 'files.mergeOk'] as const : ['files.replaceTitle', 'files.replace', 'files.replaceOk'] as const
  if (there && !(await confirm(t(title), t(text, { name }), t(ok)))) return
  // Asked meanwhile, the same copy may have started from another click.
  if (transfers.some((x) => x.state === 'running' && x.target === target)) return
  const what = `${label(from, fromPath)}${tree && src ? '/' : ''} → ${label(to, toPath)}`
  const done = await transfer(fromConn, fromPath, dst.conn, toPath, target, what, tree)
  if (done !== undefined) await cd(to, dst.path)
}

/** One file (or with `tree` a folder) between this computer (no connection) and a server or two
 *  servers, in the queue. */
async function transfer(from: number | undefined, fromPath: string, to: number | undefined, toPath: string, target: string, text: string, tree = false) {
  const id = Date.now() * 1000 + Math.floor(Math.random() * 1000)
  transfers.unshift({ id, target, label: text, done: 0, total: 0, state: 'running', error: '' })
  const tr = transfers[0]
  const onProgress = (done: number, total: number) => Object.assign(tr, { done, total })
  try {
    if (tree) {
      const r = await api.copyTree(from ?? null, fromPath, to ?? null, toPath, id, onProgress)
      if (r.skipped.length) Object.assign(tr, { note: t('files.skipped', { n: r.skipped.length }), noteDetail: r.skipped.slice(0, 30).join('\n') })
    } else if (from === undefined) await api.upload(to!, fromPath, toPath, id, onProgress)
    else if (to === undefined) await api.download(from, fromPath, toPath, id, onProgress)
    else await api.copyBetween(from, fromPath, to, toPath, id, onProgress)
    tr.state = 'done'
    return true
  } catch (e) {
    tr.state = errorCode(e) === 'cancelled' ? 'cancelled' : 'failed'
    tr.error = errorText(e)
    return false
  }
}

// What Windows (or another system) would run as a program or a script when opened.
export const RUNS = /\.(exe|com|scr|pif|bat|cmd|ps1|psm1|vbs|vbe|js|jse|wsf|wsh|hta|msi|msp|lnk|reg|cpl|jar|appref-ms|application|sh|command|app|desktop|apk|appimage)$/i

/** A file of pane `key` in this computer's program for it: a server's is downloaded first, as a copy. */
export async function openOnComputer(key: number, path: string, choose = false) {
  const p = panes[key]
  if (!p) return
  try {
    let local = path
    if (p.host) {
      if (p.conn === undefined) return
      // The name as this computer stores it ("x.bat." is x.bat on Windows) is what gets checked.
      local = await api.scratchPath(baseName(path))
      // A server's program or script would run here, on this computer: asked first.
      if (RUNS.test(local) && !(await confirm(t('files.runsTitle'), t('files.runs', { name: baseName(local), host: p.host.name }), t('files.runsOk')))) return
      if (!(await transfer(p.conn, path, undefined, local, `open:${local}`, `${label(key, path)} → ${local}`))) return
    }
    await api.openLocal(local, choose, !!p.host)
  } catch (e) {
    p.error = errorText(e)
  }
}

const reading = new Set<string>()

export async function openEditor(key: number, path: string, encoding?: string, line?: number) {
  const r = panes[key]
  const open = editors.files.findIndex((f) => f.key === key && f.path === path)
  if (open >= 0 && !encoding) {
    editors.files[open].goto = line
    return void ((editors.active = open), (ui.screen = 'editor'))
  }
  // A double click asks twice before the first read is back: one tab per file.
  if (r?.conn === undefined || reading.has(`${key}:${path}`)) return
  reading.add(`${key}:${path}`)
  try {
    const f = await api.readText(r.conn, path, encoding)
    const file: EditorFile = { key, host: r.host!.name, hostId: r.host!.id, path, ...shown(f.content), encoding: f.encoding, hash: f.hash, error: '', conflict: false, needSudo: false, busy: false, goto: line }
    // Reopened in another encoding: same tab (found again: tabs may have closed meanwhile).
    const same = editors.files.findIndex((f) => f.key === key && f.path === path)
    if (same >= 0) editors.files[same] = file
    else editors.files.push(file)
    editors.active = same >= 0 ? same : editors.files.length - 1
    ui.screen = 'editor'
  } catch (e) {
    if (errorCode(e) === 'not_text') askEncoding.file = { key, path, current: encoding }
    else r.error = errorText(e)
  } finally {
    reading.delete(`${key}:${path}`)
  }
}

/**
 * Save the active file. `force`: the user chose to overwrite a version changed on the server;
 * `sudo`: the password (empty for passwordless sudo) when the login cannot write.
 */
export async function save(f: EditorFile, opts: { sudo?: string; force?: boolean } = {}) {
  // A second save (Ctrl+S twice) would go with the old hash and read as a conflict.
  if (f.busy) return
  const r = panes[f.key]
  if (r?.conn === undefined) return void (f.error = t('editor.noConnection'))
  f.busy = true
  f.error = ''
  try {
    const hash = opts.force ? (await api.readText(r.conn, f.path, f.encoding)).hash : f.hash
    const content = f.content
    f.hash = await api.saveText(r.conn, f.path, (f.bom ? '\ufeff' : '') + content, hash, f.encoding, opts.sudo)
    Object.assign(f, { saved: content, conflict: false, needSudo: false })
  } catch (e) {
    const code = errorCode(e)
    if (code === 'changed') f.conflict = true
    else if (code === 'permission_denied') f.needSudo = true
    else f.error = errorText(e)
  } finally {
    f.busy = false
  }
}

/** Reload from the server, dropping local edits (after a conflict, by the user's choice). */
export async function reload(f: EditorFile) {
  const r = panes[f.key]
  if (r?.conn === undefined) return
  try {
    const x = await api.readText(r.conn, f.path, f.encoding)
    Object.assign(f, { ...shown(x.content), hash: x.hash, conflict: false, error: '' })
  } catch (e) {
    f.error = errorText(e)
  }
}

export const dirty = (f: EditorFile) => f.content !== f.saved

/** LF <-> CRLF for the whole file (CRLF breaks shell scripts; some Windows tools want it). */
export function convertEol(f: EditorFile) {
  f.eol = f.eol === '\n' ? '\r\n' : '\n'
  f.content = f.content.replace(/\r?\n/g, f.eol)
}

export async function closeEditor(i: number) {
  const f = editors.files[i]
  if (f && dirty(f) && !(await confirm(t('editor.closeTitle'), t('editor.unsaved', { name: baseName(f.path) }), t('editor.discard'))))
    return
  editors.files.splice(i, 1)
  editors.active = Math.min(editors.active, editors.files.length - 1)
  // Back where the file came from: the Files tab or the session.
  if (!editors.files.length && ui.screen === 'editor') ui.screen = f && f.key < 0 ? 'files' : 'session'
}

/** Files with unsaved edits, by name (asked about before locking or closing their session). */
export const unsaved = (key?: number) => editors.files.filter((f) => dirty(f) && (key === undefined || f.key === key)).map((f) => baseName(f.path))

/** The pane is gone (its session tab or Files side closed): its connection and editors go with it. */
export function dropPane(key: number) {
  const r = panes[key]
  if (r?.conn !== undefined) api.closeFiles(r.conn).catch(() => {})
  delete panes[key]
  editors.files = editors.files.filter((f) => f.key !== key)
  editors.active = Math.min(editors.active, editors.files.length - 1)
  // A Files side that showed a session's pane goes back to this computer.
  const i = workspace.sides.indexOf(key)
  if (i >= 0) workspace.sides[i] = localPane()
}

/** On lock: the core has already ended every connection. */
export function dropAllFiles() {
  for (const k of Object.keys(panes)) delete panes[Number(k)]
  workspace.sides = []
  editors.files = []
  editors.active = -1
}
