// In-memory backend for the browser preview and interface tests. Validates input the way
// crates/sb-app does, so the screens show the same errors.
import { devices as mockDevices, groups as mockGroups, keys as mockKeys, nginxConf, recoveryWords, tunnels as mockTunnels } from '../mock'
import type { AcpCommand, AcpEffort, AcpOption, AcpAgentInfo, AcpEvent, AgentKind, RunningAcp, GitCheckpoint, ApiError, ConnStep, Backend, Confirmed, EntryView, GroupView, HostView, IdentityView, KeyView, KnownHostView, PaneCapture, PasswordLevel, QuickRunReq, SnippetView, TermEvent, TmuxPane, TunnelKind, TunnelStatus, TunnelView, UsageMetrics, WebDavInput, DocumentInput, SftpCopyInput } from './types'

// One vault, open from the start so every screen of the preview can be linked directly.
// shortcut: one set of records whatever file is opened or created; enough for the preview and tests.
const vault = {
  open: true,
  path: '~/Nextcloud/Omnimea/personal.omnimea',
  password: 'correct horse battery staple',
  phrase: recoveryWords.join(' '),
  quick: false,
  // The PIN lock: the PIN, whether a lock holds the vault for it, wrong tries.
  pin: null as string | null,
  held: false,
  tries: 0,
  storage: false,
  // ?fresh in the preview's address: a first launch, no vault opened before.
  recent: new URLSearchParams(location.search).has('fresh') ? [] : ['~/Nextcloud/Omnimea/personal.omnimea'],
  webdav: null as null | WebDavInput,
  document: null as null | DocumentInput,
  sftp: null as null | SftpCopyInput,
  revoked: [] as string[],
  strong: false,
}
// The mock's WebDAV server: one vault, login me / secret; nextcloud.home has a self-signed certificate.
const selfSigned = 'AF:31:AD:C0:E3:93:8B:82:31:0B:0C:45:A4:43:EF:2D:50:3C:40:4C:9F:60:9A:C6:0E:FE:EB:78:15:3E:02:07'
const refused = (i: WebDavInput) => (i.url.includes('//nextcloud.home/') && i.cert !== selfSigned ? selfSigned : null)
const davOk = (i: WebDavInput) => i.user === 'me' && i.password === 'secret' && !refused(i)
const opened = () => ({ vault_id: '3f0c9a2e-8d1b-4c55-9e7a-2b6f1d4c8a90', warnings: [], behind: [] })
const platforms: Record<string, string> = { macOS: 'macos', Windows: 'windows', Linux: 'linux' }

const algorithms: Record<string, string> = {
  ED25519: 'ssh-ed25519',
  'ECDSA P-256': 'ecdsa-sha2-nistp256',
  'RSA 3072': 'ssh-rsa',
}
let groups: GroupView[] = mockGroups.map((g, i) => ({ id: `g${i}`, name: g.name, parent: null, user: null, key: null, identity: null, theme: null }))
let identities: IdentityView[] = [{ id: 'i0', name: 'deploy (CI)', user: 'deploy', key: 'k1', has_password: false }]
const ownPassword = new Set<string>() // hosts with a password of their own
let keys: KeyView[] = mockKeys.map((k, i) => ({
  id: `k${i}`,
  name: k.name,
  algorithm: algorithms[k.type] ?? k.type,
  fingerprint: k.fingerprint,
  public: `ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI${i} ${k.name}`,
  has_passphrase: k.passphrase,
  local: k.local,
}))
let hosts: HostView[] = mockGroups.flatMap((g, gi) =>
  g.hosts.map((h) => ({
    id: h.id,
    name: h.name,
    address: h.address,
    port: h.port ?? 22,
    user: h.user,
    own_user: h.user,
    own_key: 'k0',
    identity: null,
    theme: null,
    own_theme: null,
    group: `g${gi}`,
    tags: h.tags,
    notes: '',
    color: h.color,
    os: h.os,
    prod: !!h.prod,
    jump: h.jump ? [h.jump] : [],
    key: 'k0',
    has_password: false,
  })),
)
// As the core resolves them: the host's own value, then its identity, then its groups.
function effective(h: HostView): HostView {
  const chain: GroupView[] = []
  for (let g = groups.find((x) => x.id === h.group); g && chain.length < 8; g = groups.find((x) => x.id === g!.parent)) chain.push(g)
  const idn = identities.find((i) => i.id === (h.identity ?? chain.find((g) => g.identity)?.identity))
  return {
    ...h,
    user: h.own_user ?? idn?.user ?? chain.find((g) => g.user)?.user ?? null,
    key: h.own_key ?? idn?.key ?? chain.find((g) => g.key)?.key ?? null,
    has_password: ownPassword.has(h.id) || !!idn?.has_password,
    theme: h.own_theme ?? chain.find((g) => g.theme)?.theme ?? null,
  }
}
const kinds: Record<string, TunnelKind> = { L: 'local', R: 'remote', D: 'dynamic' }
let tunnels: TunnelView[] = mockTunnels.map((x, i) => {
  const [bindHost, bindPort] = x.from.split(':')
  const [targetHost, targetPort] = x.type === 'D' ? [] : x.to.split(':')
  return {
    id: `t${i}`,
    name: x.name,
    host: hosts.find((h) => h.name === x.via)!.id,
    kind: kinds[x.type],
    bind_address: bindHost === 'server' ? '127.0.0.1' : bindHost,
    bind_port: Number(bindPort),
    target_host: targetHost ?? null,
    target_port: targetPort ? Number(targetPort) : null,
  }
})
let snippets: SnippetView[] = [
  { id: 's1', name: 'Перезапустить сервис', command: 'sudo systemctl restart {{service}} && systemctl status {{service}} --no-pager', tags: ['systemd'], dangerous: false },
  { id: 's2', name: 'Место на дисках', command: 'df -h', tags: ['disk'], dangerous: false },
  { id: 's3', name: 'Хвост журнала', command: 'sudo tail -n 200 -f /var/log/{{log}}', tags: ['logs'], dangerous: false },
  { id: 's4', name: 'Перезагрузить сервер', command: 'sudo reboot', tags: [], dangerous: true },
]
const running = new Map<string, TunnelStatus>()
for (const [i, x] of mockTunnels.entries()) if (x.on) running.set(`t${i}`, status(`t${i}`, x.conns))
// The host-key prompt has something to ask about: this host's key is not on record yet.
const unknownKeys = new Map([['vps', 'SHA256:Zk3uD0xW8qN2bT6yH1rL5vC9mA4pS7eJ0gF3iK8oUyQ']])
// And this one was reinstalled: its key no longer matches the one on record.
const changedKeys = new Set(['win'])
const knownName = (h: HostView) => (h.port === 22 ? h.address : `[${h.address}]:${h.port}`)
let known: (KnownHostView & { hostId: string })[] = hosts
  .filter((h) => !unknownKeys.has(h.id))
  .map((h, i) => ({ id: `kh${i}`, hostId: h.id, host: knownName(h), key_type: 'ssh-ed25519', fingerprint: `SHA256:${btoa(h.id + 'host-key-fingerprint').slice(0, 43)}` }))

function status(id: string, conns = 0): TunnelStatus {
  const t = tunnels.find((x) => x.id === id)!
  return { id, port: t.bind_port, sent: 0, received: 0, active: conns, total: conns, failed: 0, last_error: null }
}

const delay = () => new Promise((r) => setTimeout(r, 60))
/** An agent's options and commands beside the model, as codex-acp sends them (2026-12-23). */
const mockOptions = (mode = 'agent', fast = 'off'): AcpOption[] => [
  {
    id: 'mode', name: 'Mode', category: 'mode', current: mode,
    values: [
      { id: 'read-only', label: 'Read-only', description: 'Requires approval to edit files.' },
      { id: 'agent', label: 'Auto review', description: 'Only ask for actions detected as potentially unsafe' },
      { id: 'agent-full-access', label: 'Full access', description: 'Unrestricted access' },
    ],
  },
  { id: 'fast-mode', name: 'Fast mode', category: 'speed', current: fast, values: [{ id: 'off', label: 'Off', description: '' }, { id: 'on', label: 'On', description: '1.5x speed' }] },
]
/** Terminals whose connection an ACP chat was started over. */
const acpTerms = new Set<number>()
/** Antigravity's (agy 1.6.3): its modes, nothing else. */
const mockAgyOptions = (mode = 'default'): AcpOption[] => [
  { id: 'mode', name: 'Mode', category: 'mode', current: mode, values: ['default', 'accept-edits', 'plan'].map((id) => ({ id, label: id, description: '' })) },
]
const mockCommands: AcpCommand[] = [
  { name: 'compact', description: 'Summarize the conversation to free up context', hint: 'optional instructions' },
  { name: 'context', description: 'Show current context usage', hint: '' },
  { name: 'review', description: 'Review uncommitted changes', hint: '' },
  { name: 'goal', description: 'Set a goal to keep pursuing', hint: '[<objective>|clear|pause|resume]' },
  { name: '$audio:generate', description: 'Generate audio clips', hint: '' },
]

/** Claude's effort option as claude-agent-acp sends it (`session-effort.js`). */
const mockEffort = (current: string): AcpEffort => ({
  config: 'effort',
  levels: [
    { id: 'default', label: 'Default' },
    { id: 'low', label: 'Low' },
    { id: 'medium', label: 'Medium' },
    { id: 'high', label: 'High' },
    { id: 'xhigh', label: 'Xhigh' },
    { id: 'max', label: 'Max' },
  ],
  current,
})

const fail = (message: string, more: Partial<ApiError> = {}): never => {
  throw { code: 'invalid', message, ...more } satisfies ApiError
}
const need = () => vault.open || fail('the vault is locked', { code: 'locked' })
const MOCK_AGENT_FILE = 'omnimea.mock.agentFile'
const mockAgentFile = (): Record<string, string> => JSON.parse(sessionStorage.getItem(MOCK_AGENT_FILE) ?? '{}')
if (typeof window !== 'undefined') Object.defineProperty(globalThis, '__mockAgentData', { get: mockAgentFile, configurable: true })
// As the Rust side: a Quick Start vault (no master password yet) never leaves this device.
const noCopiesYet = (copy: boolean) =>
  copy && mockQuickStart && fail('set a master password and save the 24 recovery words first: until then a copy opens only on this device')
const mockLevel = (p: string): PasswordLevel => (p.length < 10 || /^(?:password|qwerty)/i.test(p) ? 'weak' : p.length < 14 ? 'fair' : 'strong')
const passwordOk = (pw: string) =>
  pw.length < 8
    ? fail('the password needs at least 8 characters')
    : mockLevel(pw) !== 'weak' || fail('the password is too easy to guess: use several unrelated words or a longer one')
const remember = (path: string) => (vault.recent = [path, ...vault.recent.filter((p) => p !== path)].slice(0, 8))
const nameOk = (name: string) => {
  const n = name.trim()
  if (!n || n.length > 128) fail('a name of 1 to 128 characters is needed')
  return n
}
const portOk = (p: number | undefined, what: string) => {
  if (p !== undefined && !(Number.isInteger(p) && p >= 1 && p <= 65535)) fail(`${what}: port must be 1 to 65535`)
}
const randomFingerprint = () =>
  'SHA256:' + btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(32)))).replace(/=+$/, '')

// Like the core: an unknown host key is an error until the user confirms that fingerprint.
function checkHostKey(hostId: string, accept: Confirmed[]) {
  const h = hosts.find((x) => x.id === hostId)!
  if (changedKeys.has(hostId) && known.some((k) => k.hostId === hostId)) {
    const fingerprint = 'SHA256:Rq8vN1cT5yW2kL9mB3xP7dF0hJ4gS6zA1eU8iO2tYwE'
    fail(`${h.name}: THE HOST KEY HAS CHANGED (now ${fingerprint}). Someone may be intercepting the connection, or the server was reinstalled.`, { code: 'host_key_changed', host: h.name, fingerprint })
  }
  const fp = unknownKeys.get(hostId)
  if (fp && !accept.some(([host, f]) => host === h.name && f === fp)) fail(`${h.name}: unknown host key ${fp}`, { code: 'host_key_unknown', host: h.name, fingerprint: fp })
  if (fp) known.push({ id: crypto.randomUUID(), hostId, host: knownName(h), key_type: 'ssh-ed25519', fingerprint: fp })
  unknownKeys.delete(hostId)
}

