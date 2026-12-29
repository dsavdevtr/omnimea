// The same shapes as the views and inputs of crates/sb-app (serde, snake_case).

export interface HostView {
  id: string
  name: string
  address: string
  port: number
  user: string | null
  group: string | null
  tags: string[]
  notes: string
  color: number
  os: string | null
  prod: boolean
  jump: string[]
  key: string | null
  has_password: boolean
  /** The host's own values, for editing (user and key above may come from its identity or groups). */
  own_user: string | null
  own_key: string | null
  identity: string | null
  /** Terminal colour scheme, own or from its groups (null: the device's default). */
  theme: string | null
  own_theme: string | null
}

export interface GroupView {
  id: string
  name: string
  parent: string | null
  user: string | null
  key: string | null
  identity: string | null
  theme: string | null
}

export interface IdentityView {
  id: string
  name: string
  user: string | null
  key: string | null
  has_password: boolean
}

export interface IdentityInput {
  id?: string
  name: string
  user?: string
  key?: string
  /** Write-only. */
  password?: string
  clear_password?: boolean
}

export interface GroupInput {
  id?: string
  name: string
  parent?: string
  user?: string
  key?: string
  identity?: string
  theme?: string
}

export interface SnippetView {
  id: string
  name: string
  /** Text with `{{variable}}` placeholders. */
  command: string
  tags: string[]
  dangerous: boolean
}

export interface SnippetInput {
  id?: string
  name: string
  command: string
  tags: string[]
  dangerous: boolean
}

export interface KnownHostView {
  id: string
  /** As connections look it up: `address` or `[address]:port`. */
  host: string
  key_type: string
  /** null: the stored key cannot be read; connecting to that host is blocked until it is deleted. */
  fingerprint: string | null
}

export interface KeyView {
  id: string
  name: string
  algorithm: string
  fingerprint: string
  public: string
  has_passphrase: boolean
  local: boolean
}

export interface HostInput {
  id?: string
  name: string
  address: string
  port?: number
  user?: string
  group?: string
  tags: string[]
  notes: string
  color: number
  os?: string
  prod: boolean
  jump: string[]
  key?: string
  identity?: string
  theme?: string
  /** Write-only: never read back. */
  password?: string
  clear_password?: boolean
}

export type TunnelKind = 'local' | 'remote' | 'dynamic'

export interface TunnelView {
  id: string
  name: string
  /** Host id the tunnel goes through. */
  host: string
  kind: TunnelKind
  bind_address: string
  bind_port: number
  target_host: string | null
  target_port: number | null
}

export interface TunnelInput {
  id?: string
  name: string
  host: string
  kind: TunnelKind
  bind_address?: string
  bind_port: number
  target_host?: string
  target_port?: number
}

/** Counters of a running tunnel. */
export interface TunnelStatus {
  id: string
  port: number
  sent: number
  received: number
  active: number
  total: number
  failed: number
  last_error: string | null
}

export type KeyKind = 'ed25519' | 'ecdsa' | 'rsa'

export interface TreeCopied {
  files: number
  folders: number
  /** Paths inside the folder left out: symlinks, devices, names the destination cannot hold. */
  skipped: string[]
}

export interface EntryView {
  name: string
  kind: 'dir' | 'file' | 'symlink' | 'other'
  size: number
  /** Permission bits (0o755 is 493). */
  mode: number
  /** Unix seconds. */
  mtime: number | null
  owner: string | null
  group: string | null
}

export interface LocalDir {
  path: string
  entries: EntryView[]
}

export interface MatchView {
  path: string
  line: number
  text: string
}

export interface SearchView {
  matches: MatchView[]
  /** More matches than shown. */
  truncated: boolean
}

/** A text file opened for editing; `hash` goes back with the save. */
export interface TextFile {
  content: string
  hash: string
  /** WHATWG name, e.g. UTF-8, windows-1251. */
  encoding: string
}

/** An earlier content of a remote file, kept on this device when a save replaced it. */
export interface FileVersionView {
  id: string
  /** Unix milliseconds of the save that replaced it. */
  saved_at: number
  size: number
}

/** What a terminal sends (sb_app::TermEvent). */
/** A step of making a connection (the connection log): `step` is put in words by the interface. */
export interface ConnStep {
  /** Unix time, ms. */
  at: number
  /** The hop it is about (a jump chain has several); empty for the attempt's start and end. */
  host: string
  step: string
  detail: string
}

export type TermEvent = { type: 'data'; bytes: number[] } | { type: 'closed'; exit: number | null }

/** Recognized AI coding agents inside tmux panes, plus plain tmux fallback. */
export type AgentKind =
  | 'claude' | 'codex' | 'antigravity' | 'opencode' | 'aider' | 'gemini' | 'goose'
  // Reached over ACP (2026-12-12).
  | 'copilot' | 'qwen' | 'kimi' | 'cline' | 'auggie' | 'grok' | 'kilo' | 'vibe'
  | 'tmux'

