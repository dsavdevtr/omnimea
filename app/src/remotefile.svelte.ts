// Opening what an agent or a program names: a file on the host (the viewer, or this device's program
// for it) and an address. One way for the chat, ACP and the terminal (links and
// files did not open from the terminal).
import { api, errorCode, errorText, windows } from './api'
import { classifyFilePath, linkedPath, resolveRemotePath, type ArtifactRef } from './agent/parser'
import { confirm } from './confirm.svelte'
import { baseName, openEditor, remoteFor, RUNS } from './files.svelte'
import { t } from './i18n'
import { LOCAL, sessions, terminalCwd, terminalIdOf } from './sessions.svelte'
import { ui } from './state.svelte'

interface View {
  key: number
  path: string
  content: string
  loading: boolean
  error: string
  cwd: string
}
export const remoteFile = $state<{ view: View | null }>({ view: null })

type Say = (text: string) => void
const toast: Say = (text) => (ui.notice = text)
/** Pages and documents are for reading as such: opened in this device's browser or viewer. */
const shownAsPage = (path: string) => /\.(?:html?|pdf|svg)$/i.test(path)

const tabOf = (key: number) => sessions.tabs.find((x) => x.key === key)

/** A file on the host of tab `key`: text in the viewer, the rest in this device's program. */
export async function openRemoteFile(key: number, ref: ArtifactRef, cwd = '/', say: Say = toast) {
  const id = terminalIdOf(key)
  if (id === undefined) return say(t('agent.disconnected'))
  // Where it was said to be, then the other places (`ArtifactRef.alt`): the first that is there.
  const places = [ref.resolved, ...(ref.alt ?? [])]
  if (ref.kind !== 'text' || shownAsPage(ref.resolved)) return openRemoteExternally(key, places, say)
  const mine: View = { key, path: ref.resolved, content: '', loading: true, error: '', cwd }
  remoteFile.view = mine
  // Closed, or another file opened meanwhile: this answer is nobody's.
  const current = () => remoteFile.view?.key === key && remoteFile.view.path === ref.resolved && remoteFile.view.loading
  let failure: unknown
  for (const path of places) {
    try {
      const file = await api.tmuxReadFile(id, path)
      if (current()) remoteFile.view = { ...mine, path, content: file.content, loading: false }
      return
    } catch (e) {
      if (errorCode(e) === 'not_text') {
        if (!current()) return
        remoteFile.view = null
        return openRemoteExternally(key, [path], say)
      }
      failure ??= e
    }
  }
  if (current()) remoteFile.view = { ...mine, loading: false, error: errorText(failure) }
}

export async function openRemoteExternally(key: number, places: string[], say: Say = toast) {
  const id = terminalIdOf(key)
  if (id === undefined) return say(t('agent.disconnected'))
  let failure: unknown
  for (const remotePath of places) {
    const name = baseName(remotePath)
    try {
      const local = await api.scratchPath(name)
      // A server's program or script would run here, on this computer: asked first.
      if (RUNS.test(local) && !(await confirm(t('files.runsTitle'), t('files.runs', { name: baseName(local), host: tabOf(key)?.host.name ?? '' }), t('files.runsOk')))) return
      say(t('agent.downloading', { name }))
      await api.tmuxDownloadFile(id, remotePath, local)
      await api.openLocal(local, false, true)
      say(t('agent.openedExternally', { name }))
      return
    } catch (e) {
      failure ??= e
    }
  }
  say(places.length > 1 ? t('agent.fileNowhere', { name: baseName(places[0]), places: places.join(', ') }) : errorText(failure))
}

export async function openViewInEditor() {
  const v = remoteFile.view
  const tab = v && tabOf(v.key)
  if (!v || !tab) return
  remoteFile.view = null
  try {
    const fileKey = tab.sshParentKey ?? tab.key
    await remoteFor(fileKey, tab.host)
    await openEditor(fileKey, v.path)
  } catch (e) {
    toast(errorText(e))
  }
}

/** A path as a terminal's text has it. `alt`: how else it may read (its rows joined or not). */
export async function openTerminalPath(key: number, raw: string, alt: string[] = []) {
  if (repeated(raw)) return
  if (tabOf(key)?.host.id === LOCAL) return openLocalPath(raw)
  const cwd = await terminalCwd(key)
  const at = (p: string) => resolveRemotePath(p, cwd)
  const resolved = at(raw)
  const places = alt.map(at)
  // An agent's own sandbox is not on the host: its files are in the agent's folder.
  if (/^sandbox:/i.test(raw)) places.push(at(baseName(resolved)))
  await openRemoteFile(
    key,
    { raw, resolved, kind: classifyFilePath(resolved), alt: [...new Set(places)].filter((p) => p !== resolved) },
    cwd,
  )
}

async function openLocalPath(raw: string) {
  // `file:///C:/x` is C:/x here.
  const path = resolveRemotePath(raw, '/').replace(/^\/(?=[A-Za-z]:\/)/, '')
  if (windows && !/^[A-Za-z]:\//.test(path)) return copyLink(raw)
  if (RUNS.test(path) && !(await confirm(t('link.runsTitle'), t('link.runs', { name: path }), t('files.runsOk')))) return
  await api.openLocal(path, false, false).catch((e) => toast(errorText(e)))
}

const copyLink = (uri: string) => api.writeClipboard(uri).then(() => toast(t('link.copied', { link: uri })), (e) => toast(errorText(e)))

// Over a program that reads the mouse one click reaches the terminal twice (Terminal.svelte).
let last = { what: '', at: 0 }
function repeated(what: string): boolean {
  const again = last.what === what && Date.now() - last.at < 100
  last = { what, at: Date.now() }
  return again
}

/** An address a program or an agent gives: a web page in the browser, a file on the host opened, any
 *  other kind copied (nothing here is started by an unknown scheme). */
export async function openLink(uri: string, key?: number) {
  const link = uri.trim()
  const path = key === undefined ? null : linkedPath(link)
  if (path !== null) return openTerminalPath(key!, path)
  if (repeated(link)) return
  if (/^https?:\/\//i.test(link)) await api.openUrl(link).catch((e) => toast(errorText(e)))
  else await copyLink(link)
}