// A tiny pretend shell, so the terminal can be tried in the preview.
const encode = (s: string) => Array.from(new TextEncoder().encode(s))
// The connection log, as the core keeps it (the last steps per host).
const connLogs = new Map<string, ConnStep[]>()
function logStep(hostId: string, step: ConnStep) {
  const log = connLogs.get(hostId) ?? []
  log.push(step)
  connLogs.set(hostId, log.slice(-300))
}
const terms = new Map<number, { host: HostView; line: string; prompt: string; noEcho?: boolean; local?: boolean; dropsAhead?: boolean; bracketed?: boolean; onEvent: (e: TermEvent) => void }>()
// Tests drop every SSH connection at once, as a phone losing its network does: no exit status.
;(globalThis as { __mockDrop?: () => void }).__mockDrop = () => {
  for (const [id, t] of [...terms]) {
    if (t.local) continue
    terms.delete(id)
    t.onEvent({ type: 'closed', exit: null })
  }
}
let lastTerm = 0
function shell(cmd: string, h: HostView): string {
  const [name, ...rest] = cmd.split(/\s+/)
  const out: Record<string, string> = {
    whoami: h.user ?? 'user',
    hostname: h.name,
    uname: rest[0] === '-a' ? `Linux ${h.name} 6.12.0-28-amd64 #1 SMP PREEMPT_DYNAMIC Debian x86_64 GNU/Linux` : 'Linux',
    ls: 'backups  deploy.sh  logs',
    echo: rest.join(' '),
    pwd: `/home/${h.user ?? 'user'}`,
    df: 'Filesystem      Size  Used Avail Use% Mounted on\r\n/dev/sda1        78G   41G   34G  55% /',
    sudo: rest[0] === 'reboot' ? 'Connection to the server will close.' : `[sudo] ${rest.join(' ')}`,
    // A program copying by itself (tmux, an agent's TUI): OSC 52 with the text in base64.
    copy52: `\x1b]52;c;${btoa(String.fromCharCode(...new TextEncoder().encode(rest.join(' '))))}\x07copied`,
    // A program's output with an address in it, and an OSC 8 link.
    links: 'see https://example.org/docs and \x1b]8;;https://example.org/osc8\x07this link\x1b]8;;\x07',
    files: 'made sandbox:/home/alice/project/docs/PLAN.md and \x1b]8;;file://nas/home/alice/project/src/main.rs\x07the source\x1b]8;;\x07; run /home/alice/project/tool.sh',
  }
  return name ? `${out[name] ?? `${name}: command not found`}\r\n` : ''
}

// Pretend file systems: one remote tree shared by every host, and this computer.
// shortcut: same remote files on every host; enough for the preview and interface tests.
interface Node {
  kind: 'dir' | 'file'
  size: number
  mode: number
  mtime: number
  content?: string // undefined: binary
  encoding?: string // of the text; UTF-8 when not given
}
const canonical = (label: string) => ({ cp1251: 'windows-1251', 'windows-1251': 'windows-1251', 'koi8-r': 'KOI8-R', ibm866: 'IBM866', 'utf-8': 'UTF-8' })[label.toLowerCase()] ?? label
const remoteFs = new Map<string, Node>()
const localFs = new Map<string, Node>()
const LOCAL_HOME = '/home/user'
let scratch = 0
/** Files "opened in their program" (the UI test reads it). */
const openedLocally: string[] = []
;(globalThis as { __mockOpened?: string[] }).__mockOpened = openedLocally
/** A server's files (behind an open connection), or this computer's (`id` null). */
function fsOf(id: number | null) {
  if (id === null) return localFs
  need()
  if (!conns.has(id)) fail(`no file connection ${id}`)
  return remoteFs
}
const day = 86400
const parentOf = (p: string) => p.slice(0, p.lastIndexOf('/')) || '/'
const joinPath = (dir: string, name: string) => (dir.endsWith('/') ? dir + name : `${dir}/${name}`)
function put(fs: Map<string, Node>, path: string, node: Partial<Node> & Pick<Node, 'kind'>) {
  for (let d = parentOf(path); !fs.has(d); d = parentOf(d)) fs.set(d, { kind: 'dir', size: 4096, mode: 0o755, mtime: 1_764_000_000 })
  const content = node.content
  fs.set(path, { size: content === undefined ? 4096 : new TextEncoder().encode(content).length, mode: node.kind === 'dir' ? 0o755 : 0o644, mtime: 1_764_400_000, ...node })
}
put(remoteFs, '/', { kind: 'dir' })
for (const [name, content] of Object.entries({
  'nginx.conf': nginxConf,
  'mime.types': 'types {\n    text/html html;\n    text/css css;\n}\n',
  fastcgi_params: 'fastcgi_param QUERY_STRING $query_string;\n',
}))
  put(remoteFs, `/etc/nginx/${name}`, { kind: 'file', content })
for (const d of ['conf.d', 'sites-available', 'sites-enabled', 'snippets']) put(remoteFs, `/etc/nginx/${d}`, { kind: 'dir' })
put(remoteFs, '/etc/nginx/sites-available/default', { kind: 'file', content: 'server {\n    listen 80 default_server;\n    root /var/www/html;\n}\n' })
put(localFs, `${LOCAL_HOME}/Projects/site/nginx.conf.bak`, { kind: 'file', content: nginxConf, mtime: 1_764_400_000 - day })
put(localFs, `${LOCAL_HOME}/Projects/site/dump-2026-11-28.sql.gz`, { kind: 'file', size: 412 << 20, mode: 0o600 })
put(localFs, `${LOCAL_HOME}/Downloads`, { kind: 'dir' })
put(localFs, `${LOCAL_HOME}/notes.txt`, { kind: 'file', content: 'check the backups on Fridays\n' })

function remoteHome(h: HostView) {
  const home = h.user === 'root' ? '/root' : `/home/${h.user ?? 'user'}`
  if (!remoteFs.has(home)) {
    put(remoteFs, `${home}/deploy.sh`, { kind: 'file', content: '#!/bin/sh\nset -e\ngit pull\nsystemctl reload nginx\n', mode: 0o755 })
    put(remoteFs, `${home}/logs`, { kind: 'dir' })
    put(remoteFs, `${home}/run.bat`, { kind: 'file', content: '@echo off\r\necho 1\r\n' })
    put(remoteFs, `${home}/old-notes.txt`, { kind: 'file', content: 'Пароль от роутера — в сейфе\n', encoding: 'windows-1251' })
    put(remoteFs, `${home}/backups/db.tar`, { kind: 'file', size: 3 << 20 })
    put(remoteFs, `${home}/.bash_history`, { kind: 'file', content: '#1764000000\nsystemctl status nginx\ntail -f /var/log/nginx/error.log\n', mode: 0o600 })
  }
  return home
}

function listOf(fs: Map<string, Node>, dir: string): EntryView[] {
  const d = fs.get(dir)
  if (!d) fail(`${dir}: no such file or directory`, { code: 'ssh' })
  if (d!.kind !== 'dir') fail(`${dir}: not a directory`, { code: 'ssh' })
  const prefix = dir === '/' ? '/' : dir + '/'
  return [...fs]
    .filter(([p]) => p !== dir && p.startsWith(prefix) && !p.slice(prefix.length).includes('/'))
    .map(([p, n]): EntryView => ({ name: p.slice(prefix.length), kind: n.kind, size: n.size, mode: n.mode, mtime: n.mtime, owner: 'deploy', group: 'deploy' }))
    .sort((a, b) => Number(a.kind !== 'dir') - Number(b.kind !== 'dir') || a.name.localeCompare(b.name))
}
const fileNode = (fs: Map<string, Node>, path: string) => {
  const n = fs.get(path) ?? fail(`${path}: no such file`, { code: 'ssh' })
  return n.kind === 'dir' ? fail(`${path} is a directory`, { code: 'ssh' }) : n
}
const mockHash = (s: string) => `${s.length}-${[...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7).toString(16)}`
const conns = new Map<number, HostView>()
const copied = new Set<string>() // host:key pairs already in authorized_keys
const versions: { id: string; host: string; path: string; content: string; saved_at: number }[] = []
const commandHistory = new Map<string, string[]>()
const cancelled = new Set<number>()
let lastConn = 0

// For the interface test: someone else changes a file on the server.
;(globalThis as { __mockServerWrite?: (path: string, content: string) => void }).__mockServerWrite = (path, content) =>
  put(remoteFs, path, { kind: 'file', content })
;(globalThis as { __mockServerRead?: (path: string) => string | undefined }).__mockServerRead = (path) => remoteFs.get(path)?.content

// Copies in a few steps, like a real transfer, so the queue has something to show.
async function copyNode(from: Map<string, Node>, src: string, to: Map<string, Node>, dst: string, transfer: number, onProgress: (d: number, t: number) => void) {
  const n = fileNode(from, src)
  if (to.get(dst)?.kind === 'dir') fail(`${dst} is a directory`, { code: 'ssh' })
  if (!to.has(parentOf(dst))) fail(`${parentOf(dst)}: no such directory`, { code: 'ssh' })
  for (let i = 1; i <= 8; i++) {
    await new Promise((r) => setTimeout(r, n.size > 1 << 20 ? 250 : 40))
    if (cancelled.delete(transfer)) fail('the transfer was cancelled', { code: 'cancelled' })
    onProgress(Math.round((n.size * i) / 8), n.size)
  }
  to.set(dst, { ...n, mtime: Math.floor(Date.now() / 1000) })
}

/** Files a test put in the sync folder that claim a new key. */
const forged = (): string[] => (globalThis as { __mockForged?: string[] }).__mockForged ?? []

