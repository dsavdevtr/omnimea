// The real backend: Tauri commands, one per sb-app call (app/src-tauri). Tauri maps the camelCase
// argument names to the commands' snake_case parameters.
import { Channel, invoke } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { listen } from '@tauri-apps/api/event'
import { readText, writeText } from '@tauri-apps/plugin-clipboard-manager'
import type { AcpEvent, Backend, TermEvent } from './types'

export const tauriBackend: Backend = {
  status: () => invoke('status'),
  pickVault: (mode) => invoke('pick_vault', { mode }),
  pickKeyfile: () => invoke('pick_keyfile'),
  unlock: (path, password, keyfile) => invoke('unlock', { path, password, keyfile }),
  unlockQuick: (path) => invoke('unlock_quick', { path }),
  quickStart: () => invoke('quick_start'),
  unlockQuickStart: (path) => invoke('unlock_quick_start', { path }),
  promoteQuickStart: (password, keyfile) => invoke('promote_quick_start', { password, keyfile }),
  quickUnlockOn: (path) => invoke('quick_unlock_on', { path }),
  unlockPin: (pin) => invoke('unlock_pin', { pin }),
  recover: (path, phrase, password, keyfile) => invoke('recover', { path, phrase, password, keyfile }),
  rekey: (revoke, password, keyfile, strong) => invoke('rekey', { revoke, password, keyfile, strong }),
  reopen: (password, keyfile) => invoke('reopen', { password, keyfile }),
  notMine: () => invoke('not_mine'),
  create: (path, password, keyfile, strong) => invoke('create', { path, password, keyfile, strong }),
  passwordStrength: (password, strong) => invoke('password_strength', { password, strong }),
  suggestPassword: () => invoke('suggest_password'),
  lock: () => invoke('lock'),
  syncStatus: () => invoke('sync_status'),
  sync: () => invoke('sync'),
  shareVault: () => invoke('share_vault'),
  setWebdav: (input) => invoke('set_webdav', { input }),
  setSftpCopy: (input) => invoke('set_sftp_copy', { input }),
  pickDocument: () => invoke('pick_document'),
  setDocument: (input) => invoke('set_document', { input }),
  openDocument: (input, password, keyfile) => invoke('open_document', { input, password, keyfile }),
  received: () => invoke('received'),
  onReceived: (handler) => void listen('received', handler),
  trustWebdavCert: (cert) => invoke('trust_webdav_cert', { cert }),
  openWebdav: (input, password, keyfile) => invoke('open_webdav', { input, password, keyfile }),
  appVaultPath: (name) => invoke('app_vault_path', { name }),
  readClipboard: () => readText(),
  writeClipboard: (text) => writeText(text),
  setQuickUnlock: (on) => invoke('set_quick_unlock', { on }),
  setPin: (pin) => invoke('set_pin', { pin }),
  setAutoLock: (minutes) => invoke('set_auto_lock', { minutes }),
  setPace: (pace) => invoke('set_pace', { pace }),
  setShown: (chats, terminals, files) => invoke('set_shown', { chats, terminals, files }),
  onLocked: (handler) => void listen('locked', handler),
  onDisconnected: (handler) => void listen('disconnected', handler),
  importSshConfig: () => invoke('import_ssh_config'),
  importClient: (client) => invoke('import_client', { client }),
  hosts: () => invoke('hosts'),
  groups: () => invoke('groups'),
  keys: () => invoke('keys'),
  tunnels: () => invoke('tunnels'),
  saveHost: (input) => invoke('save_host', { input }),
  saveGroup: (input) => invoke('save_group', { input }),
  knownHosts: () => invoke('known_hosts'),
  identities: () => invoke('identities'),
  saveIdentity: (input) => invoke('save_identity', { input }),
  snippets: () => invoke('snippets'),
  saveSnippet: (input) => invoke('save_snippet', { input }),
  saveTunnel: (input) => invoke('save_tunnel', { input }),
  deleteRecord: (id) => invoke('delete_record', { id }),
  moveHost: (id, group) => invoke('move_host', { id, group }),
  duplicateHost: (id, name) => invoke('duplicate_host', { id, name }),
  setHostTheme: (id, theme) => invoke('set_host_theme', { id, theme }),
  generateKey: (name, kind, bits, local) => invoke('generate_key', { name, kind, bits, local }),
  importKey: (name, text, passphrase, local) => invoke('import_key', { name, text, passphrase, local }),
  copyId: (host, key, accept, useIt) => invoke('copy_id', { host, key, accept, useIt }),
  startTunnel: (id, accept) => invoke('start_tunnel', { id, accept }),
  stopTunnel: (id) => invoke('stop_tunnel', { id }),
  tunnelStatus: () => invoke('tunnel_status'),
  // shortcut: terminal bytes travel as JSON number arrays; move to raw IPC bodies if big pastes or
  // fast output (cat of a large log) feel slow.
  openTerminal: (host, accept, cols, rows, onEvent) => {
    const events = new Channel<TermEvent>()
    events.onmessage = onEvent
    return invoke('open_terminal', { host, accept, cols, rows, events })
  },
  localShellHistory: () => invoke('local_shell_history'),
  openLocalTerminal: (cols, rows, onEvent) => {
    const events = new Channel<TermEvent>()
    events.onmessage = onEvent
    return invoke('open_local_terminal', { cols, rows, events })
  },
  writeTerminal: (id, data) => invoke('write_terminal', { id, bytes: Array.from(new TextEncoder().encode(data)) }),
  resizeTerminal: (id, cols, rows) => invoke('resize_terminal', { id, cols, rows }),
  closeTerminal: (id) => invoke('close_terminal', { id }),
  openFiles: (host, accept) => invoke('open_files', { host, accept }),
  listFiles: (id, dir) => invoke('list_files', { id, dir }),
  listLocal: (dir) => invoke('list_local', { dir }),
  storageAccess: (ask) => invoke('storage_access', { ask }),
  searchFiles: (id, dir, pattern, regex) => invoke('search_files', { id, dir, pattern, regex }),
  mkdir: (id, path) => invoke('mkdir', { id, path }),
  removeFile: (id, path) => invoke('remove_file', { id, path }),
  renameFile: (id, from, to, replace) => invoke('rename_file', { id, from, to, replace }),
  chmodFile: (id, path, mode) => invoke('chmod_file', { id, path, mode }),
  scratchPath: (name) => invoke('scratch_path', { name }),
  openLocal: (path, choose, downloaded) => invoke('open_local', { path, choose, downloaded }),
  openUrl: (url) => invoke('open_url', { url }),
  setWindowTheme: (theme) => getCurrentWindow().setTheme(theme),
  download: (id, remote, local, transfer, onProgress) => {
    const progress = new Channel<[number, number]>()
    progress.onmessage = ([done, total]) => onProgress(done, total)
    return invoke('download', { id, remote, local, transfer, progress })
  },
  upload: (id, local, remote, transfer, onProgress) => {
    const progress = new Channel<[number, number]>()
    progress.onmessage = ([done, total]) => onProgress(done, total)
    return invoke('upload', { id, local, remote, transfer, progress })
  },
  copyBetween: (from, path, to, dest, transfer, onProgress) => {
    const progress = new Channel<[number, number]>()
    progress.onmessage = ([done, total]) => onProgress(done, total)
    return invoke('copy_between', { from, path, to, dest, transfer, progress })
  },
  copyTree: (from, path, to, dest, transfer, onProgress) => {
    const progress = new Channel<[number, number]>()
    progress.onmessage = ([done, total]) => onProgress(done, total)
    return invoke('copy_tree', { from, path, to, dest, transfer, progress })
  },
  cancelTransfer: (transfer) => invoke('cancel_transfer', { transfer }),
  // Positions come in physical pixels; the page works in CSS pixels.
  onFileDrop: (handler) =>
    getCurrentWebview().onDragDropEvent(({ payload: p }) => {
      if (p.type === 'leave') return handler({ kind: 'leave', paths: [], x: 0, y: 0 })
      const [x, y] = [p.position.x / devicePixelRatio, p.position.y / devicePixelRatio]
      handler({ kind: p.type === 'drop' ? 'drop' : 'over', paths: 'paths' in p ? p.paths : [], x, y })
    }),
  readText: (id, path, encoding) => invoke('read_text', { id, path, encoding }),
  readHistory: (id, path) => invoke('read_history', { id, path }),
  saveText: (id, path, content, hash, encoding, sudo) => invoke('save_text', { id, path, content, hash, encoding, sudo }),
  closeFiles: (id) => invoke('close_files', { id }),
  history: (host) => invoke('history', { host }),
  addHistory: (host, command) => invoke('add_history', { host, command }),
  agentData: () => invoke('agent_data'),
  setAgentData: (data) => invoke('set_agent_data', { data }),
  fileVersions: (host, path) => invoke('file_versions', { host, path }),
  fileVersion: (id) => invoke('file_version', { id }),
  tmuxList: (id) => invoke('tmux_list', { id }),
  tmuxCapture: (id, paneId, lines) => invoke('tmux_capture', { id, paneId, lines }),
  tmuxSend: (id, paneId, text, submit) => invoke('tmux_send', { id, paneId, text, submit }),
  tmuxSendKey: (id, paneId, key) => invoke('tmux_send_key', { id, paneId, key }),
  tmuxSendKeys: (id, paneId, keys) => invoke('tmux_send_keys', { id, paneId, keys }),
  tmuxProbeAgent: (id, paneId, agent, cwd, modelHint) => invoke('tmux_probe_agent', { id, paneId, agent, cwd, modelHint }),
  tmuxUploadBytes: (id, cwd, filename, bytes) => invoke('tmux_upload_bytes', { id, cwd, filename, bytes }),
  tmuxUploadChunk: (id, cwd, filename, remotePath, dataB64) => invoke('tmux_upload_chunk', { id, cwd, filename, remotePath, dataB64 }),
  tmuxUploadLocal: (id, cwd, localPath) => invoke('tmux_upload_local', { id, cwd, localPath }),
  tmuxPickFiles: () => invoke('tmux_pick_files'),
  tmuxListDir: (id, dir) => invoke('tmux_list_dir', { id, dir }),
  tmuxReadFile: (id, path) => invoke('tmux_read_file', { id, path }),
  tmuxDownloadFile: (id, remote, local) => invoke('tmux_download_file', { id, remote, local }),
  tmuxRepoInfo: (id, dir) => invoke('tmux_repo_info', { id, dir }),
  tmuxSpawn: (id, req) => invoke('tmux_spawn', { id, req }),
  tmuxGitDiff: (id, dir) => invoke('tmux_git_diff', { id, dir }),
  quickRun: (id, req) => invoke('quick_run', { id, req }),
  quickClose: (id, paneId) => invoke('quick_close', { id, paneId }),
  tmuxFocusClient: (id, sessionName, windowIndex, paneId, cols, rows) => invoke('tmux_focus_client', { id, sessionName, windowIndex, paneId, cols, rows }),
  tmuxScroll: (id, paneId, lines) => invoke('tmux_scroll', { id, paneId, lines }),
  tmuxKillSession: (id, paneId) => invoke('tmux_kill_session', { id, paneId }),
  tmuxRenameSession: (id, paneId, name) => invoke('tmux_rename_session', { id, paneId, name }),
  gitCreateCheckpoint: (id, dir, sessionName, label) => invoke('git_create_checkpoint', { id, dir, sessionName, label }),
  gitListCheckpoints: (id, dir, sessionName) => invoke('git_list_checkpoints', { id, dir, sessionName }),
  gitRestoreCheckpoint: (id, dir, sessionName, refName) => invoke('git_restore_checkpoint', { id, dir, sessionName, refName }),
  tmuxHandoff: (id, req) => invoke('tmux_handoff', { id, req }),
  acpDiscover: (id) => invoke('acp_discover', { id }),
  acpListSessions: (id, agent, cwd) => invoke('acp_list_sessions', { id, agent, cwd }),
  acpStart: (id, agent, cwd, open, onEvent) => {
    const ch = new Channel<AcpEvent>()
    ch.onmessage = onEvent
    return invoke('acp_start', { id, agent, cwd, open, onEvent: ch })
  },
  acpRunning: (id) => invoke('acp_running', { id }),
  acpJoin: (id, keep, from, onEvent) => {
    const ch = new Channel<AcpEvent>()
    ch.onmessage = onEvent
    return invoke('acp_join', { id, keep, from, onEvent: ch })
  },
  acpWakeSet: (acpId, delay, text) => invoke('acp_wake_set', { acpId, delay, text }),
  acpWakeCancel: (acpId) => invoke('acp_wake_cancel', { acpId }),
  acpWakeLeft: (acpId) => invoke('acp_wake_left', { acpId }),
  tmuxWakeSet: (id, paneId, delay, text) => invoke('tmux_wake_set', { id, paneId, delay, text }),
  tmuxWakeCancel: (id, paneId) => invoke('tmux_wake_cancel', { id, paneId }),
  tmuxWakeLeft: (id, paneId) => invoke('tmux_wake_left', { id, paneId }),
  nudges: (id) => invoke('nudges', { id }),
  setNudges: (id, agent, times, prompt) => invoke('set_nudges', { id, agent, times, prompt: prompt ?? null }),
  acpPrompt: (acpId, text, images) => invoke('acp_prompt', { acpId, text, images }),
  acpChangeSaved: (id, agent, sessionId, title) => invoke('acp_change_saved', { id, agent, sessionId, title }),
  acpSetTitle: (acpId, title) => invoke('acp_set_title', { acpId, title }),
  acpGoal: (acpId, action) => invoke('acp_goal', { acpId, action }),
  acpStopTask: (acpId, taskId) => invoke('acp_stop_task', { acpId, taskId }),
  localImage: (path) => invoke('local_image', { path }),
  acpCancel: (acpId) => invoke('acp_cancel', { acpId }),
  acpRespondPermission: (acpId, requestId, optionId) => invoke('acp_respond_permission', { acpId, requestId, optionId }),
  acpSetModel: (acpId, modelId) => invoke('acp_set_model', { acpId, modelId }),
  acpSetEffort: (acpId, level) => invoke('acp_set_effort', { acpId, level }),
  acpSetOption: (acpId, id, value) => invoke('acp_set_option', { acpId, id, value }),
  acpSteer: (acpId, text, images) => invoke('acp_steer', { acpId, text, images }),
  acpQuota: (acpId) => invoke('acp_quota', { acpId }),
  acpReattach: (acpId, id) => invoke('acp_reattach', { acpId, id }),
  acpClose: (acpId) => invoke('acp_close', { acpId }),
  connectionLog: (host) => invoke('connection_log', { host }),
  notifyAgent: (hostId, paneId, title, body, level) =>
    invoke('notify_agent', { hostId, paneId, title, body, level }),
  secureScreen: (on) => invoke('secure_screen', { on }),
}
