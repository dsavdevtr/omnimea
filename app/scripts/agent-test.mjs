// Unit tests for src/agent/parser.ts and src/agent/history.ts (Node 24 native TS).
import assert from 'node:assert/strict'
import {
  classifyFilePath,
  detectInteractivePrompt,
  extractArtifactPaths,
  growingMarkdown,
  messagePaths,
  formatAgentPrompt,
  parseMarkdown,
  parseTranscript,
  resolveRemotePath, findPaths,
  splitUserAttachments,
  stripAnsi,
  unwrapProse,
} from '../src/agent/parser.ts'
import {
  MAX_AGE_MS,
  MAX_MESSAGES_PER_SESSION,
  checkpointMessages,
  loadAcpEntry,
  loadSessionHistory,
  mergeAcpReplay,
  mergeMessages,
  saveAcpHistory,
  saveSessionHistory,
} from '../src/agent/history.ts'
import { accountSwitch, quotaInfo, resetAt } from '../src/agent/quota.ts'

// 1. ANSI stripping
assert.equal(stripAnsi('\x1b[1;32mHello\x1b[0m \x1b]0;Title\x07world\r\n'), 'Hello world\n')

// 2. Transcript parsing: user turns, multi-line prompt, collapsible tool calls, markdown, busy status
const raw = [
  '\x1b[32m❯ Refactor parser.ts\x1b[0m',
  '  and add tests',
  '⏺ Read(src/agent/parser.ts)',
  '  ⎿  1: export function stripAnsi()',
  '     2: // clean ANSI',
  '⏺ Done! Updated `src/agent/parser.ts` and [docs/PLAN.md](file:///home/alice/proj/docs/PLAN.md).',
  '',
  '```rust',
  'fn ok() -> bool { true }',
  '```',
  '────────────────────────────────────',
  '❯ ',
  '? for shortcuts',
].join('\n')

const parsed = parseTranscript(raw, 'claude')
assert.equal(parsed.busy, false)
assert.equal(parsed.messages.length, 2)
assert.equal(parsed.messages[0].role, 'user')
assert.equal(parsed.messages[0].text, 'Refactor parser.ts\nand add tests')
assert.equal(parsed.messages[1].role, 'agent')
assert.equal(parsed.messages[1].tools.length, 1)
assert.equal(parsed.messages[1].tools[0].title, 'Read(src/agent/parser.ts)')
assert.match(parsed.messages[1].tools[0].output, /export function stripAnsi/)
assert.match(parsed.messages[1].text, /fn ok\(\)/)

// Busy indicator detection
const busyParsed = parseTranscript('❯ Build\n⠋ Compiling crates...\n(esc to interrupt)\n', 'claude')
assert.equal(busyParsed.busy, true)
assert.match(busyParsed.statusLine, /Compiling|interrupt/i)

// 3. Path resolution, classification, and Markdown AST
assert.equal(resolveRemotePath('docs/PLAN.md:42', '/home/alice/proj'), '/home/alice/proj/docs/PLAN.md')
assert.equal(resolveRemotePath('file:///tmp/out.pdf', '/home/alice/proj'), '/tmp/out.pdf')
assert.equal(classifyFilePath('/home/alice/proj/docs/PLAN.md'), 'text')
assert.equal(classifyFilePath('/home/alice/proj/reports/arch.pdf'), 'binary')
assert.equal(classifyFilePath('/home/alice/proj/shots/ui.png'), 'image')

const refs = extractArtifactPaths('See docs/PLAN.md and /var/log/app.log and reports/arch.pdf', '/home/alice/proj')
assert.deepEqual(
  refs.map((r) => [r.resolved, r.kind]),
  [
    ['/home/alice/proj/docs/PLAN.md', 'text'],
    ['/var/log/app.log', 'text'],
    ['/home/alice/proj/reports/arch.pdf', 'binary'],
  ],
)