export const mockBackend: Backend = {
  async status() {
    const pin = vault.held ? { path: vault.path, tries_left: 5 - vault.tries } : null
    return { open: vault.open ? vault.path : null, recent: [...vault.recent], pin, quick_start: mockQuickStart }
  },
  async pickVault(mode) {
    // No file system in a browser: a fixed answer stands in for the native dialog.
    return mode === 'open' ? '~/Nextcloud/Omnimea/personal.omnimea' : '~/Nextcloud/Omnimea/new.omnimea'
  },
  async pickKeyfile() {
    return '~/Documents/vault.key'
  },
  async unlock(path, password) {
    await delay()
    if (path !== vault.path) fail(`${path}: no such file`, { code: 'vault' })
    if (password !== vault.password) fail('wrong password, key file or recovery phrase', { code: 'wrong_secret' })
    vault.open = true
    vault.held = false
    remember(path)
    return opened()
  },
  async quickUnlockOn(path) {
    return vault.quick && path === vault.path
  },
  async unlockPin(pin) {
    await delay()
    if (!vault.held) fail('enter the master password')
    if (pin !== vault.pin) {
      vault.held = ++vault.tries < 5
      fail('wrong password, key file or recovery phrase', { code: 'wrong_secret' })
    }
    vault.open = true
    vault.held = false
    return opened()
  },
  async setPin(pin) {
    need()
    if (pin !== null && !/^[0-9]{6,12}$/.test(pin)) fail('a PIN is 6 to 12 digits')
    vault.pin = pin
  },
  async unlockQuick(path) {
    await delay()
    if (!vault.quick || path !== vault.path) return null
    vault.open = true
    return opened()
  },
  async quickStart() {
    await delay()
    mockQuickStart = true
    vault.open = true
    vault.path = '~/Omnimea/personal.omnimea'
    remember(vault.path)
    return opened()
  },
  async unlockQuickStart(path) {
    await delay()
    if (!mockQuickStart || path !== vault.path) return null
    vault.open = true
    return opened()
  },
  async promoteQuickStart(password) {
    await delay()
    passwordOk(password)
    mockQuickStart = false
    vault.password = password
    return vault.phrase
  },
  async recover(path, phrase, password) {
    await delay()
    passwordOk(password)
    if (path !== vault.path) fail(`${path}: no such file`, { code: 'vault' })
    if (phrase.trim().split(/\s+/).join(' ') !== vault.phrase) fail('wrong password, key file or recovery phrase', { code: 'wrong_secret' })
    vault.password = password
    vault.open = true
    remember(path)
    return opened()
  },
  // Rough stand-ins for the core's estimate (password.rs).
  async passwordStrength(password, strong) {
    const level = mockLevel(password)
    return { level, seconds: { weak: 600, fair: 5e6, strong: 3e10 }[level] * (strong ? 5 : 1) }
  },
  async suggestPassword() {
    return 'amber-kettle-orbit-violin-meadow-puzzle'
  },
  async create(path, password, _keyfile, strong) {
    await delay()
    if (vault.recent.includes(path)) fail(`${path} already exists`)
    passwordOk(password)
    Object.assign(vault, { open: true, path, password, quick: false, strong: !!strong })
    remember(path)
    return vault.phrase
  },
  async lock() {
    vault.held = vault.open && vault.pin !== null
    vault.tries = 0
    vault.open = false
    running.clear()
    terms.clear()
    conns.clear()
  },
  async syncStatus() {
    return mockBackend.sync()
  },
  async shareVault() {
    need()
    noCopiesYet(true)
    return vault.path
  },
  async sync() {
    need()
    await delay()
    const ago = [0, 2 * 3600e3, 86400e3]
    return {
      path: vault.path,
      wrote: false,
      merged: 0,
      removed: 0,
      kept: [],
      main_error: null,
      devices: mockDevices
        .map((d, i) => ({
          id: `d${i}`,
          name: d.name,
          platform: platforms[d.platform] ?? d.platform,
          this_device: d.me,
          last_write: Date.now() - ago[i],
        }))
        .filter((d) => !vault.revoked.includes(d.id)),
      quick_unlock: vault.quick,
      pin: vault.pin !== null,
      webdav: vault.webdav && {
        url: vault.webdav.url,
        user: vault.webdav.user,
        cert: vault.webdav.cert ?? null,
        cert_changed: !!refused(vault.webdav) && !!vault.webdav.cert,
        wrote: davOk(vault.webdav),
        error: refused(vault.webdav)
          ? 'WebDAV: invalid peer certificate: UnknownIssuer'
          : davOk(vault.webdav)
            ? null
            : 'WebDAV: the server did not accept the login or password',
        refused_cert: refused(vault.webdav),
        region: vault.webdav.region || null,
      },
      document: vault.document && {
        name: vault.document.name,
        wrote: true,
        error: null,
      },
      // The mock knows the keys of every host but win-jump.
      sftp: vault.sftp && {
        host: vault.sftp.host,
        host_name: hosts.find((h) => h.id === vault.sftp!.host)?.name ?? '?',
        path: vault.sftp.path,
        wrote: hosts.find((h) => h.id === vault.sftp!.host)?.name !== 'win-jump',
        error: hosts.find((h) => h.id === vault.sftp!.host)?.name === 'win-jump' ? 'win-jump is not a known host (key SHA256:Qm9yZWQ); accept its key to connect' : null,
      },
      rekeyed: forged().length > 0,
      rekeyed_files: forged(),
      password_level: mockLevel(vault.password),
      strong_kdf: vault.strong,
    }
  },
  async rekey(revoke, password, _keyfile, strong) {
    need()
    await delay()
    passwordOk(password)
    if (revoke.includes('d0')) fail('this device cannot revoke itself')
    vault.revoked.push(...revoke)
    vault.password = password
    vault.strong = strong ?? vault.strong
    // The phrase stays what the later steps of the interface test type in.
    return [...recoveryWords].reverse().join(' ')
  },
  async notMine() {
    need()
    ;(globalThis as { __mockForged?: string[] }).__mockForged = []
    return mockBackend.sync()
  },
  async reopen() {
    need()
    fail('the vault has no new key elsewhere')
    return opened()
  },
  async setWebdav(input) {
    need()
    noCopiesYet(!!input)
    if (input && !/^https:\/\/.+\.(omnimea|sbvault)$|^http:\/\/(localhost|127\.|192\.168\.|10\.).+\.(omnimea|sbvault)$/i.test(input.url))
      fail('the address of the vault file itself, ending in .omnimea (https, or http on the local network)')
    vault.webdav = input && { ...input }
    return mockBackend.sync()
  },
  async setSftpCopy(input) {
    need()
    noCopiesYet(!!input)
    if (input && !hosts.some((h) => h.id === input.host)) fail('pick a host of this vault for the copy')
    if (input && (!input.path.trim() || input.path.trim().endsWith('/'))) fail('the copy needs a file name, like personal.omnimea')
    vault.sftp = input && { ...input }
    return mockBackend.sync()
  },
  async pickDocument() {
    return { uri: 'content://org.nextcloud.documents/document/personal.omnimea', name: 'personal.omnimea' }
  },
  async setDocument(input) {
    need()
    noCopiesYet(!!input)
    vault.document = input && { ...input }
    return mockBackend.sync()
  },
  async openDocument(input, password) {
    await delay()
    if (password !== vault.password) fail('wrong password or key file', { code: 'wrong_secret' })
    const path = `/data/app.omnimea/vaults/${opened().vault_id}.omnimea`
    Object.assign(vault, { open: true, path, document: { ...input } })
    remember(path)
    return opened()
  },
  async received() {
    return null
  },
  onReceived() {},
  async trustWebdavCert(cert) {
    need()
    if (vault.webdav) vault.webdav.cert = cert
    return mockBackend.sync()
  },
  async openWebdav(input, password) {
    await delay()
    const fingerprint = refused(input)
    if (fingerprint) fail('WebDAV: the certificate of nextcloud.home is not trusted', { code: 'cert_unknown', host: 'nextcloud.home', fingerprint })
    if (!davOk(input)) fail('WebDAV: the server did not accept the login or password', { code: 'invalid' })
    if (password !== vault.password) fail('wrong password or key file', { code: 'wrong_secret' })
    const path = `/data/app.omnimea/vaults/${opened().vault_id}.omnimea`
    Object.assign(vault, { open: true, path, webdav: { ...input } })
    remember(path)
    return opened()
  },
  async readClipboard() {
    return navigator.clipboard.readText()
  },
  async writeClipboard(text) {
    await navigator.clipboard.writeText(text)
  },
  async appVaultPath(name) {
    return `/data/app.omnimea/vaults/${name.trim() || 'personal'}.omnimea`
  },
  async setQuickUnlock(on) {
    need()
    vault.quick = on
  },
  async setAutoLock() {},
  async setPace(pace) {
    ;(globalThis as { __mockPace?: string }).__mockPace = pace
  },
  async setShown(...counts) {
    ;(globalThis as { __mockShown?: number[] }).__mockShown = counts
  },
  onLocked() {},
  onDisconnected() {},
  async importSshConfig() {
    need()
    await delay()
    return { hosts: 3, skipped: 1, keys: 1, tunnels: 0, warnings: ['line 14: Match blocks are not imported'] }
  },
  async importClient(client) {
    need()
    await delay()
    if (client === 'mobaxterm') fail('no MobaXterm.ini found on this computer (C:\\Users\\me\\AppData\\Roaming\\MobaXterm\\MobaXterm.ini)')
    return client === 'putty'
      ? { hosts: 2, skipped: 0, keys: 1, tunnels: 1, warnings: ['router: telnet, not SSH: skipped'] }
      : { hosts: 1, skipped: 0, keys: 0, tunnels: 0, warnings: [] }
  },
  async hosts() {
    need()
    await delay()
    return structuredClone(hosts.map(effective))
  },
  async identities() {
    need()
    await delay()
    return structuredClone(identities).sort((a, b) => a.name.localeCompare(b.name))
  },
  async saveIdentity(input) {
    need()
    await delay()
    const name = nameOk(input.name)
    if (input.key && !keys.some((k) => k.id === input.key)) fail(`no key ${input.key}`)
    const old = identities.find((i) => i.id === input.id)
    if (input.id && !old) fail(`no identity ${input.id}`)
    const view: IdentityView = {
      id: input.id ?? crypto.randomUUID(),
      name,
      user: input.user?.trim() || null,
      key: input.key || null,
      has_password: input.clear_password ? false : !!input.password || !!old?.has_password,
    }
    identities = old ? identities.map((i) => (i.id === view.id ? view : i)) : [...identities, view]
    return view.id
  },
  async groups() {
    need()
    return structuredClone(groups)
  },
  async keys() {
    need()
    return structuredClone(keys)
  },
  async tunnels() {
    need()
    await delay()
    return structuredClone(tunnels)
  },
  async saveHost(input) {
    need()
    await delay()
    const name = nameOk(input.name)
    const address = input.address.trim()
    if (!address || /\s/.test(address)) fail('an address without spaces is needed')
    portOk(input.port, 'host')
    if (input.group && !groups.some((g) => g.id === input.group)) fail(`no group ${input.group}`)
    if (input.key && !keys.some((k) => k.id === input.key)) fail(`no key ${input.key}`)
    if (input.identity && !identities.some((i) => i.id === input.identity)) fail(`no identity ${input.identity}`)
    if (input.jump.some((j) => j === input.id || !hosts.some((h) => h.id === j))) fail('bad jump host')
    const old = hosts.find((h) => h.id === input.id)
    if (input.id && !old) fail(`no host ${input.id}`)
    const view: HostView = {
      ...(old ?? {}),
      id: input.id ?? crypto.randomUUID(),
      name,
      address,
      port: input.port ?? 22,
      user: null,
      own_user: input.user?.trim() || null,
      own_key: input.key || null,
      identity: input.identity || null,
      theme: null,
      own_theme: input.theme || null,
      group: input.group || null,
      tags: input.tags,
      notes: input.notes,
      color: input.color % 8,
      os: input.os || null,
      prod: input.prod,
      jump: input.jump,
      key: null,
      has_password: false,
    }
    if (!effective(view).user) fail('a user is needed: on the host, its identity or its group')
    if (input.clear_password) ownPassword.delete(view.id)
    else if (input.password) ownPassword.add(view.id)
    hosts = old ? hosts.map((h) => (h.id === view.id ? view : h)) : [...hosts, view]
    return view.id
  },
  async saveGroup(input) {
    need()
    await delay()
    const name = nameOk(input.name)
    if (input.parent && !groups.some((g) => g.id === input.parent)) fail(`no group ${input.parent}`)
    for (let p = input.parent, depth = 0; p && depth < 64; p = groups.find((g) => g.id === p)?.parent ?? undefined, depth++)
      if (p === input.id) fail('a group cannot be inside itself')
    if (input.key && !keys.some((k) => k.id === input.key)) fail(`no key ${input.key}`)
    if (input.identity && !identities.some((i) => i.id === input.identity)) fail(`no identity ${input.identity}`)
    if (input.id && !groups.some((g) => g.id === input.id)) fail(`no group ${input.id}`)
    const view: GroupView = { id: input.id ?? crypto.randomUUID(), name, parent: input.parent || null, user: input.user?.trim() || null, key: input.key || null, identity: input.identity || null, theme: input.theme || null }
    groups = input.id ? groups.map((g) => (g.id === view.id ? view : g)) : [...groups, view]
    return view.id
  },
  async snippets() {
    need()
    await delay()
    return structuredClone(snippets).sort((a, b) => a.name.localeCompare(b.name))
  },
  async saveSnippet(input) {
    need()
    await delay()
    const name = nameOk(input.name)
    if (!input.command.trim()) fail('a command is needed')
    if (input.tags.some((t) => !t.trim() || t.length > 64)) fail('tags must be 1 to 64 characters')
    if (input.id && !snippets.some((x) => x.id === input.id)) fail(`no snippet ${input.id}`)
    const view: SnippetView = { id: input.id ?? crypto.randomUUID(), name, command: input.command, tags: input.tags, dangerous: input.dangerous }
    snippets = input.id ? snippets.map((x) => (x.id === view.id ? view : x)) : [...snippets, view]
    return view.id
  },
  async knownHosts() {
    need()
    await delay()
    return known.map(({ hostId: _, ...k }) => k).sort((a, b) => a.host.localeCompare(b.host))
  },
  async saveTunnel(input) {
    need()
    await delay()
    const name = nameOk(input.name)
    if (!hosts.some((h) => h.id === input.host)) fail(`no host ${input.host}`)
    if (!['local', 'remote', 'dynamic'].includes(input.kind)) fail(`unknown tunnel type ${input.kind}`)
    portOk(input.bind_port, 'bind_port')
    if (!input.bind_port && input.kind !== 'remote') fail('bind_port: port must be 1 to 65535')
    if (input.kind !== 'dynamic') {
      if (!input.target_host?.trim()) fail('target_host is needed')
      if (input.target_port === undefined) fail('target_port is needed')
      portOk(input.target_port, 'target_port')
    }
    if (input.id && !tunnels.some((t) => t.id === input.id)) fail(`no tunnel ${input.id}`)
    const view: TunnelView = {
      id: input.id ?? crypto.randomUUID(),
      name,
      host: input.host,
      kind: input.kind,
      bind_address: input.bind_address?.trim() || '127.0.0.1',
      bind_port: input.bind_port,
      target_host: input.kind === 'dynamic' ? null : input.target_host!.trim(),
      target_port: input.kind === 'dynamic' ? null : input.target_port!,
    }
    tunnels = input.id ? tunnels.map((t) => (t.id === view.id ? view : t)) : [...tunnels, view]
    return view.id
  },
  async moveHost(id, group) {
    need()
    if (group && !groups.some((g) => g.id === group)) fail(`no group ${group}`)
    hosts = hosts.map((h) => (h.id === id ? { ...h, group } : h))
  },
  async setHostTheme(id, theme) {
    need()
    hosts = hosts.map((h) => (h.id === id ? { ...h, own_theme: theme, theme: theme ?? h.theme } : h))
  },
  async duplicateHost(id, name) {
    need()
    const h = hosts.find((x) => x.id === id) ?? fail(`no host ${id}`)
    const copy = { ...h, id: crypto.randomUUID(), name: nameOk(name) }
    hosts = [...hosts, copy]
    return copy.id
  },
  async deleteRecord(id) {
    need()
    await delay()
    running.delete(id)
    hosts = hosts.filter((h) => h.id !== id)
    keys = keys.filter((k) => k.id !== id)
    tunnels = tunnels.filter((t) => t.id !== id)
    groups = groups.filter((g) => g.id !== id)
    snippets = snippets.filter((x) => x.id !== id)
    identities = identities.filter((x) => x.id !== id)
    // A deleted host key: the next connection asks again (with the server's new key).
    const k = known.find((x) => x.id === id)
    if (k) {
      known = known.filter((x) => x.id !== id)
      changedKeys.delete(k.hostId)
      unknownKeys.set(k.hostId, 'SHA256:Rq8vN1cT5yW2kL9mB3xP7dF0hJ4gS6zA1eU8iO2tYwE')
    }
  },
  async generateKey(name, kind, bits, local) {
    need()
    await delay()
    const algorithm = { ed25519: 'ssh-ed25519', ecdsa: 'ecdsa-sha2-nistp256', rsa: 'ssh-rsa' }[kind]
    if (!algorithm) fail(`unsupported key type ${kind}`)
    if (kind === 'rsa' && bits !== undefined && (bits < 2048 || bits > 16384)) fail(`unsupported key type rsa ${bits}`)
    const key: KeyView = {
      id: crypto.randomUUID(),
      name: nameOk(name),
      algorithm,
      fingerprint: randomFingerprint(),
      public: `${algorithm} AAAA${crypto.randomUUID().replaceAll('-', '')} ${name.trim()}`,
      has_passphrase: false,
      local,
    }
    keys = [...keys, key].sort((a, b) => a.name.localeCompare(b.name))
    return structuredClone(key)
  },
  async importKey(name, text, passphrase, local) {
    need()
    await delay()
    nameOk(name)
    const m = text.match(/-----BEGIN OPENSSH PRIVATE KEY-----|PuTTY-User-Key-File-\d: (\S+)/)
    if (!m) fail('not an OpenSSH or PuTTY private key')
    const encrypted = /Encryption: aes/.test(text) || text.includes('aes256')
    if (encrypted && !passphrase) fail('the key is encrypted: a passphrase is needed')
    const key: KeyView = {
      id: crypto.randomUUID(),
      name: name.trim(),
      algorithm: m![1] ?? 'ssh-ed25519',
      fingerprint: randomFingerprint(),
      public: `ssh-ed25519 AAAA${crypto.randomUUID().replaceAll('-', '')} ${name.trim()}`,
      has_passphrase: encrypted,
      local,
    }
    keys = [...keys, key].sort((a, b) => a.name.localeCompare(b.name))
    return structuredClone(key)
  },
  async copyId(host, key, accept, useIt) {
    need()
    await delay()
    const h = hosts.find((x) => x.id === host) ?? fail(`no host ${host}`)
    if (!keys.some((k) => k.id === key)) fail(`no key ${key}`)
    for (const hop of [...h.jump, h.id]) checkHostKey(hop, accept)
    const added = !copied.has(`${host}:${key}`)
    copied.add(`${host}:${key}`)
    if (useIt) h.own_key = key
    return added
  },
  async startTunnel(id, accept) {
    need()
    await delay()
    const t = tunnels.find((x) => x.id === id) ?? fail(`no tunnel ${id}`)
    if (running.has(id)) fail('the tunnel is already running')
    checkHostKey(t.host, accept)
    running.set(id, status(id))
    return structuredClone(running.get(id)!)
  },
  async openTerminal(host, accept, _cols, _rows, onEvent) {
    need()
    const h = effective(hosts.find((x) => x.id === host) ?? fail(`no host ${host}`))
    const say = (step: string, detail = '', hop = h.name) => logStep(host, { at: Date.now(), host: hop, step, detail })
    say('start', [...h.jump.map((j) => hosts.find((x) => x.id === j)?.name ?? j), h.name].join(' → '), '')
    say('resolve', `${h.address}:${h.port ?? 22}`)
    await delay()
    // Tests slow it down to see the steps shown meanwhile.
    const slow = (globalThis as { __mockConnectDelay?: number }).__mockConnectDelay
    if (slow) await new Promise((r) => setTimeout(r, slow))
    // Tests take the network away (`__mockOffline`): connecting fails as an unreachable host does.
    if ((globalThis as { __mockOffline?: boolean }).__mockOffline) {
      say('failed', 'Network is unreachable', '')
      fail('Network is unreachable', { code: 'ssh' })
    }
    say('tcp', `${h.address}:${h.port ?? 22}`)
    try {
      for (const hop of [...h.jump, h.id]) checkHostKey(hop, accept)
    } catch (e) {
      say((e as ApiError).code === 'host_key_changed' ? 'key_changed' : 'key_unknown', (e as ApiError).fingerprint ?? '')
      say('failed', (e as ApiError).message, '')
      throw e
    }
    say('key_known', 'SHA256:mock')
    say('auth_key', 'ssh-ed25519')
    say('auth_ok', 'ssh-ed25519')
    say('ready', '', '')
    const id = ++lastTerm
    const prompt = `\x1b[1;32m${h.user ?? 'user'}@${h.name}\x1b[0m:\x1b[1;34m~\x1b[0m$ `
    terms.set(id, { host: h, line: '', prompt, onEvent })
    // Tests print into the terminal opened last.
    ;(globalThis as { __mockTermPrint?: (text: string) => void }).__mockTermPrint = (text) => onEvent({ type: 'data', bytes: encode(text) })
    setTimeout(() => onEvent({ type: 'data', bytes: encode(`Linux ${h.name} 6.12.0-28-amd64 x86_64\r\n\r\n${prompt}`) }), 30)
    return id
  },
  async localShellHistory() {
    return [['.bash_history', 'git status\nnpm run dev\n']]
  },
  async openLocalTerminal(_cols, _rows, onEvent) {
    need()
    await delay()
    const id = ++lastTerm
    const h = { ...hosts[0], name: 'laptop', user: 'me' }
    const prompt = `\x1b[1;32mme@laptop\x1b[0m:\x1b[1;34m~\x1b[0m$ `
    terms.set(id, { host: h, line: '', prompt, onEvent, local: true })
    // As ConPTY starts: win32-input-mode on, and a question the terminal answers (device attributes).
    setTimeout(() => onEvent({ type: 'data', bytes: encode('\x1b[?9001h\x1b[c' + prompt) }), 30)
    return id
  },
  async writeTerminal(id, data) {
    const gw = globalThis as { __mockTermWrites?: Array<{ id: number; text: string }> }
    gw.__mockTermWrites ??= []
    gw.__mockTermWrites.push({ id, text: data })
    const t = terms.get(id) ?? fail(`no terminal ${id}`)
    // A local terminal (ConPTY): whole key events give their character (key down only); answers dropped.
    if (t.local && /_/.test(data)) (globalThis as { keyEvents?: string[] }).keyEvents = [...((globalThis as { keyEvents?: string[] }).keyEvents ?? []), data]
    if (t.local) data = data.replace(/\x1b\[\d+;\d+;(\d+);([01]);\d+;\d+_/g, (_, uc, down) => (down === '1' ? String.fromCharCode(+uc) : '')).replace(/\x1b\[[?>]?[\d;]*c/g, '')
    let out = ''
    // A shell takes Enter as `\r` (the keyboard) or `\n` (a command the app types).
    data = data.replace(/\r?\n/g, '\r')
    // A shell that asked for bracketed paste (`bracketed`) takes a paste whole: its lines wait.
    if (t.bracketed && /\x1b\[200~/.test(data)) {
      const pasted = data.replace(/\x1b\[20[01]~/g, '')
      t.line += pasted.replace(/\r/g, '\n')
      return t.onEvent({ type: 'data', bytes: encode(pasted.replace(/\r/g, '\r\n> ')) })
    }
    for (const ch of [...data]) {
      if (t.noEcho) {
        // A password prompt: nothing typed is shown.
        if (ch === '\r') {
          t.noEcho = false
          t.line = ''
          out += '\r\npasswd: password updated successfully\r\n' + t.prompt
        }
        continue
      }
      if (ch === '\r') {
        const cmd = t.line.trim()
        t.line = ''
        if (cmd === 'passwd') {
          t.noEcho = true
          out += '\r\nNew password: '
          continue
        }
        if (cmd === 'tmux' || /^tmux (?:-T \S+ )?attach/.test(cmd)) {
          // Like tmux: the alternate screen with a scroll region and mouse reporting on.
          const target = cmd.match(/-t '([^']+)'/)?.[1] ?? ''
          // `tmux attach` as tmux starts by default: mouse off (the bare `tmux` test command turns it on).
          const mouse = cmd === 'tmux' ? '\x1b[?1000h\x1b[?1006h' : ''
          out += `\x1b[?1049h\x1b[H\x1b[2J\x1b[1;20r${mouse}TMUX-SCREEN ${target}\r\n`
          continue
        }
        // Shells for the paste tests: busybox ash (OpenWrt) drops what was typed ahead while a
        // command runs; bash asks for bracketed paste.
        if (cmd === 'ash' || cmd === 'bracketed') {
          if (cmd === 'ash') t.dropsAhead = true
          else t.bracketed = true
          out += '\r\n' + (cmd === 'bracketed' ? '\x1b[?2004h' : '') + t.prompt
          continue
        }
        if (cmd === 'drop') {
          // The network goes away: no exit status.
          terms.delete(id)
          return t.onEvent({ type: 'closed', exit: null })
        }
        if (cmd === 'exit') {
          terms.delete(id)
          t.onEvent({ type: 'data', bytes: encode(out + '\r\nlogout\r\n') })
          return t.onEvent({ type: 'closed', exit: 0 })
        }
        out += '\r\n' + shell(cmd, t.host) + t.prompt
        if (t.dropsAhead) {
          ;((globalThis as { __mockRan?: string[] }).__mockRan ??= []).push(cmd)
          break
        }
      } else if (ch === '\x7f') {
        if (t.line) out += '\b \b'
        t.line = t.line.slice(0, -1)
      } else if (ch === '\x03') {
        t.line = ''
        out += '^C\r\n' + t.prompt
      } else if (ch >= ' ') {
        t.line += ch
        out += ch
      }
    }
    if (out) t.onEvent({ type: 'data', bytes: encode(out) })
  },
  async resizeTerminal(id) {
    if (!terms.has(id)) fail(`no terminal ${id}`)
  },
  async closeTerminal(id) {
    // An ACP chat keeps its connection after the terminal it came from (the core's `detached_sessions`).
    if (!acpTerms.has(id)) terms.delete(id)
  },
  async stopTunnel(id) {
    need()
    await delay()
    running.delete(id)
  },
  async tunnelStatus() {
    need()
    // Some traffic, so the counters move in the preview.
    for (const s of running.values()) {
      if (s.active === 0) continue
      s.sent += Math.floor(Math.random() * 40_000)
      s.received += Math.floor(Math.random() * 400_000)
    }
    return structuredClone([...running.values()].sort((a, b) => a.id.localeCompare(b.id)))
  },
  async openFiles(host, accept) {
    need()
    await delay()
    const h = hosts.find((x) => x.id === host) ?? fail(`no host ${host}`)
    for (const hop of [...h.jump, h.id]) checkHostKey(hop, accept)
    const id = ++lastConn
    conns.set(id, h)
    return { id, home: remoteHome(effective(h)) }
  },
  async listFiles(id, dir) {
    need()
    await delay()
    if (!conns.has(id)) fail(`no file connection ${id}`)
    return listOf(remoteFs, dir)
  },
  // Android's storage access: not given until asked (the settings page says yes at once here).
  async storageAccess(ask) {
    if (ask) vault.storage = true
    return vault.storage
  },
  async listLocal(dir) {
    await delay()
    const path = dir ?? LOCAL_HOME
    return { path, entries: listOf(localFs, path) }
  },
  async searchFiles(id, dir, pattern, regex) {
    need()
    await delay()
    if (!conns.has(id)) fail(`no file connection ${id}`)
    if (!pattern) fail('nothing to search for')
    const re = regex ? new RegExp(pattern) : null
    const prefix = dir.endsWith('/') ? dir : dir + '/'
    const matches = [...remoteFs]
      .filter(([p, n]) => p.startsWith(prefix) && n.content !== undefined)
      .flatMap(([p, n]) =>
        n.content!.split('\n').flatMap((text, i) => ((re ? re.test(text) : text.includes(pattern)) ? [{ path: p, line: i + 1, text }] : [])),
      )
    return { matches: matches.slice(0, 200), truncated: matches.length > 200 }
  },
  async mkdir(id, path) {
    const fs = fsOf(id)
    if (fs.has(path)) fail(`${path}: file exists`, { code: 'ssh' })
    put(fs, path, { kind: 'dir' })
  },
  async removeFile(id, path) {
    const fs = fsOf(id)
    const n = fs.get(path) ?? fail(`${path}: no such file`, { code: 'ssh' })
    if (n.kind === 'dir' && listOf(fs, path).length) fail(`${path}: directory not empty`, { code: 'ssh' })
    fs.delete(path)
  },
  async renameFile(id, from, to, replace) {
    const fs = fsOf(id)
    if (!fs.has(from)) fail(`${from}: no such file`, { code: 'ssh' })
    if (fs.has(to) && !replace) fail(`${to} already exists`)
    for (const [p, n] of [...fs]) {
      if (p === from || p.startsWith(from + '/')) {
        fs.delete(p)
        fs.set(to + p.slice(from.length), n)
      }
    }
  },
  async chmodFile(id, path, mode) {
    const n = fsOf(id).get(path) ?? fail(`${path}: no such file`, { code: 'ssh' })
    n.mode = mode & 0o7777
  },
  async scratchPath(name) {
    const path = `/tmp/omnimea-open/${++scratch}/${name}`
    put(localFs, path, { kind: 'file', content: '' })
    localFs.delete(path)
    return path
  },
  async setWindowTheme() {},
  async openLocal(path) {
    if (!localFs.has(path)) fail(`${path} does not exist`)
    openedLocally.push(path)
  },
  async openUrl(url) {
    const g = globalThis as { __mockOpenedUrls?: string[] }
    g.__mockOpenedUrls ??= []
    g.__mockOpenedUrls.push(url)
  },
  async download(id, remote, local, transfer, onProgress) {
    need()
    if (!conns.has(id)) fail(`no file connection ${id}`)
    await copyNode(remoteFs, remote, localFs, local, transfer, onProgress)
  },
  async upload(id, local, remote, transfer, onProgress) {
    need()
    if (!conns.has(id)) fail(`no file connection ${id}`)
    await copyNode(localFs, local, remoteFs, remote, transfer, onProgress)
  },
  async copyBetween(from, path, to, dest, transfer, onProgress) {
    need()
    if (!conns.has(from) || !conns.has(to)) fail('no file connection')
    await copyNode(remoteFs, path, remoteFs, dest, transfer, onProgress)
  },
  async copyTree(from, path, to, dest, transfer, onProgress) {
    if (from === null && to === null) fail('both sides are this computer')
    const [a, b] = [fsOf(from), fsOf(to)]
    const root = a.get(path) ?? fail(`${path}: no such file`, { code: 'ssh' })
    if (root.kind === 'file') {
      await copyNode(a, path, b, dest, transfer, onProgress)
      return { files: 1, folders: 0, skipped: [] }
    }
    if (b.get(dest)?.kind === 'file') fail(`${dest}: not a directory`, { code: 'ssh' })
    if (!b.has(parentOf(dest))) fail(`${parentOf(dest)}: no such directory`, { code: 'ssh' })
    // What is there when it starts (a copy into itself ends).
    const under = [...a].filter(([p]) => p.startsWith(`${path}/`))
    const total = under.reduce((s, [, n]) => s + (n.kind === 'file' ? n.size : 0), 0)
    for (let i = 1; i <= 8; i++) {
      await new Promise((r) => setTimeout(r, 40))
      if (cancelled.delete(transfer)) fail('the transfer was cancelled', { code: 'cancelled' })
      onProgress(Math.round((total * i) / 8), total)
    }
    if (!b.has(dest)) b.set(dest, { ...root, mtime: Math.floor(Date.now() / 1000) })
    for (const [p, n] of under) if (n.kind === 'file' || !b.has(dest + p.slice(path.length))) b.set(dest + p.slice(path.length), { ...n })
    return { files: under.filter(([, n]) => n.kind === 'file').length, folders: 1 + under.filter(([, n]) => n.kind === 'dir').length, skipped: [] }
  },
  async cancelTransfer(transfer) {
    cancelled.add(transfer)
  },
  // A browser gives dropped files no paths: the UI test plays a drag through __mockFileDrag.
  async onFileDrop(handler) {
    const g = globalThis as { __mockFileDrag?: Set<typeof handler> }
    g.__mockFileDrag ??= new Set()
    g.__mockFileDrag.add(handler)
    return () => void g.__mockFileDrag!.delete(handler)
  },
  async readText(id, path, encoding = 'UTF-8') {
    need()
    await delay()
    if (!conns.has(id)) fail(`no file connection ${id}`)
    const n = fileNode(remoteFs, path)
    const enc = canonical(encoding)
    if (n.content === undefined || (n.encoding ?? 'UTF-8') !== enc) fail(`${path} is not ${enc} text`, { code: 'not_text' })
    return { content: n.content!, hash: mockHash(n.content!), encoding: enc }
  },
  async readHistory(id, path) {
    need()
    await delay()
    if (!conns.has(id)) fail(`no file connection ${id}`)
    const n = fileNode(remoteFs, path)
    if (n.content === undefined) fail(`${path} is not a file`)
    return n.content!
  },
  async saveText(id, path, content, hash, encoding = 'UTF-8', sudo) {
    const enc = canonical(encoding)
    // windows-1251 has Cyrillic and Latin, not emoji or CJK.
    if (enc !== 'UTF-8' && /[^\u0000-\u04ff\u2010-\u203a\u2116]/u.test(content)) fail(`some characters cannot be written in ${enc}`)
    need()
    await delay()
    if (!conns.has(id)) fail(`no file connection ${id}`)
    const n = remoteFs.get(path)
    if (n && mockHash(n.content ?? '') !== hash) fail(`${path} changed on the server since it was opened; nothing was written`, { code: 'changed' })
    // Files under /etc belong to root: the login needs sudo there.
    if (path.startsWith('/etc/') && sudo === undefined) fail(`${path}: permission denied`, { code: 'permission_denied' })
    put(remoteFs, path, { kind: 'file', content, mode: n?.mode ?? 0o644, encoding: enc })
    if (n?.content) versions.push({ id: crypto.randomUUID(), host: conns.get(id)!.id, path, content: n.content, saved_at: Date.now() })
    return mockHash(content)
  },
  async closeFiles(id) {
    conns.delete(id)
  },
  // The encrypted agent file of this device: kept in sessionStorage, so it outlasts a reload as a
  // file does (tests read it as __mockAgentData).
  async agentData() {
    need()
    return mockAgentFile()
  },
  async setAgentData(data) {
    need()
    sessionStorage.setItem(MOCK_AGENT_FILE, JSON.stringify(data))
  },
  async history(host) {
    need()
    return [...(commandHistory.get(host) ?? ['sudo systemctl status nginx', 'tail -f /var/log/syslog'])]
  },
  async addHistory(host, command) {
    need()
    if (!command.trim() || command.startsWith(' ')) return
    const h = (commandHistory.get(host) ?? []).filter((c) => c !== command)
    commandHistory.set(host, [...h, command].slice(-500))
  },
  async fileVersions(host, path) {
    need()
    return versions
      .filter((v) => v.host === host && v.path === path)
      .map((v) => ({ id: v.id, saved_at: v.saved_at, size: v.content.length }))
      .reverse()
  },
  async fileVersion(id) {
    need()
    return (versions.find((v) => v.id === id) ?? fail(`no file version ${id}`)).content
  },
  async tmuxList(id) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return []
    // A slow host (the UI test chooses while the list is on its way).
    const slow = (globalThis as { __mockTmuxListDelay?: number }).__mockTmuxListDelay
    if (slow) await new Promise((r) => setTimeout(r, slow))
    const g = globalThis as { __mockSpawnedPanes?: TmuxPane[] }
    return [...mockTmuxPanes(), ...(g.__mockSpawnedPanes ?? [])]
      .filter((p) => !mockKilledSessions.has(p.pane_id.startsWith('hc:') ? p.pane_id : p.session_id))
      .map((p) => (mockRenamedSessions.has(p.session_id) ? { ...p, session_name: mockRenamedSessions.get(p.session_id)! } : p))
  },
  async tmuxCapture(id, paneId) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const quick = mockQuickRuns.get(paneId)
    if (quick) return mockQuickCapture(paneId, quick)
    const g = globalThis as { __mockSpawnedPanes?: TmuxPane[] }
    const allPanes = [...mockTmuxPanes(), ...(g.__mockSpawnedPanes ?? [])]
    const pane = allPanes.find((p) => p.pane_id === paneId) ?? allPanes[0]
    // Tests put a real screen into a pane (`__mockPaneContent[paneId]`, `'*'` for any), e.g. one recorded on a device.
    const shown = (globalThis as { __mockPaneContent?: Record<string, string> }).__mockPaneContent
    const given = shown?.[pane.pane_id] ?? shown?.['*']
    const content = given ?? mockTmuxContent.get(pane.pane_id) ?? defaultMockTranscript(pane)
    const busy = mockTmuxBusy.has(pane.pane_id)
    return {
      pane_id: pane.pane_id,
      cwd: pane.cwd,
      current_command: pane.current_command,
      pane_title: pane.pane_title,
      content,
      hash: mockHash(content + (busy ? ':1' : ':0')),
      agent: pane.agent,
      agent_label: pane.agent_label,
      busy,
      state: busy ? 'working' : (pane.state ?? 'idle'),
      state_source: pane.state_source ?? 'manifest',
      state_reason: pane.state_reason ?? null,
      interactive_tui: pane.interactive_tui ?? null,
      usage: {
        model: pane.agent === 'codex' ? 'GPT-5.3 Codex' : pane.agent === 'antigravity' ? 'Gemini 4 Neon · high' : 'Claude Sonnet 4',
        context_pct: pane.agent === 'codex' ? 28 : 42,
        context_detail: pane.agent === 'codex' ? '56k / 200k' : '84k / 200k',
        limit_5h_pct: 69,
        limit_5h_detail: '69%',
        limit_weekly_pct: 86,
        limit_weekly_detail: '86%',
      },
    } satisfies PaneCapture
  },
  async tmuxSend(id, paneId, text, submit) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const g = globalThis as { __mockTmuxSent?: Array<{ paneId: string; text: string; submit: boolean }> }
    g.__mockTmuxSent ??= []
    g.__mockTmuxSent.push({ paneId, text, submit })
    const pane = mockTmuxPanes().find((p) => p.pane_id === paneId) ?? mockTmuxPanes()[0]
    const prev = mockTmuxContent.get(pane.pane_id) ?? defaultMockTranscript(pane)
    const indented = text
      .split('\n')
      .map((l, idx) => (idx === 0 ? `❯ ${l}` : `  ${l}`))
      .join('\n')
    mockTmuxContent.set(pane.pane_id, `${prev}\n${indented}\n⠋ Working on your request...\n(esc to interrupt)`)
    mockTmuxBusy.add(pane.pane_id)
    setTimeout(() => {
      const cur = mockTmuxContent.get(pane.pane_id) ?? ''
      const stripped = cur.replace(/\n⠋ Working on your request\.\.\.\n\(esc to interrupt\)$/, '')
      const reply = [
        `⏺ Bash(git status --short)`,
        `  ⎿  M crates/sb-core/src/tmux.rs`,
        `     M app/src/components/AgentChat.svelte`,
        `⏺ Got it! Processed your prompt (${text.split('\n').length} line(s)).`,
        `Updated [docs/PLAN.md](file://${pane.cwd}/docs/PLAN.md) and checked \`src/main.rs\`.`,
        `Artifact PDF: ${pane.cwd}/reports/architecture.pdf`,
        ``,
        `────────────────────────────────────────`,
        `❯ `,
      ].join('\n')
      mockTmuxContent.set(pane.pane_id, `${stripped}\n${reply}`)
      mockTmuxBusy.delete(pane.pane_id)
    }, 120)
  },
  async quickRun(id, req) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return fail(`no SSH terminal ${id}`)
    if (!req.command.trim()) return fail('invalid quick action command')
    const paneId = `%${900 + mockQuickRuns.size + 1}`
    mockQuickRuns.set(paneId, { ...req, polls: 0, stopped: false })
    const g = globalThis as { __mockQuickRuns?: Array<QuickRunReq & { paneId: string }> }
    g.__mockQuickRuns ??= []
    g.__mockQuickRuns.push({ ...req, paneId })
    return { pane_id: paneId, session_name: 'omnimea-actions', window_index: mockQuickRuns.size, window_name: 'qa-mock' }
  },
  async quickClose(id, paneId) {
    need()
    if (!paneId.startsWith('%')) fail(`invalid tmux pane: ${paneId}`)
    if (mockQuickRuns.has(paneId)) mockQuickRuns.delete(paneId)
    else if (mockTmuxPanes().some((p) => p.pane_id === paneId)) fail('not a quick action pane')
    const g = globalThis as { __mockQuickClosed?: string[] }
    g.__mockQuickClosed ??= []
    g.__mockQuickClosed.push(paneId)
  },
  async tmuxSendKey(id, paneId, key) {
    const quick = mockQuickRuns.get(paneId)
    if (quick && key === 'C-c') quick.stopped = true
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const g = globalThis as { __mockTmuxKeys?: Array<{ paneId: string; key: string }> }
    g.__mockTmuxKeys ??= []
    g.__mockTmuxKeys.push({ paneId, key })
    if (key === 'C-c' || key === 'Escape') mockTmuxBusy.delete(paneId)
  },
  async tmuxSendKeys(id, paneId, keys) {
    // Called unbound (api/index.ts wraps each method): no `this` here.
    for (const k of keys) await mockBackend.tmuxSendKey(id, paneId, k)
  },
  async tmuxProbeAgent(_id, _paneId, agent, _cwd, modelHint) {
    need()
    // Tests: the host does not answer.
    if ((globalThis as { __mockProbeFail?: boolean }).__mockProbeFail) fail('no answer')
    const isCodex = agent === 'codex'
    return {
      usage: {
        model: modelHint || (isCodex ? 'GPT-5.3 Codex' : 'Gemini 4 Neon · high'),
        context_pct: isCodex ? 28 : 18,
        context_detail: isCodex ? '56k / 200k' : '179k / 1M',
        limit_5h_pct: 73,
        limit_5h_detail: '73% · ↻ 12-09 13:59',
        limit_weekly_pct: 69,
        limit_weekly_detail: '69% · ↻ 12-14 16:45',
      },
      models: isCodex
        ? [
            { id: 'gpt-5.3-codex', label: 'GPT-5.3 Codex' },
            { id: 'gpt-5', label: 'GPT-5' },
          ]
        : [
            { id: 'gemini-4-neon-low', label: 'Gemini 4 Neon (Low)' },
            { id: 'gemini-4-neon-medium', label: 'Gemini 4 Neon (Medium)' },
            { id: 'gemini-4-neon-high', label: 'Gemini 4 Neon (High)' },
            { id: 'gemini-4-carbon-medium', label: 'Gemini 4 Carbon (Medium)' },
            { id: 'gemini-4-carbon-high', label: 'Gemini 4 Carbon (High)' },
            { id: 'claude-opus-5-5-medium', label: 'Claude Opus 5.5 (Medium)' },
            { id: 'claude-opus-5-5-high', label: 'Claude Opus 5.5 (High)' },
            { id: 'claude-sonnet-5-5-high', label: 'Claude Sonnet 5.5 (High)' },
          ],
    }
  },
  async tmuxUploadChunk(id, cwd, filename, remotePath, dataB64) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return fail(`no SSH terminal ${id}`)
    const safe = filename.replace(/[^A-Za-z0-9._-]/g, '_') || 'attachment.bin'
    const dir = `${(cwd || '/tmp').replace(/\/+$/, '')}/.omnimea-uploads`
    const target = remotePath || `${dir}/${Date.now()}-${safe}`
    const prev = remoteFs.get(target)?.content ?? ''
    let chunkTxt = ''
    try {
      chunkTxt = atob(dataB64)
    } catch {
      chunkTxt = dataB64
    }
    put(remoteFs, target, { kind: 'file', content: prev + chunkTxt, size: prev.length + chunkTxt.length })
    return target
  },
  async tmuxUploadBytes(id, cwd, filename, bytes) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const baseDir = (cwd || '/tmp').replace(/\/+$/, '') + '/.omnimea-uploads'
    const safe = filename.replace(/[^A-Za-z0-9._-]/g, '_') || 'upload.bin'
    const remote = `${baseDir}/${Date.now()}-${safe}`
    put(remoteFs, baseDir, { kind: 'dir' })
    put(remoteFs, remote, { kind: 'file', size: bytes.length, content: undefined })
    return remote
  },
  async tmuxUploadLocal(id, cwd, localPath) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const name = localPath.split(/[\\/]/).pop() ?? 'upload.bin'
    const baseDir = (cwd || '/tmp').replace(/\/+$/, '') + '/.omnimea-uploads'
    const remote = `${baseDir}/${Date.now()}-${name.replace(/[^A-Za-z0-9._-]/g, '_')}`
    put(remoteFs, baseDir, { kind: 'dir' })
    put(remoteFs, remote, { kind: 'file', size: 2048 })
    return remote
  },
  async tmuxPickFiles() {
    return []
  },
  async tmuxListDir(id, dir) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    seedMockWorkspace()
    return listOf(remoteFs, dir || '/home/alice/project')
  },
  async tmuxReadFile(id, path) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return fail(`no SSH terminal ${id}`)
    seedMockWorkspace()
    const n = remoteFs.get(path)
    if (!n || n.kind !== 'file') return fail(`${path}: no such file`, { code: 'ssh' })
    if (n.content === undefined) return fail(`${path} appears to be a binary file`, { code: 'not_text' })
    return { content: n.content, hash: mockHash(n.content), encoding: 'UTF-8' }
  },
  async tmuxDownloadFile(id, remote, local) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return fail(`no SSH terminal ${id}`)
    seedMockWorkspace()
    const n = remoteFs.get(remote)
    if (!n || n.kind !== 'file') return fail(`${remote}: no such file`, { code: 'ssh' })
    put(localFs, local, { kind: 'file', size: n.size ?? 1024, content: n.content })
  },
  async tmuxRepoInfo(id, dir) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return fail(`no SSH terminal ${id}`)
    const root = dir || '/home/alice/project'
    return {
      is_repo: true,
      root,
      current_branch: 'main',
      branches: ['main', 'feat/inbox', 'fix/parser'],
      worktrees: [{ path: root, branch: 'main', head: 'abc1234' }],
      setup_script_path: `${root}/.omnimea-setup.sh`,
      setup_script_preview: '#!/bin/sh\ncp ../.env .env\npnpm install --frozen-lockfile\n',
    }
  },
  async tmuxSpawn(id, req) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return fail(`no SSH terminal ${id}`)
    const created: TmuxPane = {
      session_id: '$9',
      session_name: req.session_name,
      window_index: 0,
      window_name: req.agent,
      pane_id: `%9${Math.floor(Math.random() * 90 + 10)}`,
      pane_index: 0,
      pane_pid: 9001,
      pane_title: req.session_name,
      current_command: req.agent,
      cwd: req.create_worktree ? `${req.dir}-wt-${req.branch_name.replace(/[^a-zA-Z0-9_-]/g, '-')}` : req.dir,
      width: 100,
      height: 36,
      active: true,
      attached: false,
      agent: req.agent,
      agent_label: req.agent === 'antigravity' ? 'Antigravity CLI' : req.agent === 'claude' ? 'Claude Code' : req.agent === 'codex' ? 'Codex CLI' : req.agent,
      agent_command: req.agent,
      state: req.initial_prompt ? 'working' : 'idle',
      state_source: 'heuristic',
      state_reason: null,
      preview: req.initial_prompt || 'Ready',
      interactive_tui: null,
    }
    const g = globalThis as { __mockSpawnedPanes?: TmuxPane[] }
    g.__mockSpawnedPanes ??= []
    g.__mockSpawnedPanes.push(created)
    return created
  },
  async gitCreateCheckpoint(_id, _dir, sessionName, label) {
    need()
    const g = globalThis as { __mockCheckpoints?: GitCheckpoint[] }
    g.__mockCheckpoints ??= []
    const ts = Math.floor(Date.now() / 1000)
    const slug = (label || 'snapshot').toLowerCase().replace(/[^a-z0-9_-]+/g, '-')
    const cp: GitCheckpoint = {
      ref_name: `refs/omnimea/checkpoints/${sessionName || 'claude-dev'}/${ts}_${slug}`,
      label: label || 'Snapshot',
      created_at: ts,
      short_sha: Math.random().toString(16).slice(2, 9),
      branch: 'main',
      summary: '2 files changed, 14 insertions(+)',
    }
    g.__mockCheckpoints.unshift(cp)
    return cp
  },
  async gitListCheckpoints(_id, _dir, _sessionName) {
    need()
    const g = globalThis as { __mockCheckpoints?: GitCheckpoint[] }
    g.__mockCheckpoints ??= [
      {
        ref_name: 'refs/omnimea/checkpoints/claude-dev/1796830000_before-auth',
        label: 'before auth',
        created_at: 1796830000,
        short_sha: 'a1b2c3d',
        branch: 'main',
        summary: '1 file changed, 4 insertions(+)',
      },
    ]
    return [...g.__mockCheckpoints]
  },
  async gitRestoreCheckpoint(id, dir, sessionName, refName) {
    need()
    const g = globalThis as { __mockRestoredRef?: string }
    g.__mockRestoredRef = refName
    return mockBackend.gitCreateCheckpoint(id, dir, sessionName, 'backup-before-restore')
  },
  async tmuxHandoff(id, req) {
    need()
    const created = await mockBackend.tmuxSpawn(id, {
      session_name: req.target_session || `${req.target_agent}-handoff`,
      dir: req.dir,
      agent: req.target_agent,
      create_worktree: false,
      branch_name: '',
      base_branch: '',
      run_setup_script: false,
      initial_prompt: `Continue task handed off from ${req.source_session}`,
    })
    return created
  },
  async acpListSessions(_id, agent, cwd) {
    need()
    if (agent !== 'antigravity') return []
    return [
      // Listed oldest first, as an agent may: the app shows the newest first.
      {
        session_id: 'acp-saved-000',
        cwd: '/home/alice/old',
        title: 'Old refactoring',
        can_rename: true,
        can_delete: true,
        updated_at: '2026-11-02T09:30:00Z',
        agent: 'antigravity',
        label: 'Antigravity CLI',
      },
      {
        session_id: 'acp-saved-001',
        cwd: cwd && cwd !== '~' ? cwd : '/home/alice/project',
        title: 'Overview of ACP Features',
        updated_at: '2026-12-10T06:00:00Z',
        agent: 'antigravity',
        label: 'Antigravity CLI',
      },
    ]
  },
  async acpDiscover(_id) {
    need()
    const more = (globalThis as { __mockAcpAvailable?: string[] }).__mockAcpAvailable ?? []
    const list: AcpAgentInfo[] = [
      { agent: 'antigravity', label: 'Antigravity CLI', command: 'agy acp', available: true },
      { agent: 'opencode', label: 'OpenCode', command: 'opencode acp', available: true },
      { agent: 'claude', label: 'Claude Code', command: 'claude-agent-acp', available: false, needs_node: true },
      { agent: 'codex', label: 'Codex CLI', command: 'codex-acp', available: false },
      { agent: 'qwen', label: 'Qwen Code', command: 'qwen --acp', available: true },
      { agent: 'copilot', label: 'GitHub Copilot CLI', command: 'copilot --acp', available: false, needs_node: true },
      { agent: 'goose', label: 'Goose', command: 'goose acp', available: false },
    ]
    return list.map((a) => (more.includes(a.agent) ? { ...a, available: true, needs_node: false } : a))
  },
  async acpStart(id, agent, cwd, open, onEvent) {
    need()
    acpTerms.add(id)
    const resumeSessionId = open.fork ? null : open.resume
    ;((globalThis as { __mockAcpOpens?: unknown[] }).__mockAcpOpens ??= []).push({ agent, cwd, ...open })
    // Tests slow it down to see what the app shows meanwhile.
    const slow = (globalThis as { __mockAcpStartDelay?: number }).__mockAcpStartDelay
    if (slow) await new Promise((r) => setTimeout(r, slow))
    const g = globalThis as {
      __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void>
      __mockAcpModels?: Map<number, string>
      __mockAcpEffort?: Map<number, string>
      __mockAcpSeq?: number
    }
    g.__mockAcpHandlers ??= new Map()
    g.__mockAcpModels ??= new Map()
    const acpId = (g.__mockAcpSeq = (g.__mockAcpSeq ?? 100) + 1)
    const sessionId = resumeSessionId || `acp-sess-${acpId}`
    // As the agent: a prompt is answered once (`turn_done`/`error`); `__mockAcpPrompting` has the
    // sessions whose prompt still waits for it. Updates can come with none (the agent's own work).
    const prompting = ((globalThis as { __mockAcpPrompting?: Set<number> }).__mockAcpPrompting ??= new Set())
    g.__mockAcpHandlers.set(acpId, (ev) => {
      if (ev.type === 'turn_done' || ev.type === 'error') prompting.delete(acpId)
      onEvent(ev)
    })
    g.__mockAcpModels.set(acpId, 'gemini-4-neon-medium')
    const models = [
      { id: 'gemini-4-neon-low', label: 'Gemini 4 Neon (Low)' },
      { id: 'gemini-4-neon-medium', label: 'Gemini 4 Neon (Medium)' },
      { id: 'gemini-4-neon-high', label: 'Gemini 4 Neon (High)' },
      { id: 'gemini-4-neon-max', label: 'Gemini 4 Neon (Max)' },
      { id: 'claude-sonnet-4-6', label: 'Claude Sonnet 4.6' },
    ]
    setTimeout(() => {
      if (resumeSessionId === 'acp-saved-001') {
        onEvent({ type: 'user_message_chunk', acp_id: acpId, text: 'Resumed user prompt from server' })
        onEvent({ type: 'message_chunk', acp_id: acpId, text: 'Resumed ACP reply from server history.' })
        onEvent({ type: 'session_title', acp_id: acpId, title: 'Overview of ACP Features' })
      }
      if (open.fork) {
        // The copy tells its conversation up to the place it was cut at.
        onEvent({ type: 'user_message_chunk', acp_id: acpId, text: `Copied from ${open.fork}` })
        onEvent({ type: 'message_chunk', acp_id: acpId, text: `Up to ${open.cursor ?? 'the end'}.` })
        onEvent({ type: 'cursor', acp_id: acpId, cursor: 'after:copy' })
      }
      if (agent === 'antigravity') ((globalThis as { __mockAgy?: Set<number> }).__mockAgy ??= new Set()).add(acpId)
      onEvent({ type: 'options', acp_id: acpId, options: agent === 'antigravity' ? mockAgyOptions() : mockOptions() })
      onEvent({
        type: 'features',
        acp_id: acpId,
        features: {
          version: '1.6.3', fork: true, image: true, title: true, dirs: open.dirs ?? [],
          sandbox: !!open.sandbox, skip_permissions: !!open.skip_permissions,
        },
      })
      onEvent({
        type: 'ready',
        acp_id: acpId,
        session_id: sessionId,
        agent,
        label: agent === 'opencode' ? 'OpenCode' : agent === 'gemini' ? 'Gemini CLI' : agent === 'claude' ? 'Claude Code' : 'Antigravity CLI',
        cwd,
        models,
        current_model: 'gemini-4-neon-medium',
        // Claude's adapter: an `effort` option beside the model (claude-agent-acp 0.117+).
        ...(agent === 'claude' ? { effort: mockEffort(g.__mockAcpEffort?.get(acpId) ?? 'medium') } : {}),
      })
      onEvent({ type: 'usage_update', acp_id: acpId, used: 18400, size: 1000000 })
      onEvent({ type: 'commands', acp_id: acpId, commands: mockCommands })
    }, 20)
    return { acp_id: acpId, session_id: sessionId, keep: `mock-keep-${acpId}` }
  },
  // Wake-ups and nudges kept "on the host" (tests read them back).
  async acpWakeSet(acpId, delay, _text) {
    need()
    const g = globalThis as { __mockWakes?: Map<string, number>; __mockWakeFail?: boolean }
    if (g.__mockWakeFail) fail('no timers on this host')
    const at = Math.floor(Date.now() / 1000) + delay
    ;(g.__mockWakes ??= new Map()).set(`acp:${acpId}`, at)
    return at
  },
  async acpWakeCancel(acpId) {
    need()
    ;(globalThis as { __mockWakes?: Map<string, number> }).__mockWakes?.delete(`acp:${acpId}`)
  },
  async acpWakeLeft(acpId) {
    need()
    const at = (globalThis as { __mockWakes?: Map<string, number> }).__mockWakes?.get(`acp:${acpId}`)
    return at === undefined ? null : Math.max(0, at - Math.floor(Date.now() / 1000))
  },
  async tmuxWakeSet(_id, paneId, delay, _text) {
    need()
    const g = globalThis as { __mockWakes?: Map<string, number> }
    const at = Math.floor(Date.now() / 1000) + delay
    ;(g.__mockWakes ??= new Map()).set(`pane:${paneId}`, at)
    return at
  },
  async tmuxWakeCancel(_id, paneId) {
    need()
    ;(globalThis as { __mockWakes?: Map<string, number> }).__mockWakes?.delete(`pane:${paneId}`)
  },
  async tmuxWakeLeft(_id, paneId) {
    need()
    const at = (globalThis as { __mockWakes?: Map<string, number> }).__mockWakes?.get(`pane:${paneId}`)
    return at === undefined ? null : Math.max(0, at - Math.floor(Date.now() / 1000))
  },
  async nudges(_id) {
    need()
    const g = globalThis as { __mockNudges?: { agent: AgentKind; times: string[]; prompt?: string | null }[] }
    return { nudges: [...(g.__mockNudges ?? [])], utc_offset_min: 180, cron: true, log: '', default_prompt: 'Reply with one word: ok' }
  },
  async setNudges(_id, agent, times, prompt) {
    need()
    const g = globalThis as { __mockNudges?: { agent: AgentKind; times: string[]; prompt?: string | null }[] }
    const was = (g.__mockNudges ?? []).find((n) => n.agent === agent)
    const rest = (g.__mockNudges ?? []).filter((n) => n.agent !== agent)
    const text = prompt === undefined ? was?.prompt : prompt.trim() || null
    g.__mockNudges = times.length || text ? [...rest, { agent, times: [...times].sort(), prompt: text }] : rest
  },
  async acpChangeSaved(_id, _agent, sessionId, title) {
    need()
    const g = globalThis as { __mockSavedFail?: string; __mockSavedChanges?: unknown[] }
    if (g.__mockSavedFail) fail(g.__mockSavedFail)
    ;(g.__mockSavedChanges ??= []).push([sessionId, title])
  },
  async acpSetTitle(acpId, title) {
    need()
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void> }
    g.__mockAcpHandlers?.get(acpId)?.({ type: 'session_title', acp_id: acpId, title })
  },
  async acpGoal(acpId, action) {
    need()
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void> }
    const goal = action === 'clear' ? null : { objective: 'Mock goal', status: 'paused' }
    g.__mockAcpHandlers?.get(acpId)?.({ type: 'goal', acp_id: acpId, goal })
  },
  async acpStopTask(acpId, taskId) {
    need()
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void> }
    g.__mockAcpHandlers?.get(acpId)?.({ type: 'task', acp_id: acpId, id: taskId, name: '', state: 'stopped' })
  },
  async localImage(_path) {
    return fail('no files here')
  },
  async acpPrompt(acpId, text, images) {
    need()
    ;((globalThis as { __mockAcpImages?: unknown[] }).__mockAcpImages ??= []).push(images.map((i) => [i.mime, i.data.length > 50]))
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void>; __mockAcpModels?: Map<number, string> }
    const cb = g.__mockAcpHandlers?.get(acpId)
    if (!cb) return
    ;((globalThis as { __mockAcpPrompting?: Set<number> }).__mockAcpPrompting ??= new Set()).add(acpId)
    ;((globalThis as { __mockAcpPrompts?: string[] }).__mockAcpPrompts ??= []).push(text)
    ;(globalThis as { __mockAcpLastPrompted?: number }).__mockAcpLastPrompted = acpId
    const low = text.toLowerCase()
    // As Claude's and Codex's adapters: the place before a prompt, but for the very first.
    const turn = ((globalThis as { __mockAcpTurns?: Map<number, number> }).__mockAcpTurns ??= new Map())
    turn.set(acpId, (turn.get(acpId) ?? 0) + 1)
    if (turn.get(acpId)! > 1) setTimeout(() => cb({ type: 'cursor', acp_id: acpId, cursor: `before:${turn.get(acpId)}` }), 5)
    if (text.startsWith('/goal ')) setTimeout(() => cb({ type: 'goal', acp_id: acpId, goal: { objective: text.slice(6), status: 'active' } }), 10)
    setTimeout(() => cb({ type: 'session_title', acp_id: acpId, title: text.slice(0, 32) }), 15)
    setTimeout(() => cb({ type: 'thought_chunk', acp_id: acpId, text: 'Inspecting workspace over ACP JSON-RPC...' }), 30)
    const tool = (id: string, f: Partial<Extract<AcpEvent, { type: 'tool_call' }>>) =>
      cb({ type: 'tool_call', acp_id: acpId, tool_call_id: id, title: null, kind: null, status: null, output: '', locations: [], ...f })
    if (low.includes('steps')) {
      // A turn with its steps coming one by one (the chat's timeline): plan, thinking, read, edit, run.
      const plan = (n: number) =>
        cb({ type: 'plan', acp_id: acpId, entries: ['Прочитать код', 'Исправить ошибку', 'Прогнать тесты'].map((content, i) => ({ content, priority: 'medium', status: i < n ? 'completed' : i === n ? 'in_progress' : 'pending' })) })
      const timers = ((globalThis as { __mockAcpTimers?: Map<number, number[]> }).__mockAcpTimers ??= new Map())
      timers.set(acpId, [])
      const at = (ms: number, f: () => void) => timers.get(acpId)!.push(setTimeout(f, ms) as unknown as number)
      at(20, () => plan(0))
      at(40, () => cb({ type: 'thought_chunk', acp_id: acpId, text: 'Нужно посмотреть, где падает сборка.\nНачну с main.rs.' }))
      at(80, () => tool('t-read', { title: 'Read src/main.rs', kind: 'read', status: 'in_progress', locations: ['/home/alice/project/src/main.rs:12'] }))
      at(700, () => tool('t-read', { status: 'completed', output: 'fn main() {}' }))
      at(720, () => plan(1))
      at(760, () => tool('t-edit', { title: 'Edit src/main.rs', kind: 'edit', status: 'completed', locations: ['/home/alice/project/src/main.rs'], output: '--- src/main.rs\n+++ src/main.rs\n@@ line 3 @@\n-let x = 1\n+let x = 2' }))
      at(800, () => plan(2))
      at(820, () => tool('t-run', { title: 'cargo test', kind: 'execute', status: 'failed', output: 'error: 1 test failed' }))
      at(860, () => tool('t-run2', { title: 'cargo test', kind: 'execute', status: 'completed', output: 'test result: ok. 12 passed' }))
      at(900, () => plan(3))
      at(920, () => cb({ type: 'message_chunk', acp_id: acpId, text: 'Готово: тесты проходят.' }))
      at(940, () => cb({ type: 'turn_done', acp_id: acpId, stop_reason: 'end_turn' }))
      return
    }
    setTimeout(() => tool('tc-1', { title: 'Read src/lib.rs', kind: 'read', status: 'completed', output: 'OK (42 lines)' }), 60)
    setTimeout(() => {
      if (low.includes('deploy') || low.includes('approve')) {
        cb({
          type: 'permission_request',
          acp_id: acpId,
          request_id: 'perm-1',
          title: 'Run cargo test --workspace',
          description: 'Execute workspace tests in /home/alice/project',
          options: [
            { option_id: 'allow_once', name: 'Allow once', kind: 'allow_once' },
            { option_id: 'reject_once', name: 'Deny', kind: 'reject_once' },
          ],
        })
      } else if (low.includes('question') || low.includes('вопрос') || low.includes('ask')) {
        const multi = low.includes('multi')
        cb({
          type: 'question',
          acp_id: acpId,
          request_id: 'q-1',
          questions: [
            {
              question: multi ? 'Какие платформы собрать?' : 'Какой цвет темы выбрать?',
              options: multi ? ['Android APK', 'Windows EXE', 'Linux AppImage'] : ['Тёмная (Recommended)', 'Светлая'],
              is_multi_select: multi,
            },
          ],
        })
        cb({ type: 'message_chunk', acp_id: acpId, text: 'Уточните выбор в карточке ниже, чтобы я продолжил.' })
        cb({ type: 'usage_update', acp_id: acpId, used: 24800, size: 1000000 })
        cb({ type: 'turn_done', acp_id: acpId, stop_reason: 'end_turn' })
      } else {
        const mdl = g.__mockAcpModels?.get(acpId) ?? 'gemini-4-neon-medium'
        cb({
          type: 'message_chunk',
          acp_id: acpId,
          text: [
            `ACP structured reply (${mdl}) to: **${text}**`,
            '',
            '- [x] Проверено ~~старое поведение~~ и обновлено',
            '- [ ] Открыть файл /home/alice/project/docs/PLAN.md в редакторе',
            '',
            '| Параметр | Значение |',
            '|---|---|',
            '| Режим | ACP JSON-RPC |',
          ].join('\n'),
        })
        cb({ type: 'usage_update', acp_id: acpId, used: 31200, size: 1000000 })
        cb({ type: 'cursor', acp_id: acpId, cursor: `after:${turn.get(acpId)}` })
        cb({ type: 'turn_done', acp_id: acpId, stop_reason: 'end_turn' })
      }
    }, 100)
  },
  async acpCancel(acpId) {
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void>; __mockAcpTimers?: Map<number, number[]>; __mockAcpCancels?: number }
    for (const id of g.__mockAcpTimers?.get(acpId) ?? []) clearTimeout(id)
    g.__mockAcpCancels = (g.__mockAcpCancels ?? 0) + 1
    // Only a prompt gets an answer: a stop of the agent's own work gets none, as with the real agent.
    if ((globalThis as { __mockAcpPrompting?: Set<number> }).__mockAcpPrompting?.has(acpId)) {
      g.__mockAcpHandlers?.get(acpId)?.({ type: 'turn_done', acp_id: acpId, stop_reason: 'cancelled' })
    }
  },
  async acpRespondPermission(acpId, _requestId, optionId) {
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void> }
    const cb = g.__mockAcpHandlers?.get(acpId)
    if (!cb) return
    setTimeout(() => {
      cb({ type: 'message_chunk', acp_id: acpId, text: optionId === 'allow_once' ? 'Permission approved — all tests passed!' : 'Action cancelled by user.' })
      cb({ type: 'turn_done', acp_id: acpId, stop_reason: 'end_turn' })
    }, 40)
  },
  async acpSetModel(acpId, modelId) {
    need()
    const g = globalThis as { __mockAcpModels?: Map<number, string>; __mockModelFail?: string }
    // A model the host's agent does not know (tests set the message the adapter gives).
    if (g.__mockModelFail) fail(g.__mockModelFail)
    g.__mockAcpModels ??= new Map()
    g.__mockAcpModels.set(acpId, modelId)
    return null
  },
  async acpSetEffort(acpId, level) {
    need()
    const g = globalThis as { __mockAcpEffort?: Map<number, string> }
    g.__mockAcpEffort ??= new Map()
    g.__mockAcpEffort.set(acpId, level)
    return mockEffort(level)
  },
  async acpSetOption(acpId, id, value) {
    need()
    const g = globalThis as { __mockAcpOptions?: Map<number, Record<string, string>> }
    const set = ((g.__mockAcpOptions ??= new Map()).get(acpId) ?? {}) as Record<string, string>
    set[id] = value
    g.__mockAcpOptions.set(acpId, set)
    if ((globalThis as { __mockAgy?: Set<number> }).__mockAgy?.has(acpId)) return mockAgyOptions(set.mode)
    return mockOptions(set.mode, set['fast-mode'])
  },
  async acpSteer(_acpId, text, _images) {
    need()
    const g = globalThis as { __mockSteered?: string[]; __mockSteerRefuse?: boolean }
    if (g.__mockSteerRefuse) return false
    ;(g.__mockSteered ??= []).push(text)
    return true
  },
  // Tests put an agent's own answer here; without one the limits come from `tmuxProbeAgent`.
  async acpQuota(_acpId) {
    need()
    return (globalThis as { __mockAcpQuota?: UsageMetrics }).__mockAcpQuota ?? null
  },
  async acpRunning(_id) {
    need()
    // Tests put agents "another device started" here.
    return [...((globalThis as { __mockAcpRunning?: RunningAcp[] }).__mockAcpRunning ?? [])]
  },
  async acpJoin(id, keep, _from, onEvent) {
    need()
    acpTerms.add(id)
    // As acpStart: the core keeps an ACP chat's connection after its terminal (`detached_sessions`).
    const g = globalThis as { __mockAcpRunning?: RunningAcp[]; __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void>; __mockAcpSeq?: number }
    const r = g.__mockAcpRunning?.find((x) => x.keep === keep) ?? fail('the agent is no longer running')
    r.here = true
    g.__mockAcpHandlers ??= new Map()
    const acpId = (g.__mockAcpSeq = (g.__mockAcpSeq ?? 100) + 1)
    const prompting = ((globalThis as { __mockAcpPrompting?: Set<number> }).__mockAcpPrompting ??= new Set())
    g.__mockAcpHandlers.set(acpId, (ev) => {
      if (ev.type === 'turn_done' || ev.type === 'error') prompting.delete(acpId)
      onEvent(ev)
    })
    // The conversation so far, as the other device had it, then Ready.
    setTimeout(() => {
      // A question the agent asked there and the PC answered (the message after it): not asked here.
      onEvent({ type: 'question', acp_id: acpId, request_id: 'toolu_pc_q', questions: [{ question: 'Old question from the PC?', options: ['Yes', 'No'], is_multi_select: false }] })
      onEvent({ type: 'user_message_chunk', acp_id: acpId, text: 'Asked on the other device' })
      onEvent({ type: 'message_chunk', acp_id: acpId, text: 'Answered there.' })
      onEvent({ type: 'other_turn_done', acp_id: acpId, stop_reason: 'end_turn' })
      onEvent({ type: 'ready', acp_id: acpId, session_id: r.session_id, agent: r.agent, label: r.label, cwd: r.cwd, models: [], current_model: null })
    }, 20)
    return { acp_id: acpId, session_id: r.session_id, keep }
  },
  async acpReattach(acpId, id) {
    need()
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void>; __mockAcpReattached?: number[] }
    if ((globalThis as { __mockOffline?: boolean }).__mockOffline) fail('Network is unreachable', { code: 'ssh' })
    if (!terms.has(id)) fail(`no SSH terminal ${id}`)
    const on = g.__mockAcpHandlers?.get(acpId) ?? fail('ACP session closed')
    ;(g.__mockAcpReattached ??= []).push(acpId)
    setTimeout(() => on({ type: 'attached', acp_id: acpId }), 20)
  },
  async connectionLog(hostId) {
    return [...(connLogs.get(hostId) ?? [])]
  },
  async acpClose(acpId) {
    ;((globalThis as { __mockAcpClosed?: number[] }).__mockAcpClosed ??= []).push(acpId)
    const g = globalThis as { __mockAcpHandlers?: Map<number, (ev: AcpEvent) => void>; __mockAcpModels?: Map<number, string> }
    g.__mockAcpHandlers?.delete(acpId)
    g.__mockAcpModels?.delete(acpId)
  },
  async tmuxKillSession(id, paneId) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const g = globalThis as { __mockSpawnedPanes?: TmuxPane[] }
    const pane = [...mockTmuxPanes(), ...(g.__mockSpawnedPanes ?? [])].find((p) => p.pane_id === paneId) ?? fail(`can't find pane: ${paneId}`)
    // herdr terminals share one session id: each ends alone.
    mockKilledSessions.add(pane.pane_id.startsWith('hc:') ? pane.pane_id : pane.session_id)
  },
  async tmuxRenameSession(id, paneId, name) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const n = name.trim()
    if (!n || n.length > 64 || /[:.]/.test(n) || n.startsWith('-')) fail(`invalid tmux session name: ${n}`)
    const g = globalThis as { __mockSpawnedPanes?: TmuxPane[] }
    const pane = [...mockTmuxPanes(), ...(g.__mockSpawnedPanes ?? [])].find((p) => p.pane_id === paneId) ?? fail(`can't find pane: ${paneId}`)
    mockRenamedSessions.set(pane.session_id, n)
  },
  async tmuxScroll(id, paneId, lines) {
    need()
    const t = terms.get(id)
    if (!t || t.local) fail(`no SSH terminal ${id}`)
    const g = globalThis as { __mockTmuxScroll?: Array<{ paneId: string; lines: number }> }
    g.__mockTmuxScroll ??= []
    g.__mockTmuxScroll.push({ paneId, lines })
    // An SSH round trip: scrolls that come meanwhile must wait and go together.
    await new Promise((r) => setTimeout(r, 150))
  },
  async tmuxFocusClient(id, sessionName, windowIndex, paneId, _cols, _rows) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return false
    const g = globalThis as { __mockFocusedClients?: Array<{ sessionName: string; windowIndex: number; paneId: string }> }
    g.__mockFocusedClients ??= []
    g.__mockFocusedClients.push({ sessionName, windowIndex, paneId })
    return true
  },
  async tmuxGitDiff(id, dir) {
    need()
    const t = terms.get(id)
    if (!t || t.local) return fail(`no SSH terminal ${id}`)
    return {
      is_repo: true,
      root: dir || '/home/alice/project',
      branch: 'main',
      files: [
        { path: 'src/auth.rs', status: 'M', additions: 4, deletions: 1, binary: false },
        { path: 'docs/PLAN.md', status: 'M', additions: 2, deletions: 0, binary: false },
      ],
      diff: [
        'diff --git a/src/auth.rs b/src/auth.rs',
        '--- a/src/auth.rs',
        '+++ b/src/auth.rs',
        '@@ -18,5 +18,8 @@ pub fn verify_token(tok: &str) -> bool {',
        '     if tok.is_empty() {',
        '-        return true;',
        '+        return false;',
        '     }',
        '+    // Strict constant-time token length check',
        '+    tok.len() >= 32',
        ' }',
        'diff --git a/docs/PLAN.md b/docs/PLAN.md',
        '--- a/docs/PLAN.md',
        '+++ b/docs/PLAN.md',
        '@@ -1,2 +1,4 @@',
        ' # Plan',
        '+## Phase 1',
        '+- Inbox & Git Diff inline comments',
      ].join('\n'),
      truncated: false,
    }
  },
  async notifyAgent(hostId, paneId, title, body, level) {
    const g = globalThis as { __mockNotifications?: Array<{ hostId: string; paneId: string; title: string; body: string; level: string }> }
    g.__mockNotifications ??= []
    g.__mockNotifications.push({ hostId, paneId, title, body, level })
  },
  async secureScreen(on) {
    ;(globalThis as { __mockSecure?: boolean }).__mockSecure = on
  },
}

