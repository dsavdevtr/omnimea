// Parser for AI-agent tmux pane transcripts, ANSI cleanup, collapsible reasoning/tool blocks,
// system notifications, unwrapped prose, safe Markdown AST, and clickable artifact paths.
import type { AgentKind } from '../api/types'

export interface ToolBlock {
  title: string
  summary: string
  output: string
  kind: 'tool' | 'thinking' | 'status'
  /** ACP: the call's ID, its kind (read, edit, execute, …), state (pending, in_progress,
   *  completed, failed) and files; when it started and ended (ms). */
  id?: string
  toolKind?: string
  status?: string
  locations?: string[]
  startedAt?: number
  endedAt?: number
}

export interface ChatMessage {
  id: string
  role: 'user' | 'agent' | 'system'
  text: string
  tools: ToolBlock[]
  timestamp?: number
  pending?: boolean
  /** Where a copy of the conversation can end (ACP): before this message of the user's, after this
   *  answer of the agent's. */
  cursor?: string
}

export interface PromptOption {
  index: number
  label: string
  selected: boolean
  checked?: boolean
  key?: string
  isOther?: boolean
  /** The section a row sits in (Claude Code's background sessions: Needs input / Working / Completed). */
  group?: string
}

export interface InteractivePrompt {
  /** `agents`: Claude Code's background sessions screen (a list to open, not a question). */
  kind: 'question' | 'confirm' | 'agents'
  question: string
  options: PromptOption[]
  multiSelect: boolean
  startLine?: number
}

export interface ParsedTranscript {
  messages: ChatMessage[]
  busy: boolean
  statusLine: string
  rawLineCount: number
  prompt?: InteractivePrompt
}

export interface ArtifactRef {
  raw: string
  resolved: string
  line?: number
  kind: 'text' | 'image' | 'binary'
  /** Other places the file may be: a `sandbox:/mnt/data/x` link (an agent's own sandbox) is
   *  looked for by its name in the agent's folder too. */
  alt?: string[]
}

export type InlineSpan =
  | { type: 'text'; text: string }
  | { type: 'bold'; text: string }
  | { type: 'italic'; text: string }
  | { type: 'strike'; text: string }
  | { type: 'code'; text: string }
  | { type: 'link'; label: string; url: string }
  | { type: 'path'; ref: ArtifactRef }

export type MdBlock =
  | { type: 'heading'; level: number; spans: InlineSpan[] }
  | { type: 'code'; lang: string; code: string }
  | { type: 'blockquote'; spans: InlineSpan[] }
  | { type: 'list'; ordered: boolean; items: InlineSpan[][]; checked?: (boolean | null)[] }
  | { type: 'table'; headers: InlineSpan[][]; rows: InlineSpan[][][] }
  | { type: 'hr' }
  | { type: 'paragraph'; spans: InlineSpan[] }

const TEXT_EXTS = new Set([
  'md', 'markdown', 'mdx', 'txt', 'text', 'json', 'jsonc', 'jsonl', 'yaml', 'yml', 'toml',
  'rs', 'ts', 'tsx', 'mts', 'cts', 'js', 'jsx', 'mjs', 'cjs', 'svelte', 'vue', 'py', 'pyi',
  'sh', 'bash', 'zsh', 'fish', 'ps1', 'bat', 'cmd', 'log', 'diff', 'patch', 'css', 'scss',
  'less', 'html', 'htm', 'xml', 'svg', 'sql', 'ini', 'conf', 'cfg', 'env', 'properties',
  'go', 'java', 'kt', 'kts', 'c', 'h', 'cc', 'cpp', 'hpp', 'cs', 'rb', 'php', 'swift',
  'dart', 'lua', 'r', 'ex', 'exs', 'zig', 'nix', 'tf', 'hcl', 'csv', 'tsv', 'lock',
  'gradle', 'mk', 'cmake', 'dockerfile', 'gitignore', 'editorconfig',
])

const TEXT_BASENAMES = new Set([
  'dockerfile', 'makefile', 'gnumakefile', 'rakefile', 'gemfile', 'procfile',
  'readme', 'license', 'changelog', 'authors', 'notice', 'cmakelists.txt',
])

const IMAGE_EXTS = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'bmp', 'ico', 'avif', 'heic'])