const md = parseMarkdown('# Title\n\nCheck **bold** and `src/main.rs`.\n\n```ts\nconst x = 1\n```\n', '/home/alice/proj')
assert.equal(md[0].type, 'heading')
assert.equal(md[1].type, 'paragraph')
assert.ok(md[1].spans.some((s) => s.type === 'path' && s.ref.resolved === '/home/alice/proj/src/main.rs'))
assert.equal(md[2].type, 'code')
assert.equal(md[2].lang, 'ts')
// `sandbox:` links (Codex, 2026-12-14): a file on the host, looked for in the agent's folder too.
{
  const [p] = parseMarkdown('[Отчёт](sandbox:/mnt/data/Sales-Chart.html)', '/root/w')[0].spans
  assert.equal(p.type, 'path')
  assert.equal(p.ref.resolved, '/mnt/data/Sales-Chart.html')
  assert.deepEqual(p.ref.alt, ['/root/w/Sales-Chart.html'])
  assert.equal(p.ref.raw, 'Отчёт')
  const [home] = parseMarkdown('[notes](~/notes.md)', '/root/w')[0].spans
  assert.equal(home.type, 'path')
  // Every way an agent names a file or a page gives something to open.
  const opens = (md) => parseMarkdown(md, '/root/w')[0].spans.filter((s) => s.type === 'path' || s.type === 'link').map((s) => (s.type === 'path' ? s.ref.resolved : s.url))
  for (const [md, want] of [
    ['sandbox:/root/w/a-test.txt', '/root/w/a-test.txt'],
    ['Файл: sandbox:/root/w/отчёт.md, готов.', '/root/w/отчёт.md'],
    ['Смотри docs/План.md.', '/root/w/docs/План.md'],
    ['[a](README.md#L12)', '/root/w/README.md'],
    ['[a](src/main.rs:12)', '/root/w/src/main.rs'],
    ['[a](</root/w/my report.md>)', '/root/w/my report.md'],
    ['[a](/root/w/my%20report.md)', '/root/w/my report.md'],
    ['[a](/root/w/copy(1).md)', '/root/w/copy(1).md'],
    ['[`a.ts`](src/a.ts "title")', '/root/w/src/a.ts'],
    ['**[Отчёт](sandbox:/root/w/r.md)**', '/root/w/r.md'],
    ['**docs/PLAN.md**', '/root/w/docs/PLAN.md'],
    ['src/__init__.py', '/root/w/src/__init__.py'],
    ['[a](vscode://file/root/w/x.rs:3)', '/root/w/x.rs'],
    ['file://nas/root/w/x.rs', '/root/w/x.rs'],
    ['[a](https://example.com/x)', 'https://example.com/x'],
    ['[a](mailto:a@b.co)', 'mailto:a@b.co'],
  ]) assert.deepEqual(opens(md), [want], md)
  // A viewed document outside any folder named so far.
  assert.equal(resolveRemotePath('src/x.rs', '~'), '~/src/x.rs')
  for (const none of ['5h/weekly и/или да/нет', 'v1.2.3', 'ssh://host/path/x.md', 'C:/Users/x/y/z', 'https://e.com/a/b.md'])
    assert.equal(findPaths(none).length, 0, none)
}

// 4. Local history persistence: TTL, LRU, reconnect fallback, mergeMessages
const mem = new Map()
const store = {
  getItem: (k) => mem.get(k) ?? null,
  setItem: (k, v) => void mem.set(k, v),
}

const t0 = 1_700_000_000_000
saveSessionHistory(
  {
    hostId: 'h1',
    sessionName: 'claude-dev',
    paneId: '%0',
    agent: 'claude',
    agentLabel: 'Claude Code',
    cwd: '/home/alice/proj',
    messages: [
      { id: '1', role: 'user', text: 'First prompt', tools: [] },
      { id: '2', role: 'agent', text: 'First reply', tools: [] },
    ],
  },
  store,
  t0,
)

// Exact lookup
const loaded = loadSessionHistory('h1', 'claude-dev', '%0', store, t0 + 1000)
assert.equal(loaded?.messages.length, 2)