let mockQuickStart = false
const mockTmuxContent = new Map<string, string>()
// Quick Action windows: the command "runs" for two polls, then prints the exit marker
// (exit 1 when the command mentions `fail`, 130 after Ctrl+C).
const mockQuickRuns = new Map<string, QuickRunReq & { polls: number; stopped: boolean }>()
function mockQuickCapture(paneId: string, q: QuickRunReq & { polls: number; stopped: boolean }): PaneCapture {
  q.polls++
  const fails = /fail/i.test(q.command)
  const lines = [`running ${q.command} in ${q.dir}`, 'test parser::markdown ... ok', 'test vault::merge ... ok']
  let exit: number | null = null
  if (q.stopped) {
    lines.push('^C')
    exit = 130
  } else if (q.polls >= 2) {
    if (fails) lines.push('test auth::token ... FAILED', '', 'failures:', '    auth::token: expected false, got true', 'test result: FAILED. 2 passed; 1 failed')
    else lines.push('test result: ok. 3 passed; 0 failed')
    exit = fails ? 1 : 0
  }
  if (exit !== null) lines.push('', `__OMNIMEA_ACTION_EXIT__=${exit}`, 'alice@mock:~/project$ ')
  const content = lines.join('\n')
  return {
    pane_id: paneId,
    cwd: q.dir,
    current_command: exit === null ? 'sh' : 'bash',
    pane_title: q.label,
    content,
    hash: String(content.length),
    agent: 'tmux',
    agent_label: 'Shell',
    busy: exit === null,
    state: 'idle',
    state_source: 'manifest',
    state_reason: null,
    interactive_tui: null,
    usage: null,
  } as PaneCapture
}
const mockTmuxBusy = new Set<string>()
let mockWorkspaceSeeded = false