/** One discovered tmux pane on a remote host (sb_core::tmux::TmuxPane). */
export type AgentState = 'blocked' | 'error' | 'done' | 'working' | 'idle'
export type StateSource = 'osc7501' | 'tmux_option' | 'manifest' | 'heuristic'

export interface TmuxPane {
  session_id: string
  session_name: string
  window_index: number
  window_name: string
  pane_id: string
  pane_index: number
  pane_pid: number
  pane_title: string
  current_command: string
  cwd: string
  width: number
  height: number
  active: boolean
  attached: boolean
  agent: AgentKind
  agent_label: string
  agent_command: string
  state?: AgentState
  state_source?: StateSource
  state_reason?: string | null
  preview?: string
  interactive_tui?: string | null
}

export interface WorktreeInfo {
  path: string
  branch: string
  head: string
}

export interface GitRepoInfo {
  is_repo: boolean
  root: string
  current_branch: string
  branches: string[]
  worktrees: WorktreeInfo[]
  setup_script_path: string | null
  setup_script_preview: string | null
}

/** A Quick Action run: `crates/sb-core/src/quick.rs`. */
export interface QuickRunReq {
  dir: string
  label: string
  command: string
  /** Run it as a herdr-core terminal (an `hc:` agent: a host without tmux, such as Windows). */
  herdr?: boolean
}

export interface QuickRun {
  pane_id: string
  session_name: string
  window_index: number
  window_name: string
}

export interface SpawnSessionReq {
  session_name: string
  dir: string
  agent: AgentKind
  create_worktree: boolean
  branch_name: string
  base_branch: string
  run_setup_script: boolean
  initial_prompt: string
}

export interface DiffFile {
  path: string
  status: string
  additions: number
  deletions: number
  binary: boolean
}

export interface GitDiffResult {
  is_repo: boolean
  root: string
  branch: string
  files: DiffFile[]
  diff: string
  truncated: boolean
}

/** Model context and quota usage parsed from an agent's status bar. */
export interface UsageMetrics {
  model: string | null
  context_pct: number | null
  context_detail: string | null
  limit_5h_pct: number | null
  limit_5h_detail: string | null
  limit_weekly_pct: number | null
  limit_weekly_detail: string | null
  /** When each window starts over (Unix seconds), where known. */
  limit_5h_resets_at?: number | null
  limit_weekly_resets_at?: number | null
  /** How old the limits were when they came (seconds). */
  limits_age?: number | null
  /** When the limits were so (ms): set by the app for those it keeps (`agent/limits`). */
  limits_at?: number
}

/** Selectable model returned by a silent background CLI probe. */
export interface ModelOption {
  id: string
  label: string
}

/** Result of a silent background agent telemetry probe (context, 5h/weekly quota, live models). */
export interface AgentProbe {
  usage: UsageMetrics
  models: ModelOption[]
}

/** Captured snapshot of a tmux pane (sb_core::tmux::PaneCapture). */
export interface PaneCapture {
  pane_id: string
  cwd: string
  home?: string
  current_command: string
  pane_title: string
  content: string
  hash: string
  agent: AgentKind
  agent_label: string
  busy: boolean
  usage: UsageMetrics | null
  state?: AgentState
  state_source?: StateSource
  state_reason?: string | null
  interactive_tui?: string | null
}

/** What every backend call rejects with (sb_app::Error serialized). */
/** A host key the user confirmed: [host name as in the error, fingerprint]. */
export type Confirmed = [string, string]

export interface ApiError {
  code:
    | 'locked'
    | 'invalid'
    | 'wrong_secret'
    | 'keyfile_required'
    | 'vault'
    | 'host_key_unknown'
    | 'resolve'
    | 'host_key_changed'
    | 'cert_unknown'
    | 'cert_changed'
    | 'auth'
    | 'timeout'
    | 'permission_denied'
    | 'changed'
    | 'cancelled'
    | 'not_text'
    | 'ssh'
  message: string
  host?: string
  fingerprint?: string
}

export interface Opened {
  vault_id: string
  /** Problems found in the file (damaged entries, edited header...). */
  warnings: string[]
  /** Devices whose changes this copy lacks: an older copy of the file. */
  behind: string[]
}

export interface StatusView {
  /** The open vault's file; null while locked. */
  open: string | null
  /** Vault files opened on this device, newest first. */
  recent: string[]
  /** Locked with a PIN that can open it again; null: the master password is needed. */
  pin: { path: string; tries_left: number } | null
  /** True while using a local Quick Start vault with no user master password yet. */
  quick_start?: boolean
}

export interface DeviceView {
  id: string
  name: string
  /** std::env::consts::OS: linux, macos, windows, android, ios. */
  platform: string
  this_device: boolean
  /** Unix milliseconds of its last write. */
  last_write: number
}