// Fallback lookup when paneId changes after tmux restart
const fallback = loadSessionHistory('h1', 'claude-dev', '%9', store, t0 + 2000)
assert.equal(fallback?.messages.length, 2)

// Expiration after 14 days TTL
const expired = loadSessionHistory('h1', 'claude-dev', '%0', store, t0 + MAX_AGE_MS + 1000)
assert.equal(expired, null)

// Merge across reconnect without losing earlier turns or duplicating overlap
const merged = mergeMessages(
  [
    { id: '1', role: 'user', text: 'Earlier turn', tools: [] },
    { id: '2', role: 'agent', text: 'Earlier reply', tools: [] },
    { id: 'p1', role: 'user', text: 'New prompt', tools: [], pending: true },
  ],
  [
    { id: '2b', role: 'agent', text: 'Earlier reply', tools: [] },
    { id: '3', role: 'user', text: 'New prompt', tools: [] },
    { id: '4', role: 'agent', text: 'New reply', tools: [] },
  ],
)
assert.deepEqual(
  merged.map((m) => [m.role, m.text]),
  [
    ['user', 'Earlier turn'],
    ['agent', 'Earlier reply'],
    ['user', 'New prompt'],
    ['agent', 'New reply'],
  ],
)

// Bound per-session message count
const many = Array.from({ length: MAX_MESSAGES_PER_SESSION + 50 }, (_, i) => ({
  id: String(i),
  role: i % 2 === 0 ? 'user' : 'agent',
  text: `msg ${i}`,
  tools: [],
}))
const capped = saveSessionHistory(
  {
    hostId: 'h1',
    sessionName: 'big',
    paneId: '%2',
    agent: 'codex',
    agentLabel: 'Codex CLI',
    cwd: '/tmp',
    messages: many,
  },
  store,
  t0,
)
assert.equal(capped.messages.length, MAX_MESSAGES_PER_SESSION)


// ---- New regression tests (Points 4, 5, 9) ----

// 1. URLs never produce fake single-letter path chips (like "d")
const urlRefs = extractArtifactPaths(
  'Download here: https://cloud.acme.test/s/AbC12/d and check /home/alice/app/src/main.ts',
  '/home/alice/app',
)
assert.deepEqual(
  urlRefs.map((r) => r.resolved),
  ['/home/alice/app/src/main.ts'],
)

// 2. Unwrap narrow tmux prose wrapping while keeping lists and fenced code
const wrapped = '  Первая часть длинного\n  предложения продолжается\n  на новой строке.\n\n- пункт 1\n- пункт 2'
const unwrapped = unwrapProse(wrapped)
assert.ok(unwrapped.includes('Первая часть длинного предложения продолжается на новой строке.'))
assert.ok(unwrapped.includes('- пункт 1\n- пункт 2'))

// 3. Antigravity reasoning + system Broadcast message + stripped autocomplete popup
const agyRaw = [
  'Broadcast message from root@vps (pts/1): The system will reboot in 5 minutes',
  '❯ Проверь проект',
  '  ◦ Thought for 4s',
  '  Explored 3 files (ctrl+o to expand)',
  '  Ran 2 commands',
  '  ● Всё проверено, ошибок нет.',
  '  No matches',
  '  ↑/↓ Navigate · enter Select · tab',
  '  Complete',
].join('\n')
const agyParsed = parseTranscript(agyRaw, 'antigravity')
assert.equal(agyParsed.messages.some((m) => m.role === 'system' && m.text.includes('Broadcast message')), true)
const agyReply = agyParsed.messages.find((m) => m.role === 'agent')
assert.ok(agyReply)
assert.equal(agyReply.tools.length, 3, 'reasoning & tool lines collapsed into tools[]')
assert.equal(agyReply.text, 'Всё проверено, ошибок нет.')