function seedMockWorkspace() {
  if (mockWorkspaceSeeded) return
  mockWorkspaceSeeded = true
  put(remoteFs, '/home/alice/project', { kind: 'dir' })
  put(remoteFs, '/home/alice/project/docs', { kind: 'dir' })
  put(remoteFs, '/home/alice/project/src', { kind: 'dir' })
  put(remoteFs, '/home/alice/project/reports', { kind: 'dir' })
  put(remoteFs, '/home/alice/project/docs/PLAN.md', {
    kind: 'file',
    content: '# Omnimea Agent Plan\n\n- **Status:** Ready for review\n- **Module:** `src/main.rs`\n\n```rust\nfn main() {\n    println!("Omnimea Agent Chat");\n}\n```\n',
  })
  put(remoteFs, '/home/alice/project/src/main.rs', {
    kind: 'file',
    content: 'fn main() {\n    println!("Hello from Omnimea tmux agent!");\n}\n',
  })
  put(remoteFs, '/home/alice/project/tool.sh', { kind: 'file', content: undefined })
  put(remoteFs, '/home/alice/project/reports/architecture.pdf', {
    kind: 'file',
    size: 48_120,
    content: undefined,
  })
  put(remoteFs, '/home/alice/project/reports/preview.png', {
    kind: 'file',
    size: 19_400,
    content: undefined,
  })
}