export interface SyncView {
  path: string
  wrote: boolean
  merged: number
  removed: number
  kept: string[]
  main_error: string | null
  devices: DeviceView[]
  /** null: the OS keyring cannot be reached on this device. */
  quick_unlock: boolean | null
  /** A PIN is set on this device. */
  pin: boolean
  /** This device's WebDAV copy of the vault, if it has one. */
  webdav: WebDavView | null
  /** This device's vault file kept by another app (phones), if it has one. */
  document: DocumentView | null
  /** This device's copy on a host of the vault over SFTP, if it has one. */
  sftp: SftpCopyView | null
  /** The vault got a new key on another device: `reopen` with the new password. */
  rekeyed: boolean
  /** The files that say so, to be told apart from forged ones (`notMine`). */
  rekeyed_files: string[]
  /** How guessable the master password this vault was opened with is; null when it was not typed. */
  password_level: PasswordLevel | null
  /** Each guess of the password costs more (`create`, `rekey` with `strong`). */
  strong_kdf: boolean
}

export type PasswordLevel = 'weak' | 'fair' | 'strong'
export interface PasswordStrength {
  level: PasswordLevel
  /** To guess it from a copy of the file, on several graphics cards: an estimate. */
  seconds: number
}

export interface SftpCopyView {
  host: string
  host_name: string
  path: string
  wrote: boolean
  error: string | null
}

/** A host of the vault (its id) and the copy's path there (relative: from the login's home). */
export interface SftpCopyInput {
  host: string
  path: string
}

export interface DocumentView {
  name: string
  wrote: boolean
  error: string | null
}

/** A file from the phone's file picker: an address only the phone understands, and its name. */
export interface DocumentInput {
  uri: string
  name: string
}

export interface WebDavView {
  url: string
  user: string
  /** A certificate trusted by its fingerprint (a self-signed server). */
  cert: string | null
  /** The refused certificate replaces the trusted one: warn as for a changed host key. */
  cert_changed: boolean
  /** The last pass wrote the server's copy; or why it failed, and the certificate it refused. */
  wrote: boolean
  error: string | null
  refused_cert: string | null
  /** An S3-compatible bucket in this region (`user` is the access key). */
  region: string | null
}

/** The address of the vault file on a WebDAV server (…/name.omnimea) and its login. */
export interface WebDavInput {
  url: string
  user: string
  password: string
  /** The fingerprint of a certificate the user trusted. */
  cert?: string | null
  /** Set: S3 in this region; `user` and `password` are the access key and its secret. */
  region?: string | null
}

export interface FileDrag {
  kind: 'over' | 'drop' | 'leave'
  paths: string[]
  x: number
  y: number
}

/** SSH clients whose saved sessions can be brought over. */
export type Client = 'putty' | 'mobaxterm' | 'securecrt'

export interface Imported {
  hosts: number
  skipped: number
  keys: number
  tunnels: number
  warnings: string[]
}

/** Path of a key file from pickKeyfile(); the core reads the file itself (any size, any file). */
export type Keyfile = string