// 4. Editable attachment system prompt placed at END, slash-command-safe
const formatted = formatAgentPrompt('Проверь скриншоты', ['/root/.omnimea-uploads/a.jpg', '/root/.omnimea-uploads/b.png'], '/custom note')
assert.ok(formatted.startsWith('Проверь скриншоты\n\n[custom note]\n- /root/.omnimea-uploads/a.jpg'))
assert.ok(!formatted.startsWith('/'))
const split = splitUserAttachments(formatted)
assert.equal(split.body, 'Проверь скриншоты')
assert.equal(split.systemNote, 'custom note')
assert.deepEqual(split.attachments, ['/root/.omnimea-uploads/a.jpg', '/root/.omnimea-uploads/b.png'])

// Empty user text + attachments must still NOT start with '/'
const filesOnly = formatAgentPrompt('', ['/root/.omnimea-uploads/only.jpg'])
assert.ok(!filesOnly.startsWith('/'))
assert.deepEqual(splitUserAttachments(filesOnly).attachments, ['/root/.omnimea-uploads/only.jpg'])


// 5. Tilde paths (~/.ssh/authorized_keys) keep leading ~ instead of becoming /.ssh/authorized_keys
const tildeRefs = extractArtifactPaths('Check ~/.ssh/authorized_keys on the host', '/root/proj')
assert.deepEqual(
  tildeRefs.map((r) => r.resolved),
  ['~/.ssh/authorized_keys'],
)

// 6. Interactive TUI question & approval detection (and no false positives on normal Markdown lists)
const qPrompt = detectInteractivePrompt([
  '────────────────────────────────────────',
  '? Как лучше отображать лимиты?',
  '❯ 1. Заполняются по мере расхода (Recommended)',
  '  2. Убывают как заряд батареи',
  '  3. Другое',
  '↑/↓ Navigate · enter Select · esc Cancel',
])
assert.ok(qPrompt)
assert.equal(qPrompt.kind, 'question')
assert.equal(qPrompt.options.length, 3)
assert.equal(qPrompt.options[0].selected, true)
assert.equal(qPrompt.options[2].isOther, true)

const ynPrompt = detectInteractivePrompt(['Allow tool Bash(rm -rf tmp)? [y/n]'])
assert.ok(ynPrompt)
assert.equal(ynPrompt.kind, 'confirm')
assert.equal(ynPrompt.options[0].key, 'y')

const normalMd = detectInteractivePrompt(['Summary:', '1. Fixed bug A', '2. Fixed bug B', 'Done!'])
assert.equal(normalMd, undefined, 'normal markdown list must not trigger interactive prompt')


// 7. Antigravity ask_question UI: NEVER leaks into chat messages or duplicates as fake user bubbles!
const agyAskRaw = [
  '❯ Привет',
  '● Всё готово, ответьте на вопрос (2>/dev/null).',
  '',
  'Question',
  '',
  'Question 1/2: Как лучше отображать 5-часовой и недельный лимиты?',
  '> 1. (Recommended) Заполняются по',
  'мере расхода (%',
  'использовано: 0% пусто -> 100% красный)',
  '  2. Убывают как заряд батареи (% остатка)',
  '  3. Write-in...',
].join('\n')
const agyAskParsed = parseTranscript(agyAskRaw, 'antigravity')
assert.ok(agyAskParsed.prompt, 'active ask_question must be parsed into prompt')
assert.equal(agyAskParsed.prompt.options.length, 3)
assert.equal(agyAskParsed.prompt.options[0].selected, true)
assert.ok(agyAskParsed.prompt.options[0].label.includes('Заполняются по мере расхода'))
assert.equal(agyAskParsed.prompt.options[2].isOther, true, 'Write-in... must be marked isOther')
assert.equal(agyAskParsed.messages.filter((m) => m.role === 'user').length, 1, 'menu cursor > 1. must NEVER create fake user bubble')
assert.equal(agyAskParsed.messages.some((m) => m.text.includes('Question 1/2')), false, 'active question stripped from chat messages')
assert.deepEqual(extractArtifactPaths('run cmd 2>/dev/null', '/root'), [], '/dev/null must never create a fake null chip')