const mockKilledSessions = new Set<string>()
const mockRenamedSessions = new Map<string, string>()

function mockTmuxPanes(): TmuxPane[] {
  seedMockWorkspace()
  return [
    {
      session_id: '$0',
      session_name: 'claude-dev',
      window_index: 0,
      window_name: 'claude',
      pane_id: '%0',
      pane_index: 0,
      pane_pid: 4102,
      pane_title: 'Claude Code',
      current_command: 'node',
      cwd: '/home/alice/project',
      width: 120,
      height: 40,
      active: true,
      attached: true,
      agent: 'claude',
      agent_label: 'Claude Code',
      agent_command: 'node /usr/local/bin/claude --model sonnet',
      state: 'blocked',
      state_source: 'manifest',
      state_reason: 'Permission prompt',
      preview: 'Allow editing src/auth.rs? (y/N)',
    },
    {
      session_id: '$1',
      session_name: 'codex-api',
      window_index: 0,
      window_name: 'codex',
      pane_id: '%1',
      pane_index: 0,
      pane_pid: 4215,
      pane_title: 'Codex CLI',
      current_command: 'node',
      cwd: '/home/alice/project',
      width: 120,
      height: 40,
      active: true,
      attached: false,
      agent: 'codex',
      agent_label: 'Codex CLI',
      agent_command: 'node /usr/local/bin/codex --full-auto',
      state: 'working',
      state_source: 'manifest',
      state_reason: 'Active spinner',
      preview: 'Running cargo test --workspace...', 
    },
    {
      session_id: '$2',
      session_name: 'agy-ops',
      window_index: 0,
      window_name: 'agy',
      pane_id: '%2',
      pane_index: 0,
      pane_pid: 4301,
      pane_title: 'Antigravity CLI',
      current_command: 'agy',
      cwd: '/home/alice/project',
      width: 120,
      height: 40,
      active: false,
      attached: false,
      agent: 'antigravity',
      agent_label: 'Antigravity CLI',
      agent_command: 'agy chat', state: 'done', state_source: 'manifest', state_reason: null, preview: 'All unit tests passed.',
    },
    {
      session_id: '$3',
      session_name: 'shell',
      window_index: 0,
      window_name: 'bash',
      pane_id: '%3',
      pane_index: 0,
      pane_pid: 4410,
      pane_title: 'alice@server',
      current_command: 'bash',
      cwd: '/home/alice/project',
      width: 120,
      height: 40,
      active: true,
      attached: false,
      agent: 'tmux',
      agent_label: 'tmux',
      agent_command: 'bash',
      state: 'idle',
      state_source: 'heuristic',
      state_reason: null,
      preview: 'alice@server:~/project$',
    },
    // A herdr-core terminal (`hc ls`): no renaming, ended with `hc kill`.
    {
      session_id: 'herdr',
      session_name: 'warehouse-1',
      window_index: 0,
      window_name: 'warehouse-1 / 1',
      pane_id: 'hc:t10',
      pane_index: 0,
      pane_pid: 4520,
      pane_title: '',
      current_command: 'bash',
      cwd: '/srv/warehouse-1',
      width: 120,
      height: 40,
      active: true,
      attached: false,
      agent: 'tmux',
      agent_label: 'tmux',
      agent_command: 'bash',
      state: 'idle',
      state_source: 'heuristic',
      state_reason: null,
      preview: 'root@vps:/srv/warehouse-1#',
    },
  ]
}