export interface Backend {
  status(): Promise<StatusView>
  /** Native file dialog; null when cancelled. */
  pickVault(mode: 'open' | 'create'): Promise<string | null>
  pickKeyfile(): Promise<Keyfile | null>
  unlock(path: string, password: string, keyfile?: Keyfile): Promise<Opened>
  /** With the key kept in the OS keyring; null if quick unlock is off for this vault. */
  unlockQuick(path: string): Promise<Opened | null>
  quickStart(): Promise<Opened>
  unlockQuickStart(path: string): Promise<Opened | null>
  promoteQuickStart(password: string, keyfile?: Keyfile): Promise<string>
  quickUnlockOn(path: string): Promise<boolean>
  /** Open the vault a PIN lock holds (`status().pin`). */
  unlockPin(pin: string): Promise<Opened>
  /** Opens with the recovery phrase and sets a new password. */
  recover(path: string, phrase: string, password: string, keyfile?: Keyfile): Promise<Opened>
  /** Returns the 24-word recovery phrase, shown once. */
  create(path: string, password: string, keyfile?: Keyfile, strong?: boolean): Promise<string>
  passwordStrength(password: string, strong: boolean): Promise<PasswordStrength>
  /** A random passphrase of six words. */
  suggestPassword(): Promise<string>
  /** Revoke devices (none: just a new password): a new data key, master password and recovery phrase
   *  (returned, shown once). `strong`: see `SyncView.strong_kdf`; left as it is when not given. */
  rekey(revoke: string[], password: string, keyfile?: Keyfile, strong?: boolean): Promise<string>
  /** The vault got a new key elsewhere (`SyncView.rekeyed`): open it with the new password. */
  reopen(password: string, keyfile?: Keyfile): Promise<Opened>
  /** The key was changed nowhere: those files are forged and are not taken again. */
  notMine(): Promise<SyncView>
  /** Also ends every terminal and tunnel. */
  lock(): Promise<void>
  /** Fast local sync & security status without blocking on network sync. */
  syncStatus(): Promise<SyncView>
  sync(): Promise<SyncView>
  /** Share/export the encrypted `.omnimea` vault file (Android Share sheet / Desktop Save As). */
  shareVault(): Promise<string | null>
  /** This device's WebDAV copy (null: stop using one), then a sync. Kept on this device only. */
  setWebdav(input: WebDavInput | null): Promise<SyncView>
  /** The copy on a vault host over SFTP (null: stop using it), then a sync. */
  setSftpCopy(input: SftpCopyInput | null): Promise<SyncView>
  /** Phones: a vault file kept by another app, from the system's picker; null when backed out. */
  pickDocument(): Promise<DocumentInput | null>
  setDocument(input: DocumentInput | null): Promise<SyncView>
  openDocument(input: DocumentInput, password: string, keyfile?: Keyfile): Promise<Opened>
  /** A vault file another app handed over: the path to open, or path null when it was merged. */
  received(): Promise<{ path: string | null } | null>
  onReceived(handler: () => void): void
  trustWebdavCert(cert: string): Promise<SyncView>
  /** A new device: open the vault from its WebDAV copy (kept in the app's folder from then on). */
  openWebdav(input: WebDavInput, password: string, keyfile?: Keyfile): Promise<Opened>
  /** Where a new vault goes where there is no file dialog to ask (phones). */
  appVaultPath(name: string): Promise<string>
  /** Text on the clipboard (Paste on phones, where the webview cannot read it by itself). */
  readClipboard(): Promise<string>
  writeClipboard(text: string): Promise<void>
  setQuickUnlock(on: boolean): Promise<void>
  /** This device's PIN, 6 to 12 digits; null removes it. */
  setPin(pin: string | null): Promise<void>
  setAutoLock(minutes: number | null): Promise<void>
  /** The window in front, beside another one, or out of sight: the core sends less often then. */
  setPace(pace: 'active' | 'aside' | 'hidden'): Promise<void>
  /** Android: what is open as the user counts it, for the notification. */
  setShown(chats: number, terminals: number, files: number): Promise<void>
  /** The core locked the vault by itself (phones: some time in the background). */
  onLocked(handler: () => void): void
  /** Every connection was ended from outside the window (phones: the notification). */
  onDisconnected(handler: () => void): void
  importSshConfig(): Promise<Imported>
  /** Hosts saved in another SSH client on this computer, into a group named after it. */
  importClient(client: Client): Promise<Imported>
  hosts(): Promise<HostView[]>
  groups(): Promise<GroupView[]>
  keys(): Promise<KeyView[]>
  tunnels(): Promise<TunnelView[]>
  saveHost(input: HostInput): Promise<string>
  saveGroup(input: GroupInput): Promise<string>
  knownHosts(): Promise<KnownHostView[]>
  identities(): Promise<IdentityView[]>
  saveIdentity(input: IdentityInput): Promise<string>
  snippets(): Promise<SnippetView[]>
  saveSnippet(input: SnippetInput): Promise<string>
  saveTunnel(input: TunnelInput): Promise<string>
  /** Deletes a record of any kind (host, key, tunnel...). */
  deleteRecord(id: string): Promise<void>
  /** Into a group (null: no group), the rest of the host as it is. */
  moveHost(id: string, group: string | null): Promise<void>
  /** The host's own terminal scheme (null: its group's or this device's). */
  setHostTheme(id: string, theme: string | null): Promise<void>
  /** A copy of the host under `name`; its id. */
  duplicateHost(id: string, name: string): Promise<string>
  generateKey(name: string, kind: KeyKind, bits: number | undefined, local: boolean): Promise<KeyView>
  /** OpenSSH or PuTTY private key text. */
  importKey(name: string, text: string, passphrase: string | undefined, local: boolean): Promise<KeyView>
  /** ssh-copy-id; false if the key was there already. `useIt`: the host logs in with it from now on. */
  copyId(host: string, key: string, accept: Confirmed[], useIt: boolean): Promise<boolean>
  /** `accept`: host keys the user confirmed (see trusting()). */
  startTunnel(id: string, accept: Confirmed[]): Promise<TunnelStatus>
  stopTunnel(id: string): Promise<void>
  tunnelStatus(): Promise<TunnelStatus[]>
  /** A shell on a PTY through the host's jump chain; returns the terminal id. */
  openTerminal(host: string, accept: Confirmed[], cols: number, rows: number, onEvent: (e: TermEvent) => void): Promise<number>
  /** A shell on this computer (desktops; PowerShell on Windows); returns the terminal id. */
  openLocalTerminal(cols: number, rows: number, onEvent: (e: TermEvent) => void): Promise<number>
  /** This computer's shell history files as [file name, text] (bash, zsh, fish, PowerShell); none on phones. */
  localShellHistory(): Promise<[string, string][]>
  /** One call at a time per terminal, in order: sessions.svelte.ts queues them. */
  writeTerminal(id: number, data: string): Promise<void>
  resizeTerminal(id: number, cols: number, rows: number): Promise<void>
  closeTerminal(id: number): Promise<void>
  /** An SFTP connection for a file panel; starts in the login's home directory. */
  openFiles(host: string, accept: Confirmed[]): Promise<{ id: number; home: string }>
  listFiles(id: number, dir: string): Promise<EntryView[]>
  /** This computer; the home directory when `dir` is not given. */
  listLocal(dir?: string): Promise<LocalDir>
  /** Android: may the app use the phone's storage (`ask`: ask the user first); elsewhere true. */
  storageAccess(ask: boolean): Promise<boolean>
  /** grep on the server: fixed text or an extended regex, at most 200 lines. */
  searchFiles(id: number, dir: string, pattern: string, regex: boolean): Promise<SearchView>
  /** `id` null: this computer. */
  mkdir(id: number | null, path: string): Promise<void>
  /** A file, an empty folder or a symlink itself. `id` null: this computer. */
  removeFile(id: number | null, path: string): Promise<void>
  /** Refuses to replace an existing `to` unless `replace`. `id` null: this computer. */
  renameFile(id: number | null, from: string, to: string, replace: boolean): Promise<void>
  /** Permission bits (0o7777) of a server's file. */
  chmodFile(id: number, path: string, mode: number): Promise<void>
  /** A fresh path on this computer for a server's file to be opened here. */
  scratchPath(name: string): Promise<string>
  /** Opens a file of this computer in its default program; `choose` (Windows): asks which.
   *  `downloaded`: a server's file copied here, marked as from the internet on Windows. */
  openLocal(path: string, choose: boolean, downloaded: boolean): Promise<void>
  /** Opens an external http/https URL in the OS default browser (never inside the WebView). */
  openUrl(url: string): Promise<void>
  /** The window's own frame (title bar) light or dark, with the colours inside. */
  setWindowTheme(theme: 'dark' | 'light'): Promise<void>
  /** `transfer`: an id picked here, for cancelTransfer. Resumes an interrupted one. */
  download(id: number, remote: string, local: string, transfer: number, onProgress: (done: number, total: number) => void): Promise<void>
  upload(id: number, local: string, remote: string, transfer: number, onProgress: (done: number, total: number) => void): Promise<void>
  /** From one panel's server to another's, through this computer. */
  copyBetween(from: number, path: string, to: number, dest: string, transfer: number, onProgress: (done: number, total: number) => void): Promise<void>
  /** A folder with everything in it (a file alone too) between this computer (null) and a server or
   *  two servers, as one transfer. Symlinks and special files are left out and listed. */
  copyTree(from: number | null, path: string, to: number | null, dest: string, transfer: number, onProgress: (done: number, total: number) => void): Promise<TreeCopied>
  cancelTransfer(transfer: number): Promise<void>
  /** Files dropped on the window from the system's file manager (the app window only). */
  /** Files dragged over the window from the system's file manager: `over` while moving (to show
   *  where they would go), `drop` with their paths, `leave` when they leave or the drag ends. */
  onFileDrop(handler: (e: FileDrag) => void): Promise<() => void>
  /** UTF-8 text up to 8 MiB. */
  /** `encoding`: UTF-8 when not given; bytes that are not text in it fail with `not_text`. */
  readText(id: number, path: string, encoding?: string): Promise<TextFile>
  /** A shell history file on a server: its text, bytes that are not UTF-8 replaced (read only). */
  readHistory(id: number, path: string): Promise<string>
  /** Writes only if the file still has the content `hash` was taken of; returns the new hash. */
  saveText(id: number, path: string, content: string, hash: string, encoding?: string, sudo?: string): Promise<string>
  closeFiles(id: number): Promise<void>
  /** Commands typed in this host's terminals, oldest first (this device only). */
  history(host: string): Promise<string[]>
  addHistory(host: string, command: string): Promise<void>
  /** Agent chat data of the open vault (histories, drafts), from its encrypted file on this device. */
  agentData(): Promise<Record<string, string>>
  /** Replace it (empty: nothing kept, the file goes). */
  setAgentData(data: Record<string, string>): Promise<void>
  /** Local history of a remote file (host id, path), newest first. */
  fileVersions(host: string, path: string): Promise<FileVersionView[]>
  fileVersion(id: string): Promise<string>
  /** Discover tmux panes and AI-agent sessions over an open SSH terminal. */
  tmuxList(id: number): Promise<TmuxPane[]>
  /** Capture cleaned scrollback of a tmux pane. */
  tmuxCapture(id: number, paneId: string, lines?: number): Promise<PaneCapture>
  /** Safely send single- or multi-line text to a tmux pane (load-buffer + bracketed paste). */
  tmuxSend(id: number, paneId: string, text: string, submit: boolean): Promise<void>
  /** Send a whitelisted control key (C-c, Escape, Enter, etc.) to a tmux pane. */
  tmuxSendKey(id: number, paneId: string, key: string): Promise<void>
  tmuxSendKeys(id: number, paneId: string, keys: string[]): Promise<void>
  /** Silently probe live context tokens, 5h/weekly quota, and available models without touching tmux. */
  tmuxProbeAgent(id: number, paneId: string, agent: AgentKind, cwd: string, modelHint?: string): Promise<AgentProbe>
  /** Upload inline bytes (camera/gallery/paste) via SFTP into `<cwd>/.omnimea-uploads/` (fallback `/tmp/omnimea-uploads/`). */
  tmuxUploadBytes(id: number, cwd: string, filename: string, bytes: number[]): Promise<string>
  /** Stream a base64-encoded chunk via SFTP (no 64 MiB limit or IPC freeze on large videos). */
  tmuxUploadChunk(id: number, cwd: string, filename: string, remotePath: string | null, dataB64: string): Promise<string>
  /** Stream a local file path via SFTP into `<cwd>/.omnimea-uploads/` (fallback `/tmp/omnimea-uploads/`). */
  tmuxUploadLocal(id: number, cwd: string, localPath: string): Promise<string>
  /** Desktop native multi-file dialog for chat attachments. */
  tmuxPickFiles(): Promise<string[]>
  /** List files in a session workspace directory over the terminal SSH session. */
  tmuxListDir(id: number, dir: string): Promise<EntryView[]>
  /** Read a text artifact file over the terminal SSH session. */
  tmuxReadFile(id: number, path: string): Promise<TextFile>
  /** Download a binary/media artifact over the terminal SSH session to a local scratch path. */
  tmuxDownloadFile(id: number, remote: string, local: string): Promise<void>
  tmuxRepoInfo(id: number, dir: string): Promise<GitRepoInfo>
  tmuxSpawn(id: number, req: SpawnSessionReq): Promise<TmuxPane>
  tmuxGitDiff(id: number, dir: string): Promise<GitDiffResult>
  /** Run a Quick Action in its own window of the host's `omnimea-actions` tmux session. */
  quickRun(id: number, req: QuickRunReq): Promise<QuickRun>
  /** Close a Quick Action window (the host refuses panes of other sessions). */
  quickClose(id: number, paneId: string): Promise<void>
  tmuxFocusClient(id: number, sessionName: string, windowIndex: number, paneId: string, cols: number, rows: number): Promise<boolean>
  /** Scroll a tmux pane's history out-of-band: `lines > 0` back, `< 0` forward, `0` leaves copy mode. */
  tmuxScroll(id: number, paneId: string, lines: number): Promise<void>
  /** End the whole tmux session that holds `paneId` (its agent stops). */
  tmuxKillSession(id: number, paneId: string): Promise<void>
  /** Rename the tmux session that holds `paneId` (no `:` or `.`, up to 64 characters). */
  tmuxRenameSession(id: number, paneId: string, name: string): Promise<void>
  gitCreateCheckpoint(id: number, dir: string, sessionName: string, label: string): Promise<GitCheckpoint>
  gitListCheckpoints(id: number, dir: string, sessionName: string): Promise<GitCheckpoint[]>
  gitRestoreCheckpoint(id: number, dir: string, sessionName: string, refName: string): Promise<GitCheckpoint>
  tmuxHandoff(id: number, req: HandoffReq): Promise<TmuxPane>
  acpDiscover(id: number): Promise<AcpAgentInfo[]>
  acpListSessions(id: number, agent: AgentKind, cwd: string): Promise<AcpSavedSession[]>
  acpStart(id: number, agent: AgentKind, cwd: string, open: AcpOpen, onEvent: (ev: AcpEvent) => void): Promise<AcpStarted>
  /** The ACP agents running on the host of terminal `id`: this device's (`here`) and others'. */
  acpRunning(id: number): Promise<RunningAcp[]>
  /** Join the agent `keep` (another device's; both go on with it): its conversation from byte
   *  `from` of its output (a `checkpoint` kept, else 0: all of it) comes first, then `ready`. */
  acpJoin(id: number, keep: string, from: number, onEvent: (ev: AcpEvent) => void): Promise<AcpStarted>
  /** Wake the ACP agent `acpId` in `delay` seconds with `text`, from its host: it is sent with no
   *  device connected. Returns when (Unix seconds). */
  acpWakeSet(acpId: number, delay: number, text: string): Promise<number>
  acpWakeCancel(acpId: number): Promise<void>
  /** Seconds until the agent's wake-up on its host, set by any device (null: none). */
  acpWakeLeft(acpId: number): Promise<number | null>
  /** The same for a tmux agent's pane on the host of terminal `id`. */
  tmuxWakeSet(id: number, paneId: string, delay: number, text: string): Promise<number>
  tmuxWakeCancel(id: number, paneId: string): Promise<void>
  tmuxWakeLeft(id: number, paneId: string): Promise<number | null>
  /** The daily one-word requests that start agents' usage windows, on the host of terminal `id`. */
  nudges(id: number): Promise<NudgeState>
  /** `prompt`: the text sent (empty: the default one); left out, the one set stays. */
  setNudges(id: number, agent: AgentKind, times: string[], prompt?: string): Promise<void>
  /** `images`: sent inside the message to an agent that takes them (`AcpFeatures.image`). */
  acpPrompt(acpId: number, text: string, images: AcpImage[]): Promise<void>
  /** Rename (`title`) or delete (null) a session kept on the host of terminal `id`. */
  acpChangeSaved(id: number, agent: AgentKind, sessionId: string, title: string | null): Promise<void>
  acpSetTitle(acpId: number, title: string): Promise<void>
  /** Pause or drop the agent's goal, in the middle of its turn too. */
  acpGoal(acpId: number, action: 'pause' | 'clear'): Promise<void>
  /** Stop a command the agent left running in the background. */
  acpStopTask(acpId: number, taskId: string): Promise<void>
  /** A picture of this computer (base64; desktops), to be sent inside a message. */
  localImage(path: string): Promise<string>
  acpCancel(acpId: number): Promise<void>
  acpRespondPermission(acpId: number, requestId: string, optionId: string | null): Promise<void>
  /** The effort levels after the switch (they are the model's), when the agent tells them. */
  acpSetModel(acpId: number, modelId: string): Promise<AcpEffort | null>
  /** How hard the model thinks: a level of the agent's `thought_level` option (Claude's effort). */
  acpSetEffort(acpId: number, level: string): Promise<AcpEffort | null>
  /** Choose a value of one of the agent's options (its permission mode…): the options after it,
   *  when the agent answers with them. */
  acpSetOption(acpId: number, id: string, value: string): Promise<AcpOption[] | null>
  /** A message into the agent's running turn, without stopping it; false: not taken. */
  acpSteer(acpId: number, text: string, images: AcpImage[]): Promise<boolean>
  /** The account's 5-hour and weekly limits as the session's agent tells them (ACP `quota/status`);
   *  null when it does not. */
  acpQuota(acpId: number): Promise<UsageMetrics | null>
  /** The detached agent of `acpId` over the connection of terminal `id` (its own went). */
  acpReattach(acpId: number, id: number): Promise<void>
  acpClose(acpId: number): Promise<void>
  /** The steps of the last connections to a host (resolving, TCP, the server's key, sign-in). */
  connectionLog(hostId: string): Promise<ConnStep[]>
  notifyAgent(hostId: string, paneId: string, title: string, body: string, level: AgentState): Promise<void>
  /** Android: keep the window out of screenshots, recordings and the app switcher (FLAG_SECURE). */
  secureScreen(on: boolean): Promise<void>
}