// 8. Broken URL / filename / CSS flag rejoining across narrow tmux wraps
const brokenUrl = [
  '  Прямая загрузка APK (Omnimea_0.5.',
  '  0_android_arm64.apk, 20 МБ):',
  '  https://cloud.acme.test/s/AbCdEf123456789/downl',
  '  oad Страница в Nextcloud:',
  '  https://cloud.acme.test/s/AbCdEf123456789',
  '  Подпись CN=Omnimea, --bg-',
  '  1/--fg исправлено.',
].join('\n')
const joined = unwrapProse(brokenUrl)
assert.ok(joined.includes('https://cloud.acme.test/s/AbCdEf123456789/download '), 'broken /downl\\noad URL must rejoin without space: ' + joined)
assert.ok(joined.includes('Omnimea_0.5.0_android_arm64.apk'), 'broken version filename must rejoin: ' + joined)
assert.ok(joined.includes('--bg-1/--fg'), 'broken CSS token must rejoin: ' + joined)

// 9. OpenCode ┃ user block parsing
const ocScreen = [
  '  ┃  Привет OpenCode!',
  '  ┃  Строка 2',
  '  ● Ответ от OpenCode готов.',
  '  ┃  Ask anything…',
  '  ┃  Build · GLM-5.3-Flash Free OpenCode',
  '  ╹▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀',
].join('\n')
const ocParsed = parseTranscript(ocScreen, 'opencode')
assert.equal(ocParsed.messages[0]?.role, 'user')
assert.ok(ocParsed.messages[0]?.text.includes('Привет OpenCode!'))
assert.equal(ocParsed.messages[1]?.role, 'agent')



// Regression tests: wrapped user tail + spinner/Tip leak + hyphen join + bogus tmux chip + quota modal filter
{
  const raw = [
    '> Нужны ещё правки по Android',
    '  (напишу детали',
    'следом) ⢿ Working...',
    '└ Tip: Use /cs to search in your codebase.',
    '──────────────────────────',
    'Gemini 4 Neon · high',
  ].join('\n')
  const parsed = parseTranscript(raw, 'antigravity')
  assert.equal(parsed.messages.length, 1, 'should not create fake agent bubble from wrapped user tail + spinner + tip')
  assert.equal(parsed.messages[0].role, 'user')
  assert.ok(parsed.messages[0].text.includes('следом)'), 'wrapped user tail stays in user bubble')
  assert.ok(!parsed.messages[0].text.includes('Working'), 'inline spinner stripped')
  assert.ok(!parsed.messages[0].text.includes('Tip:'), 'Tip chrome stripped')
  assert.equal(parsed.busy, true)
}

{
  const unwrapped = unwrapProse('Готово по Android-\nсборке и 5-\nчасовому лимиту.')
  assert.equal(unwrapped, 'Готово по Android-сборке и 5-часовому лимиту.')
}

{
  const refs = extractArtifactPaths('Проверьте `CLI/tmux` и `5h/weekly`, а также src/App.svelte и /tmp/log.txt', '/repo')
  assert.ok(!refs.some((r) => r.raw === 'CLI/tmux' || r.raw === '5h/weekly' || r.resolved.endsWith('/tmux')))
  assert.ok(refs.some((r) => r.resolved === '/repo/src/App.svelte'))
  assert.ok(refs.some((r) => r.resolved === '/tmp/log.txt'))
}

{
  const quotaLeak = [
    '> Привет',
    'Models & Quota',
    'GEMINI MODELS',
    '  Weekly Limit Remaining ████ 53.86',
    '  Refreshes in 5d 4h 20m',
    '  Five Hour Limit Remaining ██ 15.75',
    '  Refreshes in 1h 33m',
    'Press Esc to close',
    'Привет! Чем помочь?',
  ].join('\n')
  const parsed = parseTranscript(quotaLeak, 'antigravity')
  assert.equal(parsed.messages.length, 2)
  assert.equal(parsed.messages[1].text, 'Привет! Чем помочь?')
}