function defaultMockTranscript(pane: TmuxPane): string {
  if (pane.agent === 'codex') {
    return [
      `› Review src/main.rs and list open tasks`,
      `⏺ Read(src/main.rs)`,
      `  ⎿  1: fn main() { println!("Hello from Omnimea tmux agent!"); }`,
      `⏺ Reviewed \`src/main.rs\`. Everything compiles cleanly. See \`docs/PLAN.md\` for next milestones.`,
      `────────────────────────────────────────`,
      `› `,
    ].join('\n')
  }
  return [
    `❯ Summarize the project plan and show the entry point`,
    `⏺ Read(docs/PLAN.md)`,
    `  ⎿  # Omnimea Agent Plan`,
    `     - Status: Ready for review`,
    `     - Module: src/main.rs`,
    `⏺ Read(src/main.rs)`,
    `  ⎿  fn main() { println!("Hello from Omnimea tmux agent!"); }`,
    `⏺ Here is the summary from **docs/PLAN.md** and \`src/main.rs\`:`,
    ``,
    `### Key Highlights`,
    `- Native tmux AI-agent detection and **one-click chat view**`,
    `- Clickable artifacts: \`docs/PLAN.md\`, \`src/main.rs\`, and binary \`reports/architecture.pdf\``,
    ``,
    '```rust',
    'fn main() {',
    '    println!("Hello from Omnimea tmux agent!");',
    '}',
    '```',
    ``,
    `────────────────────────────────────────`,
    `❯ `,
    `? for shortcuts`,
  ].join('\n')
}