export interface GitCheckpoint {
  ref_name: string
  label: string
  created_at: number
  short_sha: string
  branch: string
  summary: string
}

export interface HandoffReq {
  dir: string
  source_session: string
  source_agent: AgentKind
  target_agent: AgentKind
  target_session: string
  summary_markdown: string
}

export interface AcpAgentInfo {
  agent: AgentKind
  label: string
  command: string
  available: boolean
  /** Not installed, and the host has no Node.js to run its npm adapter. */
  needs_node?: boolean
}

export interface AcpSavedSession {
  session_id: string
  cwd: string
  title: string
  updated_at: string
  agent: AgentKind
  label: string
  /** Its other folders, when the agent tells them. */
  dirs?: string[]
  /** The agent can rename and delete it (`acpChangeSaved`). */
  can_rename?: boolean
  can_delete?: boolean
}

/** How an ACP session is opened; nothing set: a new one. */
export interface AcpOpen {
  resume?: string | null
  /** Start from a copy of this session (it stays as it is), up to `cursor` when given. */
  fork?: string
  cursor?: string
  /** Folders the agent works in beside its own. */
  dirs?: string[]
  /** Antigravity: `--sandbox`, `--dangerously-skip-permissions`. */
  sandbox?: boolean
  skip_permissions?: boolean
}