{
  // Narrow tmux wrapped Nextcloud URLs with mixed-case tail (`xY/download`, `xY)`) must rejoin cleanly!
  const wrapped = [
    'Android APK (прямая загрузка, abc1234):',
    'https://cloud.acme.test/s/GhIjKl1234567',
    'xY/download (страница:',
    'https://cloud.acme.test/s/GhIjKl1234567',
    'xY) Живые скриншоты:',
    'https://cloud.acme.test/s/MnOpQr1234567',
    'Zz',
  ].join('\n')
  const unwrapped = unwrapProse(wrapped)
  assert.ok(unwrapped.includes('https://cloud.acme.test/s/GhIjKl1234567xY/download'), unwrapped)
  assert.ok(unwrapped.includes('https://cloud.acme.test/s/GhIjKl1234567xY)'), unwrapped)
  assert.ok(unwrapped.includes('https://cloud.acme.test/s/MnOpQr1234567Zz'), unwrapped)
}

{
  // User prompt continuation lines wrapped with 2-space hanging indent in narrow tmux must be flush-left & smooth!
  const raw = [
    '> Список готов, но сначала сделай обложку',
    '  и добавь её на первую страницу',
    '  каталога, а затем проверь цены.',
    '  Остальное можно пока не трогать,',
    '  вернёмся к нему завтра',
    '⏺ Понял, продолжаем!',
  ].join('\n')
  const parsed = parseTranscript(raw, 'antigravity')
  assert.equal(parsed.messages[0].role, 'user')
  assert.ok(!parsed.messages[0].text.includes('\n  '), 'no 2-space hanging indent should remain')
  assert.ok(parsed.messages[0].text.includes('сделай обложку и добавь её'), parsed.messages[0].text)
}

{
  // Avoid bogus chips for `blocked/done/error` and `Apache-2.0`
  const refs = extractArtifactPaths('Переходы working -> blocked/done/error, лицензия GPL-3.0 / Apache-2.0, см. DEV_REPORT.md и src/auth.rs', '/repo')
  assert.ok(!refs.some((r) => r.resolved.endsWith('/error')), JSON.stringify(refs))
  assert.ok(!refs.some((r) => r.raw.includes('Apache-2.0')), JSON.stringify(refs))
  assert.ok(refs.some((r) => r.resolved === '/repo/DEV_REPORT.md'))
  assert.ok(refs.some((r) => r.resolved === '/repo/src/auth.rs'))
}


{
  // Strikethrough (~~text~~) and task-list checkboxes (- [x] / - [ ])
  const blocks = parseMarkdown([
    '- [x] Проверить ~~старый баг~~ и закрыть',
    '- [ ] Добавить тест',
  ].join('\n'), '/repo')
  assert.equal(blocks.length, 1)
  assert.equal(blocks[0].type, 'list')
  assert.deepEqual(blocks[0].checked, [true, false])
  assert.ok(blocks[0].items[0].some((sp) => sp.type === 'strike' && sp.text === 'старый баг'), JSON.stringify(blocks[0].items[0]))
}