export function classifyFilePath(path: string): 'text' | 'image' | 'binary' {
  const clean = path.split(/[?#]/)[0].replace(/:\d+(?::\d+)?$/, '')
  const base = clean.split('/').pop() ?? ''
  const low = base.toLowerCase()
  if (TEXT_BASENAMES.has(low)) return 'text'
  const dot = low.lastIndexOf('.')
  if (dot <= 0) return 'text'
  const ext = low.slice(dot + 1)
  if (IMAGE_EXTS.has(ext)) return 'image'
  if (TEXT_EXTS.has(ext)) return 'text'
  return 'binary'
}

/** Where in the file, after its name: `:12`, `:12:5`, `:12-20`, `#L12`, `#L12-L20`. */
const PLACE = /(?::\d+(?:[:-]\d+)?|#L\d+(?:-L?\d+)?)$/

/** The file an address names (`sandbox:`, `file://`, an editor's `vscode://file/…`); null when it is
 *  of another kind. */
export function linkedPath(uri: string): string | null {
  if (/^(?:sandbox:|file:\/)/i.test(uri)) return uri
  const editor = /^(?:vscode|vscode-insiders|cursor|windsurf|zed):\/\/file(\/.+)$/i.exec(uri)
  return editor ? `file://${editor[1]}` : null
}

export function resolveRemotePath(rawPath: string, cwd: string): string {
  let p = rawPath.trim()
  if (/^(?:file:\/|sandbox:)/i.test(p)) {
    // `file://host/path` names the host too (ls --hyperlink).
    p = p.replace(/^(?:file:\/\/[^/]*|file:|sandbox:(?:\/\/(?=\/))?)/i, '')
    try {
      p = decodeURIComponent(p)
    } catch {
      // keep raw
    }
  }
  p = p.replace(PLACE, '')
  if (p.startsWith('/')) return normalizePosix(p)
  if (p.startsWith('~/')) return p
  const base = (cwd || '/').replace(/\/+$/, '')
  // Relative to the home folder, whose place is not known here.
  if (base === '~' || base.startsWith('~/')) return `~${normalizePosix(`${base.slice(1)}/${p}`)}`
  return normalizePosix(`${base}/${p}`)
}

function normalizePosix(path: string): string {
  const parts = path.split('/')
  const out: string[] = []
  for (const part of parts) {
    if (!part || part === '.') continue
    if (part === '..') {
      if (out.length) out.pop()
    } else {
      out.push(part)
    }
  }
  return '/' + out.join('/')
}

/** Strip ANSI escape codes (defense in depth on top of Rust strip_ansi). */
export function stripAnsi(input: string): string {
  return input
    // eslint-disable-next-line no-control-regex
    .replace(/\x1b\[[0-9;?]*[ -/]*[@-~]/g, '')
    // eslint-disable-next-line no-control-regex
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g, '')
    // eslint-disable-next-line no-control-regex
    .replace(/\x1b[()][A-Za-z0-9]/g, '')
    // eslint-disable-next-line no-control-regex
    .replace(/\x1b[@-Z\\-_]/g, '')
    .replace(/\r\n/g, '\n')
    .replace(/\r/g, '')
}

export const DEFAULT_ATTACHMENT_PROMPT =
  'Attached files (uploaded via Omnimea SFTP) — read/inspect them as part of this request:'

/** Format an outgoing prompt with an editable, slash-command-safe system attachment notice at the END. */
export function formatAgentPrompt(userText: string, remotePaths: string[], systemPrompt?: string): string {
  const cleanText = userText.replace(/\r\n/g, '\n').trimEnd()
  if (remotePaths.length === 0) return cleanText
  const rawPrompt = (systemPrompt ?? DEFAULT_ATTACHMENT_PROMPT)
    .replace(/\r\n/g, '\n')
    .replace(/\n+/g, ' ')
    .trim()
    .replace(/^\/+/, '')
  const safePrompt = rawPrompt || DEFAULT_ATTACHMENT_PROMPT
  const header =
    safePrompt.startsWith('[') && safePrompt.endsWith(']')
      ? safePrompt
      : `[${safePrompt}]`
  const list = remotePaths.map((p) => `- ${p}`).join('\n')
  return cleanText ? `${cleanText}\n\n${header}\n${list}` : `${header}\n${list}`
}

/** Separate a user message's main text from its trailing Omnimea attachment & system prompt block. */
export function splitUserAttachments(text: string): {
  body: string
  attachments: string[]
  systemNote?: string
} {
  // Match `[...]` (even if wrapped across lines in narrow 52-col tmux) followed by `- /path` list at the end.
  const marker = /(?:\n\s*\n|\n|^)\s*\[([^\]]+)\]\s*\n([\s\S]+?)\s*$/
  const m = text.match(marker)
  if (!m) return { body: text, attachments: [] }
  const tail = m[2]
  const rawItems: string[] = []
  for (const rawLine of tail.split('\n')) {
    const trimmed = rawLine.trim()
    if (!trimmed) continue
    if (/^-\s*(?:$|\/|~\/)/.test(trimmed)) {
      rawItems.push(trimmed.replace(/^-\s*/, ''))
    } else if (rawItems.length > 0 && /^[^\s]+$/.test(trimmed)) {
      rawItems[rawItems.length - 1] += trimmed
    } else {
      return { body: text, attachments: [] }
    }
  }
  const attachments = rawItems.filter((a) => a.startsWith('/') || a.startsWith('~/'))
  if (attachments.length === 0) return { body: text, attachments: [] }
  const systemNote = m[1].replace(/\s+/g, ' ').trim()
  const body = text.slice(0, m.index).trim()
  return { body, attachments, systemNote }
}

const SPINNER_RE = /[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏◐◓◑◒⣾⣽⣻⢿⡿⣟⣯⣷]/
const BUSY_RE =
  /\b(esc to interrupt|ctrl\+c to interrupt|thinking\.\.\.|thinking…|working\.\.\.|working…|generating\.\.\.|generating…|running tool|alt\+m to send immediately)\b/i
const RULE_RE = /^[\s─━═\-─_┄┈╌╍╭╮╰╯┌┐└┘├┤┬┴┼│┃]+$/
const CHROME_FOOTER_RE =
  /^(?:\?\s*for shortcuts|shift\+tab|ctrl\+c|bypass permissions|accept edits|plan mode|auto-accept|context:\s*\d|tokens:|\/\w+\s+for\s+commands|press\s+enter|esc\s+to\s+cancel|press\s+up\s+to\s+edit\s+queued|↑\/↓\s*navigate|no matches|complete|▸\s+\/.*\(alt\+m|tab\s+agents\s+ctrl\+p|\/update\s+to\s+upgrade|●\s*tip\s+run\s+\/connect|┃\s*ask\s+anything|┃\s*build\s*·|╹▀+|[█▀▄░▒▓\s]{6,}$)/i
const MODEL_STATUS_RE =
  /^\s*(?:Gemini\s+\d[\w\s.-]*·\s*(?:high|medium|low|fast)|Claude\s+(?:Opus|Sonnet|Haiku)[\w\s.-]*|GPT-\d[\w\s.-]*)(?:\s*[│|•].*)?$/i
const INLINE_SPINNER_TAIL_RE =
  /\s*[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏◐◓◑◒⣾⣽⣻⢿⡿⣟⣯⣷]\s*(?:Working|Thinking|Running|Generating|Searching|Reading|Editing|Waiting)[^\n]*/gi
const TIP_CHROME_RE = /^\s*[└⎿]\s*Tip:/i
const QUOTA_MODAL_RE =
  /^\s*(?:Models\s*&\s*Quota|GEMINI\s+MODELS|CLAUDE\s+(?:AND\s+GPT\s+)?MODELS|(?:Weekly|Five\s+Hour|5-hour)\s+Limit\s+Remaining\b.*|Refreshes\s+in\s+\d+.*|Quota\s+available|Press\s+Esc\s+to\s+close)\s*$/i

const SYSTEM_NOTICE_RE =
  /^\s*(?:Broadcast message from\s+\S+|The system (?:will|is going to)\s+(?:reboot|power off|halt|shut down)|\[System\]\s*|System (?:notification|message):)/i

const USER_PROMPT_RES: RegExp[] = [
  /^\s*[❯›]\s+(.+)$/,
  /^\s*(?:You|User|Вы)\s*[:>]\s+(.+)$/i,
  /^\s*aider>\s+(.+)$/i,
  /^\s*>{1,2}\s+(\S.*)$/,
]

const EMPTY_PROMPT_RE = /^\s*[❯›>]\s*$/

// Antigravity CLI, Claude Code, Codex, OpenCode, Gemini reasoning & tool summaries
const REASONING_LINE_RE =
  /^\s*(?:[◦○•●⏺◆✦▸▶⚙]\s*)?(Thought for\s+[^(\n]+(?:\([^)]*\))?|Thinking\.{0,3}…?|Reasoning:?.*|Explored\s+\d+\s+files?.*|Ran\s+\d+\s+commands?.*|Ran\s+\([^)]*\).*|Edited\s+\d+\s+files?.*|Read\s+\d+\s+files?.*|Created\s+\d+\s+files?.*|Updated\s+\d+\s+files?.*|Searched\s+.*|Checked\s+.*)$/i

const TOOL_CALL_WORD_RE =
  /^\s*(?:[⏺●◆✦•*◦]\s*)?(Read|Write|Edit|MultiEdit|Bash|Run|Command|Shell|Search|Grep|Glob|LS|List|Fetch|WebFetch|WebSearch|Task|Agent|TodoWrite|Plan|Patch|Diff|ApplyPatch|Thinking)\s*(?:\(([^)]*)\)|:\s*(.*))$/
const TOOL_OUTPUT_RE = /^\s*(?:⎿|└─?|├─?|│|┃)\s?(.*)$/
const AGENT_MARKER_RE = /^\s*(?:[⏺●◆✦•]|Claude:|Codex:|Assistant:|Agent:|Gemini:|Aider:|OpenCode:|Goose:|Cline:)\s?(.*)$/i
const EXPAND_HINT_RE = /\(ctrl\+o to expand\)\s*$/i

function isShellPromptLine(line: string, agent: AgentKind): RegExpMatchArray | null {
  if (agent !== 'tmux') return null
  return line.match(/^\s*(?:[\w.-]+@[\w.-]+:[^$#%\n]*\s*)?[$#%]\s+(.+)$/)
}

function stableId(role: string, idx: number, text: string): string {
  let h = 2166136261
  const key = `${role}:${idx}:${text.slice(0, 120)}`
  for (let i = 0; i < key.length; i++) {
    h ^= key.charCodeAt(i)
    h = Math.imul(h, 16777619)
  }
  return `m-${idx}-${(h >>> 0).toString(36)}`
}

function isStructuralLine(line: string): boolean {
  const t = line.trim()
  if (!t) return true
  return (
    /^#{1,6}\s+/.test(t) ||
    /^```/.test(t) ||
    /^>\s?/.test(t) ||
    /^[-*+]\s+/.test(t) ||
    /^\d+[.)]\s+/.test(t) ||
    /^\|.*\|$/.test(t) ||
    /^(?:---+|\*\*\*+|___+)$/.test(t) ||
    /^\[Attached files\b/i.test(t)
  )
}

/**
 * Unwrap hard line breaks introduced by narrow tmux panes (e.g. 55-80 cols) inside normal prose,
 * URLs, and file paths while keeping code fences, headings, lists, tables, and blank lines intact.
 */
export function unwrapProse(text: string): string {
  const rawLines = text.split('\n')
  const out: string[] = []
  let inFence = false

  for (let i = 0; i < rawLines.length; i++) {
    let line = rawLines[i]
    if (/^\s*```/.test(line)) {
      inFence = !inFence
      out.push(line.trimStart())
      continue
    }
    if (inFence) {
      out.push(line)
      continue
    }

    // Strip uniform 2-space TUI left margin on non-code lines.
    const trimmed = line.replace(/^ {1,3}(?=\S)/, '').trimEnd()
    if (!trimmed) {
      out.push('')
      continue
    }

    if (out.length === 0 || !out[out.length - 1] || isStructuralLine(trimmed)) {
      out.push(trimmed)
      continue
    }

    const prev = out[out.length - 1]
    if (isStructuralLine(prev) && !/^[-*+]\s+/.test(prev) && !/^\d+[.)]\s+/.test(prev)) {
      out.push(trimmed)
      continue
    }

    // Rejoin URLs, filesystem paths, filenames, or CLI flags split across narrow tmux width WITHOUT adding a space.
    const prevEndsUrl = /(?:^|[\s(\[<'"`])https?:\/\/\S+$/.test(prev) || /https?:\/?$/.test(prev)
    const firstTok = trimmed.match(/^([^\s]+)/)?.[1] ?? ''
    const firstTokBare = firstTok.replace(/[),.;:!?\]>]+$/, '')
    const nextStartsUrlFrag =
      (/https?:\/?$/.test(prev) && trimmed.startsWith('/')) ||
      (firstTokBare.length > 0 &&
        /^[A-Za-z0-9._~:/?#\[\]@!$&'*+,;=%-]+$/.test(firstTokBare) &&
        !/^[A-Z][a-z]{2,}$/.test(firstTokBare) &&
        !(firstTokBare.length === 1 && /^[A-Z]$/.test(firstTokBare) && trimmed.length > 2 && /^\S\s+[А-ЯЁа-яёA-Za-z]/.test(trimmed)))
    const prevEndsBrokenToken =
      /(?:[A-Za-z0-9_.-]+\.|--[a-z0-9-]+-|[/.~_])$/.test(prev) && /^[0-9a-zA-Z_/-]/.test(trimmed)
    const prevEndsPurePath = /(?:\/|~\/)\S+$/.test(prev) && !/\s/.test(trimmed) && /^[A-Za-z0-9._/@+-]+$/.test(trimmed)
    const prevEndsHyphenWord = /[A-Za-zА-Яа-яЁё0-9]-$/.test(prev) && /^[A-Za-zА-Яа-яЁё0-9]/.test(trimmed)

    if ((prevEndsUrl && nextStartsUrlFrag) || prevEndsBrokenToken || prevEndsPurePath || prevEndsHyphenWord) {
      out[out.length - 1] = prev + trimmed
    } else {
      out[out.length - 1] = `${prev} ${trimmed}`
    }
  }

  return out.join('\n').replace(/\n{3,}/g, '\n\n').trim()
}

/** Parse cleaned tmux pane capture into structured chat turns, collapsible reasoning & system alerts. */
export function parseTranscript(raw: string, agent: AgentKind): ParsedTranscript {
  const clean = stripAnsi(raw)
  const rawLines = clean.split('\n')

  let end = rawLines.length
  while (end > 0 && !rawLines[end - 1].trim()) end--

  // Claude Code's background sessions screen is not a conversation: its section titles, hints and
  // task rows must not turn into chat bubbles (nor its prose into a model name). Rows go to the card.
  const agentsView = detectClaudeAgentsView(rawLines.slice(0, end))
  if (agentsView) return { messages: [], busy: false, statusLine: '', rawLineCount: rawLines.length, prompt: agentsView }

  let busy = false
  let statusLine = ''

  const scanStart = Math.max(0, end - 12)
  for (let i = end - 1; i >= scanStart; i--) {
    const line = rawLines[i].trim()
    if (!line) continue
    if (SPINNER_RE.test(line) || BUSY_RE.test(line)) {
      busy = true
      if (!statusLine) statusLine = line.replace(SPINNER_RE, '').trim() || line
    }
  }

  // Strip trailing TUI prompt box, autocomplete menus, model status bar, and dividers.
  while (end > 0) {
    const line = rawLines[end - 1].trim()
    if (
      !line ||
      RULE_RE.test(line) ||
      EMPTY_PROMPT_RE.test(line) ||
      CHROME_FOOTER_RE.test(line) ||
      MODEL_STATUS_RE.test(line) ||
      (SPINNER_RE.test(line) && line.length < 140)
    ) {
      if ((SPINNER_RE.test(line) || BUSY_RE.test(line)) && !statusLine) {
        statusLine = line.replace(SPINNER_RE, '').trim() || line
        busy = true
      }
      end--
    } else {
      break
    }
  }

  // Detect active interactive TUI question/approval prompt BEFORE building chat messages so it
  // NEVER leaks into or duplicates inside the chat feed (it renders in the interactive Question Card).
  const prompt = detectInteractivePrompt(rawLines.slice(0, end))
  if (prompt && prompt.startLine !== undefined) {
    end = Math.min(end, prompt.startLine)
    while (end > 0 && (!rawLines[end - 1].trim() || RULE_RE.test(rawLines[end - 1].trim()))) end--
  }

  const lines = rawLines.slice(0, end)
  const messages: ChatMessage[] = []
  let current: ChatMessage | null = null
  let activeTool: ToolBlock | null = null
  let inFence = false

  const flushMessage = () => {
    if (!current) return
    current.text = current.role === 'agent' ? unwrapProse(current.text) : current.text.replace(/^\n+|\n+$/g, '')
    for (const tb of current.tools) {
      tb.output = tb.output.replace(/^\n+|\n+$/g, '')
    }
    if (current.text || current.tools.length) {
      current.id = stableId(current.role, messages.length, current.text || current.tools[0]?.title || '')
      messages.push(current)
    }
    current = null
    activeTool = null
  }

  const ensureAgent = () => {
    if (!current || current.role !== 'agent') {
      flushMessage()
      current = { id: '', role: 'agent', text: '', tools: [] }
    }
  }

  for (let i = 0; i < lines.length; i++) {
    // Strip trailing inline model badge leaked onto the right side of a line (e.g. `   Gemini 4 Neon · high`).
    let line = lines[i].replace(/\s{3,}(?:Gemini\s+\d[\w\s.-]*·\s*(?:high|medium|low)|Claude\s+(?:Opus|Sonnet|Haiku)[\w\s.-]*)\s*$/i, '')
    let trimmed = line.trim()

    if (/^\s*```/.test(line)) {
      inFence = !inFence
    }

    if (
      !inFence &&
      trimmed &&
      (RULE_RE.test(trimmed) ||
        CHROME_FOOTER_RE.test(trimmed) ||
        MODEL_STATUS_RE.test(trimmed) ||
        TIP_CHROME_RE.test(trimmed) ||
        QUOTA_MODAL_RE.test(trimmed))
    ) {
      activeTool = null
      continue
    }

    if (!inFence && SPINNER_RE.test(line)) {
      const cleaned = line.replace(INLINE_SPINNER_TAIL_RE, '').trimEnd()
      if (!cleaned.trim() || SPINNER_RE.test(cleaned)) {
        if (i >= lines.length - 12) busy = true
        continue
      }
      line = cleaned
      trimmed = cleaned.trim()
    }

    // System notification (e.g. wall broadcast, reboot notice, [System]).
    if (!inFence && trimmed && SYSTEM_NOTICE_RE.test(trimmed)) {
      flushMessage()
      const sysLines = [trimmed]
      while (i + 1 < lines.length) {
        const next = lines[i + 1].trim()
        if (!next) {
          // Include the body line right after a `Broadcast message from ...` blank line if it's a reboot/wall body.
          const peek = (lines[i + 2] ?? '').trim()
          if (peek && SYSTEM_NOTICE_RE.test(peek)) {
            i++
            continue
          }
          break
        }
        if (RULE_RE.test(next) || USER_PROMPT_RES.some((r) => r.test(next)) || REASONING_LINE_RE.test(next) || TOOL_CALL_WORD_RE.test(next)) {
          break
        }
        sysLines.push(next)
        i++
      }
      const sysText = unwrapProse(sysLines.join('\n'))
      messages.push({
        id: stableId('system', messages.length, sysText),
        role: 'system',
        text: sysText,
        tools: [],
      })
      continue
    }

    // Detect user turn prompt (never treat numbered TUI menu cursor lines like "> 1. Option" as user messages!).
    if (!inFence && !/^\s*[❯›>]\s+(?:\[[ xX✓✔]\]\s*)?\d+[.)]\s+/.test(line)) {
      let userText: string | null = null
      const shellMatch = isShellPromptLine(line, agent)
      const ocBarMatch =
        agent === 'opencode' && /^\s*┃\s{2,}(\S.*)$/.test(line) && !/^\s*┃\s+(?:Ask anything|Build\s*·|Plan\s*·)/i.test(line)
          ? line.match(/^\s*┃\s{2,}(.+)$/)
          : null
      if (ocBarMatch) {
        flushMessage()
        const ocLines: string[] = [ocBarMatch[1].trimEnd()]
        while (i + 1 < lines.length && /^\s*┃/.test(lines[i + 1])) {
          const inner = lines[i + 1].replace(/^\s*┃\s?/, '').trimEnd()
          if (/^(?:Ask anything|Build\s*·|Plan\s*·)/i.test(inner.trim())) break
          ocLines.push(inner.trim())
          i++
        }
        current = { id: '', role: 'user', text: ocLines.join('\n').trim(), tools: [] }
        flushMessage()
        continue
      }
      if (shellMatch) {
        userText = shellMatch[1]
      } else {
        for (const re of USER_PROMPT_RES) {
          const m = line.match(re)
          if (m) {
            userText = m[1]
            break
          }
        }
      }
      if (userText !== null) {
        flushMessage()
        current = { id: '', role: 'user', text: userText.trimEnd(), tools: [] }
        // Collect indented continuation lines of a multi-line user prompt (including blank-line-separated `[...]` attachment blocks!).
        while (i + 1 < lines.length) {
          const next = lines[i + 1]
          const nt = next.trim()
          if (!nt) {
            const after = lines[i + 2]
            const at = after?.trim() ?? ''
            if (
              after &&
              /^(?:\s{2,}|\t)/.test(after) &&
              at &&
              !RULE_RE.test(at) &&
              !SYSTEM_NOTICE_RE.test(at) &&
              !REASONING_LINE_RE.test(after) &&
              !TOOL_CALL_WORD_RE.test(after) &&
              !AGENT_MARKER_RE.test(after) &&
              !CHROME_FOOTER_RE.test(at) &&
              !MODEL_STATUS_RE.test(at) &&
              !USER_PROMPT_RES.some((r) => r.test(after)) &&
              !isShellPromptLine(after, agent)
            ) {
              current.text += '\n'
              i++
              continue
            }
            break
          }
          const nextClean = SPINNER_RE.test(next) ? next.replace(INLINE_SPINNER_TAIL_RE, '').trimEnd() : next.trimEnd()
          const ntClean = nextClean.trim()
          if (!ntClean) {
            if (SPINNER_RE.test(next)) busy = true
            break
          }
          if (
            RULE_RE.test(ntClean) ||
            SYSTEM_NOTICE_RE.test(ntClean) ||
            TIP_CHROME_RE.test(ntClean) ||
            QUOTA_MODAL_RE.test(ntClean) ||
            CHROME_FOOTER_RE.test(ntClean) ||
            MODEL_STATUS_RE.test(ntClean) ||
            REASONING_LINE_RE.test(nextClean) ||
            TOOL_CALL_WORD_RE.test(nextClean) ||
            AGENT_MARKER_RE.test(nextClean) ||
            USER_PROMPT_RES.some((r) => r.test(nextClean)) ||
            isShellPromptLine(nextClean, agent)
          ) {
            break
          }
          const openParens = (current.text.match(/\(/g)?.length ?? 0) - (current.text.match(/\)/g)?.length ?? 0)
          const openBrackets = (current.text.match(/\[/g)?.length ?? 0) - (current.text.match(/\]/g)?.length ?? 0)
          const isIndented = /^(?:\s{2,}|\t)/.test(next)
          const isWrappedTail =
            (openParens > 0 || openBrackets > 0) ||
            (!/[.!?…:]$/.test(current.text.trimEnd()) && /^[a-zа-яё)\]»]/.test(ntClean) && ntClean.length <= 48)
          if (isIndented || isWrappedTail) {
            // Strip uniform TUI hanging indent (e.g. 2 spaces under `> ` / `❯ `) so user bubbles never stair-step.
            const deindented = isIndented ? nextClean.replace(/^ {1,4}/, '') : ntClean
            const prevLines = current.text.split('\n')
            const prevLine = prevLines[prevLines.length - 1] ?? ''
            const prevTrim = prevLine.trimEnd()
            const isAttachOrList =
              /^(?:\[|-\s|\*\s|\d+[.)]\s|```|\/)/.test(deindented) ||
              /^(?:\[|-\s|\*\s|\d+[.)]\s|```|\/)/.test(prevTrim)
            // Keep explicit breaks (blank lines, short intentional lines, list/attachment items, or new sentence after .!?).
            // Unwrap narrow-tmux soft wraps cleanly with a single space.
            const looksSoftWrapped =
              !isAttachOrList &&
              prevTrim.length >= 28 &&
              (!/[.!?…:]$/.test(prevTrim) || /^[a-zа-яё,);:\]]/.test(deindented))
            if (!isIndented) {
              current.text += ' ' + ntClean
            } else if (looksSoftWrapped) {
              current.text += ' ' + deindented
            } else {
              current.text += '\n' + deindented
            }
            i++
            if (SPINNER_RE.test(next)) {
              busy = true
              break
            }
          } else {
            break
          }
        }
        flushMessage()
        continue
      }
    }

    // Detect Antigravity / Claude / Codex / OpenCode reasoning & tool summary lines.
    if (!inFence && trimmed) {
      const reasonMatch = line.match(REASONING_LINE_RE)
      if (reasonMatch || EXPAND_HINT_RE.test(trimmed)) {
        ensureAgent()
        const cleanTitle = (reasonMatch ? reasonMatch[1] : trimmed)
          .replace(EXPAND_HINT_RE, '')
          .replace(/^[◦○•●⏺◆✦▸▶]\s*/, '')
          .trim()
        const isThinking = /^(?:thought|thinking|reasoning)/i.test(cleanTitle)
        activeTool = {
          title: cleanTitle,
          summary: cleanTitle,
          output: '',
          kind: isThinking ? 'thinking' : 'tool',
        }
        current!.tools.push(activeTool)
        continue
      }

      const toolWord = line.match(TOOL_CALL_WORD_RE)
      if (toolWord) {
        ensureAgent()
        const name = toolWord[1]
        const arg = (toolWord[2] ?? toolWord[3] ?? '').trim()
        const kind: ToolBlock['kind'] = /^thinking$/i.test(name) ? 'thinking' : 'tool'
        activeTool = {
          title: arg ? `${name}(${arg})` : name,
          summary: arg || name,
          output: '',
          kind,
        }
        current!.tools.push(activeTool)
        continue
      }

      const toolOut = line.match(TOOL_OUTPUT_RE)
      if (toolOut && activeTool) {
        activeTool.output += (activeTool.output ? '\n' : '') + toolOut[1]
        continue
      }

      const agentMarker = line.match(AGENT_MARKER_RE)
      if (agentMarker) {
        ensureAgent()
        activeTool = null
        const body = agentMarker[1]
        if (body) {
          current!.text += (current!.text ? '\n' : '') + body
        }
        continue
      }
    }

    // Continuation inside an active tool block (indented lines right below tool header).
    if (activeTool && !inFence && (/^\s{2,}/.test(line) || !trimmed)) {
      if (trimmed || activeTool.output) {
        activeTool.output += (activeTool.output ? '\n' : '') + line.replace(/^\s{2}/, '')
        continue
      }
    } else if (activeTool && trimmed && !inFence) {
      activeTool = null
    }

    ensureAgent()
    if (!trimmed && !current!.text) continue
    current!.text += (current!.text ? '\n' : '') + line
  }

  flushMessage()

  return {
    messages,
    busy,
    statusLine,
    rawLineCount: rawLines.length,
    prompt,
  }
}

const AGENTS_VIEW_MARKS = [
  /your session moved to the background/i,
  /sessions that have a question or need your decision/i,
  /sessions at work, even after you exit/i,
  /finished sessions wait here for you to review/i,
  /describe a task for a new session/i,
  /space to reply\s*·\s*ctrl\+x to remove/i,
  /hand off a bigger task than you would chat through/i,
]
const AGENTS_SECTION_RE = /^(Needs input|Working|Completed)$/i
const AGENTS_FOOTER_RE = /ctrl\+x to remove|space to reply/i
/** Lines of the screen that are neither a section nor a session row. */
const AGENTS_CHROME_RE =
  /^(?:Sessions that have a question|Sessions at work|Finished sessions wait|Your session moved to the background|A different way to work with Claude|above so you know when it needs you|[❯›>]?\s*describe a task for a new session|.*ctrl\+x to remove|.*\? for shortcuts)/i

/**
 * Claude Code (2.1.3xx) background sessions screen ("agent view"): sections Needs input / Working /
 * Completed with one row per session, the selected one marked `❯`. Only while it is on screen: its
 * footer must be one of the last two lines, so the same text in the scrollback is ignored.
 */
export function detectClaudeAgentsView(rawLines: string[]): InteractivePrompt | undefined {
  const tail = rawLines.slice(-80).map((l) => l.replace(/\s+$/, ''))
  while (tail.length && !tail[tail.length - 1].trim()) tail.pop()
  const lastLines = tail.filter((l) => l.trim()).slice(-2)
  if (!lastLines.some((l) => AGENTS_FOOTER_RE.test(l))) return undefined
  const text = tail.join('\n')
  if (AGENTS_VIEW_MARKS.filter((r) => r.test(text)).length < 3) return undefined

  const options: PromptOption[] = []
  let group = ''
  for (const raw of tail) {
    const t = raw.trim()
    if (!t || RULE_RE.test(t)) continue
    const sec = t.match(AGENTS_SECTION_RE)
    if (sec) {
      group = sec[1]
      continue
    }
    if (AGENTS_CHROME_RE.test(t)) {
      // The empty-state paragraph after the sections belongs to none of them.
      if (/^A different way to work with Claude/i.test(t)) group = ''
      continue
    }
    if (!group) continue
    const selected = /^[❯›▸▶>]\s/.test(t)
    const label = t
      .replace(/^[❯›▸▶>]\s*/, '')
      .replace(/^[✻✶✳✢✽·*●○◐◓◑◒⏸⏵]\s*/u, '')
      .replace(/\s{2,}/g, ' · ')
    if (label) options.push({ index: options.length + 1, label, selected, group })
  }
  return { kind: 'agents', question: '', options, multiSelect: false }
}

/**
 * Detect an active interactive TUI question / approval prompt near the bottom of the tmux pane
 * (Antigravity CLI `ask_question`, Claude Code `AskUserQuestion`/Allow, Codex/Gemini menus, y/n).
 */
export function detectInteractivePrompt(rawLines: string[]): InteractivePrompt | undefined {
  const windowSize = 48
  const offset = Math.max(0, rawLines.length - windowSize)
  const tail = rawLines.slice(offset).map((l) => l.replace(/\s+$/, ''))
  while (tail.length && !tail[tail.length - 1].trim()) tail.pop()
  if (tail.length === 0) return undefined

  const optRe = /^\s*([❯›▸▶>])?\s*(?:(\[[ xX✓✔]\])\s*)?(\d+)[.)]\s+(.+)$/
  const hintRe = /(?:enter\s+to\s+(?:select|confirm|submit)|↑\/↓|navigate|tab\s+to|space\s+to|esc\s+to\s+cancel|select\s+an?\s+option|write-in\.\.\.|write-in…)/i
  const qHeaderRe = /^(?:question(?:\s+\d+\/\d+)?:?$|question\s+\d+\/\d+:\s*.+)/i

  const matches: Array<{ lineIdx: number; selected: boolean; checked?: boolean; num: number; label: string }> = []
  let hasNavHint = false
  let hasQuestionHeader = false
  for (let i = 0; i < tail.length; i++) {
    const line = tail[i]
    const trimmed = line.trim()
    if (hintRe.test(line)) hasNavHint = true
    if (qHeaderRe.test(trimmed)) hasQuestionHeader = true
    const m = line.match(optRe)
    if (m) {
      const selected = Boolean(m[1])
      const checked = m[2] ? !m[2].includes(' ') : undefined
      const num = Number(m[3])
      const label = m[4].trim()
      if (num >= 1 && num <= 12 && label.length > 0) {
        matches.push({ lineIdx: i, selected, checked, num, label })
      }
    }
  }

  if (matches.length >= 2) {
    let run: typeof matches = []
    for (const m of matches) {
      if (m.num === 1) {
        run = [m]
      } else if (
        run.length > 0 &&
        m.num === run[run.length - 1].num + 1 &&
        m.lineIdx - run[run.length - 1].lineIdx <= 10
      ) {
        run.push(m)
      }
    }
    const lastOptLine = run.length ? run[run.length - 1].lineIdx : -1
    const hasCursor = run.some((r) => r.selected)
    const isNearBottom = lastOptLine >= tail.length - 12
    // Ensure the question is STILL active at the bottom (no agent reply, thinking/tool line, or new user prompt after it!).
    let answeredAlready = false
    for (let k = lastOptLine + 1; k < tail.length; k++) {
      const lt = tail[k].trim()
      if (!lt || RULE_RE.test(lt) || CHROME_FOOTER_RE.test(lt) || MODEL_STATUS_RE.test(lt) || hintRe.test(lt)) continue
      if (
        AGENT_MARKER_RE.test(tail[k]) ||
        REASONING_LINE_RE.test(tail[k]) ||
        TOOL_CALL_WORD_RE.test(tail[k]) ||
        USER_PROMPT_RES.some((r) => r.test(tail[k]))
      ) {
        answeredAlready = true
        break
      }
    }
    if (run.length >= 2 && isNearBottom && !answeredAlready && (hasCursor || hasNavHint || hasQuestionHeader)) {
      const firstIdx = run[0].lineIdx
      let startIdx = firstIdx
      const qLines: string[] = []
      for (let j = firstIdx - 1; j >= Math.max(0, firstIdx - 14); j--) {
        const t = tail[j].trim()
        if (!t) {
          if (qLines.length) {
            let k = j - 1
            while (k >= 0 && !tail[k].trim()) k--
            if (k >= 0 && /^question$/i.test(tail[k].trim())) {
              startIdx = k
            }
            break
          }
          startIdx = j
          continue
        }
        if (/^[─━═╭╮╰╯┌┐└┘├┤┬┴┼│┃_-]{6,}$/.test(t)) break
        if (/^question$/i.test(t)) {
          startIdx = j
          break
        }
        startIdx = j
        qLines.unshift(t.replace(/^[?❯›●◆✦•]\s*/, ''))
        if (/^question\s+\d+\/\d+:/i.test(t)) {
          let k = j - 1
          while (k >= 0 && !tail[k].trim()) k--
          if (k >= 0 && /^question$/i.test(tail[k].trim())) {
            startIdx = k
          }
          break
        }
      }

      const options: PromptOption[] = run.map((r, idx) => {
        const nextLine = idx + 1 < run.length ? run[idx + 1].lineIdx : Math.min(tail.length, r.lineIdx + 5)
        const extra: string[] = []
        for (let k = r.lineIdx + 1; k < nextLine; k++) {
          const lt = tail[k].trim()
          if (!lt || /^[─━═_-]{6,}$/.test(lt) || CHROME_FOOTER_RE.test(lt) || MODEL_STATUS_RE.test(lt)) break
          if (/(?:enter\s+to\s+(?:select|confirm|submit)|↑\/↓|esc\s+to\s+cancel)/i.test(lt)) break
          extra.push(lt)
        }
        const fullLabel = [r.label, ...extra].join(' ').replace(/\s{2,}/g, ' ').trim()
        const isOther = /^(?:other|type something|write-in|custom|другое|свой вариант|ввести свой)/i.test(fullLabel)
        return {
          index: r.num,
          label: fullLabel,
          selected: r.selected,
          checked: r.checked,
          key: String(r.num),
          isOther,
        }
      })
      const multiSelect = options.some((o) => o.checked !== undefined)
      return {
        kind: 'question',
        question: qLines.join(' ').replace(/\s{2,}/g, ' ').trim(),
        options,
        multiSelect,
        startLine: offset + startIdx,
      }
    }
  }

  for (let i = tail.length - 1; i >= Math.max(0, tail.length - 5); i--) {
    const t = tail[i].trim()
    if (!t || /^[─━═_-]{6,}$/.test(t)) continue
    if (/(?:\[y\/n\]|\(y\/n\)|\[Y\/n\]|\[y\/N\]|\(Y\/n\)|\(y\/N\))\s*:?\s*$/i.test(t)) {
      return {
        kind: 'confirm',
        question: t.replace(/\s*(?:\[y\/n\]|\(y\/n\))\s*:?\s*$/i, '').trim(),
        options: [
          { index: 1, label: 'Yes (y)', selected: true, key: 'y' },
          { index: 2, label: 'No (n)', selected: false, key: 'n' },
        ],
        multiSelect: false,
        startLine: offset + i,
      }
    }
    break
  }

  return undefined
}

// The files a text names: file:///… and sandbox:/…, ~/…, /abs/path, ./rel, dir/file.ext, file.ext of
// a known kind, each with its place (:12). Names are in any language.
const SEG = String.raw`[\p{L}\p{N}\p{M}._@+~=-]+`
const NAME = String.raw`[\p{L}\p{N}\p{M}._@-]+`
const AT = String.raw`(?::\d+(?:[:-]\d+)?|#L\d+(?:-L?\d+)?)?`
const KNOWN =
  '(?:md|txt|jsonl?|ya?ml|toml|rs|tsx?|jsx?|cjs|mjs|svelte|vue|py|ipynb|sh|ps1|bat|log|diff|patch|pdf|png|jpe?g|gif|webp|svg|bmp|ico|mp[34]|mov|webm|wav|docx?|xlsx?|pptx?|odt|zip|gz|tgz|tar|7z|apk|exe|msi|deb|html?|csv|tsv|s?css|go|java|kt|cpp|hpp|rb|php|sql|xml|ini|conf|cfg|lock)'
const PATH_REGEX = new RegExp(
  [
    String.raw`(?<![\p{L}\p{N}])(?:file:\/\/|sandbox:)[^\s\x60'"<>()\[\]{}«»“”„‘’│┃|…]+`,
    String.raw`(?<![\p{L}\p{N}._~\/-])~(?:\/${SEG})+\/?${AT}`,
    // Not after a drive or a scheme (C:/x, ssh:/x), nor inside another path.
    String.raw`(?<![\p{L}\p{N}._~\/-])(?<![A-Za-z]:)(?:(?:\/${SEG}){2,}|\/${NAME}\.${KNOWN}(?![\p{L}\p{N}_]))${AT}`,
    String.raw`(?<![\p{L}\p{N}._~\/-])\.{1,2}(?:\/${SEG})+${AT}`,
    String.raw`(?<![\p{L}\p{N}._~\/@-])${NAME}(?:\/${SEG})+\.[A-Za-z][A-Za-z0-9]{0,9}(?![\p{L}\p{N}_])${AT}`,
    String.raw`(?<![\p{L}\p{N}._~\/@-])${NAME}\.${KNOWN}(?![\p{L}\p{N}_\/])${AT}`,
  ].join('|'),
  'gu',
)

const URL_REGEX = /[a-z][a-z0-9+.-]*:\/\/[^\s<>()[\]`'"]+/gi

/** The file paths in a text, with where they are; those inside other addresses are not files. */
export function findPaths(text: string): { index: number; text: string }[] {
  const plain = text.replace(URL_REGEX, (u) => (/^file:/i.test(u) ? u : ' '.repeat(u.length)))
  const out: { index: number; text: string }[] = []
  for (const m of plain.matchAll(PATH_REGEX)) {
    const ref = makeArtifactRef(m[0], '')
    if (ref) out.push({ index: m.index, text: ref.raw })
  }
  return out
}

function trimTrailingPunct(s: string): string {
  return s.replace(/[.,;:!?)]+$/, '')
}

function makeArtifactRef(rawMatch: string, cwd: string): ArtifactRef | null {
  const cleaned = trimTrailingPunct(rawMatch)
  if (/^(?:\/dev\/(?:null|zero|stdin|stdout|stderr|tty|fd\/\d+)|\/proc\/)/i.test(cleaned)) return null
  if (!cleaned || cleaned.startsWith('http://') || cleaned.startsWith('https://')) return null
  if (/^v?\d+\.\d+\.\d+/.test(cleaned) || /[-_]\d+\.\d+(?:\.\d+)?$/.test(cleaned)) return null
  const base = cleaned.split('/').pop() ?? ''
  // Avoid false-positive 1-char fragments like `/d`.
  if (base.length < 2) return null
  // Relative strings without leading `/`, `./`, `../`, `~/`, `file://` must have a file extension or known filename
  // so inline code like `CLI/tmux` or `5h/weekly` never becomes a bogus artifact chip.
  const hasPathPrefix = /^(?:file:\/|sandbox:|\/|~\/|\.{1,2}\/)/i.test(cleaned)
  const baseNoLine = base.replace(PLACE, '')
  const hasFileExt = /\.[A-Za-z0-9]{1,10}$/.test(baseNoLine) || TEXT_BASENAMES.has(baseNoLine.toLowerCase())
  if (!hasPathPrefix && !hasFileExt) return null
  const lineMatch = cleaned.match(/(?::|#L)(\d+)(?:[:-]L?\d+)?$/)
  const line = lineMatch ? Number(lineMatch[1]) : undefined
  const resolved = resolveRemotePath(cleaned, cwd)
  // `sandbox:/mnt/data/report.html` (Codex): a file the agent wrote, named as in
  // its sandbox; on the host it is there or in the agent's folder.
  const inCwd = /^sandbox:/i.test(cleaned) && cwd ? resolveRemotePath(resolved.split('/').pop()!, cwd) : resolved
  return {
    raw: cleaned,
    resolved,
    line,
    kind: classifyFilePath(resolved),
    ...(inCwd !== resolved ? { alt: [inCwd] } : {}),
  }
}

/** Extract unique clickable file/artifact references from a message text (ignoring http(s) URLs). */
export function extractArtifactPaths(text: string, cwd: string): ArtifactRef[] {
  const seen = new Set<string>()
  const out: ArtifactRef[] = []
  for (const m of findPaths(text)) {
    const ref = makeArtifactRef(m.text, cwd)
    if (!ref) continue
    if (!seen.has(ref.resolved)) {
      seen.add(ref.resolved)
      out.push(ref)
    }
  }
  return out
}

/** The files of a message drawn again and again as it grows: only what came since the last whole
 *  line is looked through. `key`: the message. */
export function messagePaths(key: string, text: string, cwd: string): ArtifactRef[] {
  const was = pathsOf.get(key)
  const from = was && was.cwd === cwd && text.startsWith(was.done) ? was : { done: '', cwd, refs: [] as ArtifactRef[] }
  const end = text.lastIndexOf('\n') + 1
  const join = (refs: ArtifactRef[], more: string) => {
    const fresh = extractArtifactPaths(more, cwd).filter((r) => !refs.some((x) => x.resolved === r.resolved))
    return fresh.length ? [...refs, ...fresh] : refs
  }
  const known = end > from.done.length ? { done: text.slice(0, end), cwd, refs: join(from.refs, text.slice(from.done.length, end)) } : from
  // The latest used last; the oldest goes.
  pathsOf.delete(key)
  pathsOf.set(key, known)
  if (pathsOf.size > 200) pathsOf.delete(pathsOf.keys().next().value!)
  return join(known.refs, text.slice(known.done.length))
}
const pathsOf = new Map<string, { done: string; cwd: string; refs: ArtifactRef[] }>()

/** `[label](target)`: a web address, or a file on the host (absolute, relative or `sandbox:`). */
function linkSpan(label: string, target: string, cwd: string): InlineSpan {
  if (/^[\w-]+(?:\.[\w-]+)*\.(?:com|org|net|ru|io|dev|ai|app)(?:\/|$)/i.test(target)) return { type: 'link', label, url: `https://${target}` }
  let path = linkedPath(target)
  if (path === null && !/^(?:[a-z][a-z0-9+.-]*:|#)/i.test(target)) {
    path = target
    try {
      path = decodeURIComponent(target)
    } catch {
      // keep raw
    }
    if (!path.includes('/')) path = `./${path}`
  }
  const ref = path && makeArtifactRef(path, cwd)
  return ref ? { type: 'path', ref: { ...ref, raw: label } } : { type: 'link', label, url: target }
}

/** Parse inline Markdown spans (links, URLs, inline code, bold, italic, clickable file paths). */
export function parseInline(text: string, cwd: string): InlineSpan[] {
  const spans: InlineSpan[] = []
  // Match code, markdown links, bare https:// URLs, bold, italic BEFORE filesystem paths!
  const tokenRe =
    /(`[^`\n]+`|!?\[[^\]]+\]\((?:<[^>\n]+>|(?:[^()\s]|\([^()\s]*\))+)(?:\s+"[^"\n]*")?\)|https?:\/\/[^\s<>()[\]`'"]+|~~[^~\n]+~~|\*\*[^*\n]+\*\*|(?<![\p{L}\p{N}_/.])__[^_\n]+__(?![\p{L}\p{N}_/]|\.\w)|(?<!\*)\*[^*\n]+\*(?!\*))/gu
  let last = 0

  const pushTextWithPaths = (chunk: string) => {
    if (!chunk) return
    let pLast = 0
    for (const { index: idx, text: raw } of findPaths(chunk)) {
      const ref = makeArtifactRef(raw, cwd)
      if (!ref) continue
      if (idx > pLast) spans.push({ type: 'text', text: chunk.slice(pLast, idx) })
      spans.push({ type: 'path', ref })
      pLast = idx + raw.length
    }
    if (pLast < chunk.length) spans.push({ type: 'text', text: chunk.slice(pLast) })
  }

  // Emphasis around a link or a file (`**[report](x.md)**`): what opens stays a thing to open.
  const pushMarked = (type: 'bold' | 'italic', inner: string) => {
    const parts = parseInline(inner, cwd)
    if (!parts.some((p) => p.type === 'link' || p.type === 'path')) return void spans.push({ type, text: inner })
    for (const p of parts) spans.push(p.type === 'text' ? { type, text: p.text } : p)
  }

  for (const m of text.matchAll(tokenRe)) {
    const idx = m.index ?? 0
    if (idx > last) pushTextWithPaths(text.slice(last, idx))
    const tok = m[0]
    if (tok.startsWith('`') && tok.endsWith('`')) {
      const inner = tok.slice(1, -1)
      const ref =
        inner.length > 2 && !inner.includes(' ') && (inner.includes('/') || /\.[A-Za-z0-9]{1,8}(?::\d+)?$/.test(inner))
          ? makeArtifactRef(inner, cwd)
          : null
      if (ref && ref.raw === inner) {
        spans.push({ type: 'path', ref })
      } else {
        spans.push({ type: 'code', text: inner })
      }
    } else if (tok.startsWith('http://') || tok.startsWith('https://')) {
      const url = trimTrailingPunct(tok)
      spans.push({ type: 'link', label: url, url })
      const trailing = tok.slice(url.length)
      if (trailing) spans.push({ type: 'text', text: trailing })
    } else if (/^!?\[/.test(tok)) {
      const lm = /^!?\[([^\]]+)\]\((?:<([^>]+)>|(\S+?))(?:\s+"[^"]*")?\)$/.exec(tok)
      spans.push(lm ? linkSpan(lm[1].replace(/^`([^`]+)`$/, '$1'), lm[2] ?? lm[3], cwd) : { type: 'text', text: tok })
    } else if (tok.startsWith('~~') && tok.endsWith('~~')) {
      spans.push({ type: 'strike', text: tok.slice(2, -2) })
    } else if ((tok.startsWith('**') && tok.endsWith('**')) || (tok.startsWith('__') && tok.endsWith('__'))) {
      pushMarked('bold', tok.slice(2, -2))
    } else if (tok.startsWith('*') && tok.endsWith('*')) {
      pushMarked('italic', tok.slice(1, -1))
    } else {
      spans.push({ type: 'text', text: tok })
    }
    last = idx + tok.length
  }

  if (last < text.length) pushTextWithPaths(text.slice(last))
  return spans
}

const FENCE = /^\s*```([A-Za-z0-9_+-]*)\s*$/
const FENCE_END = /^\s*```\s*$/

/** `parseMarkdown` for a text that grows at its end (an answer being written): the blocks above the
 *  last blank line outside code are final and stay the same objects, so they are neither parsed nor
 *  drawn again. A long answer was parsed whole for every few letters. */
export function growingMarkdown(): (md: string, cwd: string) => MdBlock[] {
  let done = ''
  let at = ''
  let blocks: MdBlock[] = []
  return (md, cwd) => {
    if (cwd !== at || !md.startsWith(done)) {
      done = ''
      at = cwd
      blocks = []
    }
    let rest = md.slice(done.length)
    let code = false
    let final = 0
    for (let from = 0, nl = rest.indexOf('\n'); nl >= 0; from = nl + 1, nl = rest.indexOf('\n', from)) {
      const line = rest.slice(from, nl)
      if (code) code = !FENCE_END.test(line)
      else if (FENCE.test(line)) code = true
      else if (!line.trim()) final = nl + 1
    }
    if (final) {
      const whole = rest.slice(0, final)
      blocks = [...blocks, ...parseMarkdown(whole, cwd)]
      done += whole
      rest = rest.slice(final)
    }
    return rest.trim() ? [...blocks, ...parseMarkdown(rest, cwd)] : blocks
  }
}

/** Parse Markdown text into a safe declarative block AST (no innerHTML XSS surface). */
export function parseMarkdown(md: string, cwd: string): MdBlock[] {
  const lines = md.replace(/\r\n/g, '\n').split('\n')
  const blocks: MdBlock[] = []
  let i = 0

  while (i < lines.length) {
    const line = lines[i]
    const trimmed = line.trim()

    if (!trimmed) {
      i++
      continue
    }

    const fence = line.match(FENCE)
    if (fence) {
      const lang = fence[1] || ''
      const codeLines: string[] = []
      i++
      while (i < lines.length && !FENCE_END.test(lines[i])) {
        codeLines.push(lines[i])
        i++
      }
      if (i < lines.length) i++
      blocks.push({ type: 'code', lang, code: codeLines.join('\n') })
      continue
    }

    if (/^(?:---+|\*\*\*+|___+)$/.test(trimmed)) {
      blocks.push({ type: 'hr' })
      i++
      continue
    }

    const heading = line.match(/^(#{1,6})\s+(.+)$/)
    if (heading) {
      blocks.push({ type: 'heading', level: heading[1].length, spans: parseInline(heading[2].trim(), cwd) })
      i++
      continue
    }

    if (
      line.includes('|') &&
      i + 1 < lines.length &&
      /^\s*\|?[\s:-]+\|[\s|:-]*$/.test(lines[i + 1])
    ) {
      const splitRow = (r: string) =>
        r
          .trim()
          .replace(/^\|/, '')
          .replace(/\|$/, '')
          .split('|')
          .map((c) => parseInline(c.trim(), cwd))
      const headers = splitRow(line)
      i += 2
      const rows: InlineSpan[][][] = []
      while (i < lines.length && lines[i].includes('|') && lines[i].trim()) {
        rows.push(splitRow(lines[i]))
        i++
      }
      blocks.push({ type: 'table', headers, rows })
      continue
    }

    if (/^\s*>\s?/.test(line)) {
      const quoteLines: string[] = []
      while (i < lines.length && /^\s*>\s?/.test(lines[i])) {
        quoteLines.push(lines[i].replace(/^\s*>\s?/, ''))
        i++
      }
      blocks.push({ type: 'blockquote', spans: parseInline(quoteLines.join(' '), cwd) })
      continue
    }

    const ulMatch = line.match(/^\s*[-*+]\s+(.+)$/)
    const olMatch = line.match(/^\s*\d+[.)]\s+(.+)$/)
    if (ulMatch || olMatch) {
      const ordered = Boolean(olMatch)
      const re = ordered ? /^\s*\d+[.)]\s+(.+)$/ : /^\s*[-*+]\s+(.+)$/
      const items: InlineSpan[][] = []
      const checked: (boolean | null)[] = []
      let hasTask = false
      while (i < lines.length) {
        const m = lines[i].match(re)
        if (!m) break
        const rawItem = m[1]
        const taskM = !ordered ? rawItem.match(/^\[([ xX])\]\s+(.+)$/) : null
        if (taskM) {
          hasTask = true
          checked.push(taskM[1].toLowerCase() === 'x')
          items.push(parseInline(taskM[2], cwd))
        } else {
          checked.push(null)
          items.push(parseInline(rawItem, cwd))
        }
        i++
      }
      blocks.push(hasTask ? { type: 'list', ordered, items, checked } : { type: 'list', ordered, items })
      continue
    }

    const para: string[] = [trimmed]
    i++
    while (i < lines.length) {
      const next = lines[i]
      const nt = next.trim()
      if (
        !nt ||
        /^\s*```/.test(next) ||
        /^#{1,6}\s+/.test(next) ||
        /^\s*>\s?/.test(next) ||
        /^\s*[-*+]\s+/.test(next) ||
        /^\s*\d+[.)]\s+/.test(next) ||
        /^(?:---+|\*\*\*+|___+)$/.test(nt)
      ) {
        break
      }
      para.push(nt)
      i++
    }
    blocks.push({ type: 'paragraph', spans: parseInline(para.join(' '), cwd) })
  }

  return blocks
}