/** What the agent can do beside a plain chat, by its own word. */
export interface AcpFeatures {
  /** The agent's own version (for Claude and Codex: the CLI's). */
  version: string
  fork: boolean
  image: boolean
  title: boolean
  dirs: string[]
  sandbox: boolean
  skip_permissions: boolean
}

export interface AcpImage {
  mime: string
  /** Base64. */
  data: string
}

/** What the agent keeps working towards by itself (`/goal`). */
export interface AcpGoal {
  objective: string
  /** active, paused, blocked, limited, complete */
  status: string
}

/** An ACP agent running on the host apart from any connection. */
export interface RunningAcp {
  keep: string
  /** This app has a chat on it (other devices may have one too: all are joined at once). */
  here: boolean
  agent: AgentKind
  label: string
  cwd: string
  session_id: string
}

export interface AcpPermissionOption {
  option_id: string
  name: string
  kind: string
}

/** The agent's effort option (ACP category `thought_level`): its levels and the one in use. */
export interface AcpEffort {
  config: string
  levels: ModelOption[]
  current: string | null
}

/** A choice the agent offers beside its model and effort; `category` `mode`: how it asks for
 *  permission. `id` is empty for an agent with ACP modes only. */
export interface AcpOption {
  id: string
  name: string
  category: string
  current: string | null
  values: AcpOptionValue[]
}
export interface AcpOptionValue {
  id: string
  label: string
  description: string
}