{
  // Claude Code 2.1.3xx background sessions screen (as seen on a tablet, 2026-12-10): no chat bubbles,
  // its rows go to the card, and it does not count as the agent asking something.
  const screen = [
    ' ▐▛███▜▌   Claude Code v2.1.341',
    '▝▜█████▛▘  New sessions: Opus 5.5 · high effort',
    '  ▘▘ ▝▝    ~/work/web-shop                                                     ▮▮▮ 1 awaiting input',
    '',
    '  Your session moved to the background · enter to open · esc to return · ctrl+c twice to exit and keep it',
    '  running',
    '',
    '  Needs input',
    '  Sessions that have a question or need your decision land here',
    '',
    '  ❯ ✻ Перенос базы на новый сервер  Копия готова. Переключить приложение на неё сейчас или ночью?…   1m',
    '',
    '  Working',
    '  Sessions at work, even after you exit. New ones default to a git worktree',
    '',
    '    ✻ Десктоп-аудит интерфейса  Собираю веб-версию…   3m',
    '',
    '  Completed',
    '  Finished sessions wait here for you to review',
    '',
    '',
    '  A different way to work with Claude: hand off a bigger task than you would chat through, and Claude organizes it in the sections',
    '  above so you know when it needs you.',
    '',
    '────────────────────────────────────────────────',
    '❯ describe a task for a new session',
    '────────────────────────────────────────────────',
    '  ⏸ auto mode · enter to return · space to reply · ctrl+x to remove · ? for shortcuts',
  ].join('\n')
  const p = parseTranscript(screen, 'claude')
  assert.equal(p.messages.length, 0, JSON.stringify(p.messages))
  assert.equal(p.busy, false)
  assert.equal(p.prompt?.kind, 'agents')
  assert.deepEqual(p.prompt.options.map((o) => [o.group, o.selected, o.label]), [
    ['Needs input', true, 'Перенос базы на новый сервер · Копия готова. Переключить приложение на неё сейчас или ночью?… · 1m'],
    ['Working', false, 'Десктоп-аудит интерфейса · Собираю веб-версию… · 3m'],
  ])
  // The same screen in the scrollback, with the conversation back on screen: an ordinary transcript.
  const back = parseTranscript(screen + '\n❯ Все работает?\n⏺ Да, всё работает.\n❯ \n? for shortcuts', 'claude')
  assert.notEqual(back.prompt?.kind, 'agents')
  assert.ok(back.messages.some((m) => m.role === 'agent' && m.text.includes('всё работает')))
}

// Quotas: the agent's own words on its screen tail (Gemini CLI and OpenCode have no other source).
{
  const opencode = "  ┃  Скажи OK\n     ▣  Build · DeepSeek V4.1 Flash Free\n             Free limit reached                                 esc\n   ⬝⬝⬝⬝ Free usage exceeded, subscribe to Go [retrying in 13h 11m attempt #1"
  assert.deepEqual(quotaInfo(opencode), { reset: '13h 11m' })
  assert.deepEqual(quotaInfo("⎿  You've hit your limit · resets 3pm (Europe/Moscow)\n> "), { reset: '3pm (Europe/Moscow)' })
  // Claude's words since 2026-12 (no wake-up was offered for it).
  assert.deepEqual(quotaInfo("You've hit your 5-hour limit · resets 2:50pm (Africa/Nairobi)"), { reset: '2:50pm (Africa/Nairobi)' })
  assert.deepEqual(quotaInfo('You’ve hit your weekly limit · resets Dec 18, 9am (UTC)'), { reset: 'Dec 18, 9am (UTC)' })
  assert.equal(quotaInfo('Here is how the 5-hour limit works: you have a budget.'), null)
  assert.deepEqual(quotaInfo("■ You've hit your usage limit. Upgrade to Pro or try again in 2 days 3 hours."), { reset: '2 days 3 hours' })
  assert.deepEqual(quotaInfo('✕ [API Error: You have exhausted your daily quota on this model. Please retry in 41.3s]'), { reset: '41.3s' })
  assert.deepEqual(quotaInfo('Claude AI usage limit reached'), {})
  // When the limit comes back, for the wake-up (2026-12-13 12:00 UTC = 15:00 in Nairobi).
  const noon = Date.UTC(2026, 11, 13, 12, 0)
  assert.equal(resetAt('13h 11m', noon), noon + (13 * 60 + 11) * 60_000)
  assert.equal(resetAt('2 days 3 hours', noon), noon + 51 * 3_600_000)
  assert.equal(resetAt('41.3s', noon), noon + 41_300)
  assert.equal(resetAt('1:50pm (Africa/Nairobi)', noon), Date.UTC(2026, 11, 14, 10, 50), 'past today: tomorrow')
  assert.equal(resetAt('6pm (Africa/Nairobi)', noon), Date.UTC(2026, 11, 13, 15, 0))
  assert.equal(resetAt('3:15 PM (UTC)', noon), Date.UTC(2026, 11, 13, 15, 15))
  assert.equal(resetAt('Dec 20, 9am (UTC)', noon), Date.UTC(2026, 11, 20, 9, 0))
  assert.equal(resetAt('Jan 2 at 9am (UTC)', noon), Date.UTC(2027, 0, 2, 9, 0))
  assert.equal(resetAt('soon', noon), null)
  assert.equal(resetAt(undefined, noon), null)
  // Talk about limits far up the screen, or with no limit gone, is not a gone quota.
  assert.equal(quotaInfo('Added a rate limit middleware; the quota resets at midnight.\n> '), null)
  assert.equal(quotaInfo(['Quota exceeded is handled now.', ...Array.from({ length: 20 }, (_, i) => `line ${i}`)].join('\n')), null)
  assert.deepEqual(accountSwitch('claude'), { cmd: '/login', inTui: true })
  assert.equal(accountSwitch('codex')?.inTui, false)
  assert.equal(accountSwitch('aider'), undefined)
}

// An ACP chat kept with its checkpoint: joined again from there, the messages as they were then.
{
  const mem = new Map()
  const store = { getItem: (k) => mem.get(k) ?? null, setItem: (k, v) => mem.set(k, v) }
  const msg = (i, text) => ({ id: `m${i}`, role: i % 2 ? 'agent' : 'user', text, tools: [], timestamp: i })
  const many = Array.from({ length: MAX_MESSAGES_PER_SESSION + 10 }, (_, i) => msg(i, `t${i}`))
  const last = msg(many.length - 1, 'as it was at the checkpoint')
  const entry = { hostId: 'h', sessionId: 's', agent: 'claude', label: 'Claude', cwd: '/', messages: [...many.slice(0, -1), { ...last, text: 'went on after it' }] }
  saveAcpHistory({ ...entry, checkpoint: { keep: 'k1', offset: 4096, count: many.length, last } }, store)
  const kept = loadAcpEntry('h', 's', store)
  assert.equal(kept.messages.length, MAX_MESSAGES_PER_SESSION)
  assert.equal(kept.checkpoint.count, MAX_MESSAGES_PER_SESSION, 'the count moves with the cut')
  const from = checkpointMessages(kept, 'k1')
  assert.equal(from.offset, 4096)
  assert.equal(from.messages.at(-1).text, 'as it was at the checkpoint')
  assert.equal(from.messages[0].text, 't10')
  assert.equal(checkpointMessages(kept, 'other-agent'), undefined, 'only for the agent it was of')
  // Cut off entirely: no checkpoint left.
  saveAcpHistory({ ...entry, checkpoint: { keep: 'k1', offset: 9, count: 5, last } }, store)
  assert.equal(loadAcpEntry('h', 's', store).checkpoint, undefined)
  // The replay of a joined agent is all kept for the screen (only what is saved is cut).
  assert.equal(mergeAcpReplay([], many).length, many.length)
  assert.equal(mergeAcpReplay(many.slice(0, 5), many).length, many.length)
}

// A text that grows is parsed as the whole would be, its finished blocks kept as they are.
{
  const md = [
    '# Title', '', 'First line with src/a.ts', 'second **bold** line', '', '- one', '- [x] two', '', '- three', '',
    '```js', 'const a = 1', '', '', '# not a heading', '```', 'after', '', '| a | b |', '|---|---|', '| 1 | docs/PLAN.md |', '',
    '``` not a fence', '', '> quote', '   ', '```', 'open', '', 'fence',
  ].join('\n')
  const parse = growingMarkdown()
  let first
  for (let n = 0; n <= md.length; n += 1 + (n % 3)) {
    const part = md.slice(0, n)
    const got = parse(part, '/w')
    assert.deepEqual(got, parseMarkdown(part, '/w'), `the first ${n}`)
    assert.deepEqual(messagePaths('m', part, '/w'), extractArtifactPaths(part, '/w'), `files in the first ${n}`)
    if (n > 60) assert.equal(got[1], (first ??= got[1]), 'the same object')
  }
  assert.deepEqual(parse('other', '/w'), parseMarkdown('other', '/w'), 'another text')
}

console.log('agent-test: ok')