/** A slash command or skill of the agent (`$name`: Codex's skills). */
export interface AcpCommand {
  name: string
  description: string
  hint: string
}

export interface AcpQuestionItem {
  question: string
  options: string[]
  is_multi_select: boolean
}

/** A step of an ACP agent's plan (its to-do list). */
export interface PlanEntry {
  content: string
  /** pending, in_progress, completed */
  status: string
  priority: string
}

export type AcpEvent =
  | {
      type: 'ready'
      acp_id: number
      session_id: string
      agent: AgentKind
      label: string
      cwd: string
      models?: ModelOption[]
      current_model?: string | null
      effort?: AcpEffort
    }
  | { type: 'session_title'; acp_id: number; title: string }
  | { type: 'usage_update'; acp_id: number; used: number; size: number }
  | { type: 'quota'; acp_id: number; usage: UsageMetrics }
  | { type: 'user_message_chunk'; acp_id: number; text: string }
  | { type: 'message_chunk'; acp_id: number; text: string }
  | { type: 'thought_chunk'; acp_id: number; text: string }
  | {
      type: 'tool_call'
      acp_id: number
      tool_call_id: string
      /** Left out by an update (null): keep what was had. */
      title: string | null
      /** read, edit, delete, move, search, execute, think, fetch, other */
      kind: string | null
      /** pending, in_progress, completed, failed */
      status: string | null
      output: string
      locations: string[]
    }
  | { type: 'plan'; acp_id: number; entries: PlanEntry[] }
  | { type: 'question'; acp_id: number; request_id: string; questions: AcpQuestionItem[] }
  | { type: 'permission_request'; acp_id: number; request_id: string; title: string; description: string; options: AcpPermissionOption[] }
  /** The end of this device's prompt's turn. */
  | { type: 'turn_done'; acp_id: number; stop_reason: string }
  /** Another device sent a prompt (its text came as `user_message_chunk`): the agent works on it. */
  | { type: 'turn_started'; acp_id: number }
  /** The end of a turn another device asked for. */
  | { type: 'other_turn_done'; acp_id: number; stop_reason: string }
  /** The agent has said all it was asked (no turn open) up to byte `offset` of its output: a
   *  device that keeps the chat as it is now can join again from there (`acpJoin` `from`). */
  | { type: 'checkpoint'; acp_id: number; offset: number }
  /** Another device chose the agent's model. */
  | { type: 'model_changed'; acp_id: number; model: string }
  | { type: 'effort_changed'; acp_id: number; levels: ModelOption[]; current: string | null }
  | { type: 'options'; acp_id: number; options: AcpOption[] }
  /** One option changed; `id` empty: the permission mode. */
  | { type: 'option_changed'; acp_id: number; id: string; value: string }
  | { type: 'commands'; acp_id: number; commands: AcpCommand[] }
  /** The agent takes messages into its running turn (`acpSteer`). */
  | { type: 'can_steer'; acp_id: number }
  | { type: 'features'; acp_id: number; features: AcpFeatures }
  /** A place the conversation can be copied at: `before:…` the user's last message, `after:…` the
   *  agent's last answer. */
  | { type: 'cursor'; acp_id: number; cursor: string }
  | { type: 'goal'; acp_id: number; goal: AcpGoal | null }
  /** A command left in the background (`state` running), or its new state (`name` empty). */
  | { type: 'task'; acp_id: number; id: string; name: string; state: string }
  /** Another device answered the agent's request (a permission): no longer asked here. */
  | { type: 'answered'; acp_id: number; request_id: string }
  | { type: 'error'; acp_id: number; message: string }
  | { type: 'closed'; acp_id: number; reason: string }
  /** The connection went; the agent goes on on the host until `acpReattach`. */
  | { type: 'detached'; acp_id: number }
  /** Back on a connection: what the agent said meanwhile follows. */
  | { type: 'attached'; acp_id: number }

export interface NudgeState {
  /** Times of day (`HH:MM`, the host's clock) per agent, and the text sent when one is set. */
  nudges: { agent: AgentKind; times: string[]; prompt?: string | null }[]
  /** The host's offset from UTC, minutes. */
  utc_offset_min: number
  /** The host has `crontab`. */
  cron: boolean
  /** The last lines of the nudge log on the host. */
  log: string
  /** What a nudge sends when no text is set. */
  default_prompt?: string
}

export interface AcpStarted {
  acp_id: number
  session_id: string
  /** The agent's folder on the host (`RunningAcp.keep`). */
  keep: string
}
