// End-to-end Playwright test for AI-agent tmux discovery, native Claude Code-style chat UI,
// Ctrl+Enter newline, Ctrl+C/V/X/A ergonomics, media upload, artifact viewer, binary open,
// multi-tab agent switching, and local history persistence.
const { chromium } = require('playwright-core')
const { spawn } = require('node:child_process')
const assert = require('node:assert/strict')

// The side menu (the reviewer's variant, 2026-12-13): a name goes to its screen, its arrow folds its list.
async function navTo(page, name) {
  await page.locator('nav.sidebar').getByRole('button', { name }).first().click()
}
const fs = require('node:fs')
const path = require('node:path')

const port = 4182
const server = spawn(process.execPath, ['node_modules/vite/bin/vite.js', 'preview', '--host', '127.0.0.1', '--port', String(port), '--strictPort', '--bypass-lock'], {
  stdio: 'ignore',
})
const base = `http://127.0.0.1:${port}/`
const shotDir = process.env.AGENT_SHOTS_DIR || ''

/** The session choice keeps its archive folded: unfold it (once per screen). */
async function openArchive(page) {
  const tog = page.locator('.tmux-screen .sess-toggle', { hasText: 'Архив' })
  await tog.waitFor()
  if ((await tog.getAttribute('aria-expanded')) !== 'true') await tog.click()
}

/** An item of the session header's ⋯ menu (the chat's model, handoff, git, artifacts…). */
async function headerMenu(page, name) {
  await page.locator('header .more-btn').click()
  await page.getByRole('menuitem', { name }).click()
}

async function waitForServer() {
  for (let i = 0; i < 300; i++) {
    try {
      if ((await fetch(base)).ok) return
    } catch {}
    await new Promise((r) => setTimeout(r, 100))
  }
  throw new Error('vite preview did not start')
}

;(async () => {
  let browser, page
  try {
    await waitForServer()
    if (shotDir) fs.mkdirSync(shotDir, { recursive: true })
    browser = await chromium.launch({ channel: process.env.UI_TEST_CHANNEL || undefined })
    // Steps 1-21 cover the chat read off tmux screens (off in the app since 2026-12-11, kept behind
    // a flag until it is deleted); step 22 on runs the app as shipped, chat over ACP only.
    const parserChat = () => {
      if (!localStorage.getItem('omnimea.test.noParser')) localStorage.setItem('omnimea.parserChat', '1')
    }
    const origNewContext = browser.newContext.bind(browser)
    browser.newContext = async (...a) => {
      const c = await origNewContext(...a)
      await c.addInitScript(parserChat)
      return c
    }
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'ru-RU' })
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: base })
    page = await context.newPage()
    const errors = []
    page.on('pageerror', (e) => errors.push(e.message))
    // The preview's navigation bar is not part of the app and covers the bottom of the window: hidden
    // on every load (a style added once is gone after a reload or a navigation).
    await page.addInitScript(() =>
      addEventListener('DOMContentLoaded', () => {
        const s = document.createElement('style')
        s.textContent = '.mockbar { display: none !important }'
        document.head.append(s)
      }),
    )

    await page.goto(base + '#/hosts')
    await page.addStyleTag({ content: '.mockbar { display: none !important }' })

    // 1. Brand-new SSH connection -> immediately shows Session Choice Screen with ACP, tmux, and Standard Terminal!
    const firstHost = page.locator('.host').filter({ hasText: 'nas' }).first()
    await firstHost.waitFor()
    await firstHost.click()
    await page.locator('.tmux-screen').waitFor()
    assert.equal(await page.locator('.saved-acp-card').count(), 0, 'the archive starts folded')
    await openArchive(page)
    await page.locator('.saved-acp-card', { hasText: 'Overview of ACP Features' }).waitFor()
    //    The archive: newest first, each with when it was last used (a date after a day).
    const archived = await page.locator('.saved-acp-card .card-title').allInnerTexts()
    assert.deepEqual(archived.slice(0, 2), ['Overview of ACP Features', 'Old refactoring'], 'newest first')
    assert.match(await page.locator('.saved-acp-card .used-at').first().innerText(), /\d/, 'when it was used')
    await page.locator('.tmux-card', { hasText: 'Claude Code' }).first().waitFor()
    await page.locator('.std-cli-card').waitFor()

    // 1b. Pick Standard Terminal -> CLI opens with agent badge (3) -> Back #1 closes right Files side panel, Back #2 opens Choice Screen!
    await page.locator('.std-cli-card button').click()
    await page.locator('.sessions-btn .agent-badge', { hasText: '3' }).waitFor()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.tmux-screen').waitFor()

    // 2. Pick Claude Code tmux session from Choice Screen without dropping underlying xterm session.
    await page.locator('.tmux-card', { hasText: 'Claude Code' }).first().locator('.chat-beta-btn').click()
    await page.locator('.agent-shell').waitFor()
    await page.locator('.tabs .tab.active', { hasText: 'Claude Code' }).waitFor()
    await page.locator('.md h3', { hasText: 'Key Highlights' }).waitFor()
    await page.locator('.code-block pre code', { hasText: 'Hello from Omnimea tmux agent!' }).waitFor()

    // Verify xterm frame is kept mounted (session not dropped) while hidden.
    assert.equal(await page.locator('.term-frame.hidden').count(), 1, 'xterm must stay mounted while hidden')

    // 3. The agent's steps show one line each (2026-12-12: no longer folded away); a step's
    //    output opens on click.
    const toolBtn = page.locator('.step-head', { hasText: 'Read(docs/PLAN.md)' }).first()
    await toolBtn.waitFor()
    assert.equal(await page.locator('.tool-out').count(), 0, 'tool output collapsed by default')
    await toolBtn.click()
    await page.locator('.tool-out', { hasText: '# Omnimea Agent Plan' }).waitFor()

    if (shotDir) {
      await page.screenshot({ path: path.join(shotDir, 'desktop-agent-chat.png') })
    }

    // 4. CRITICAL: Ctrl+Enter inserts newline and MUST NOT send the message!
    const composer = page.locator('.composer-input')
    await composer.click()
    await composer.type('First line')
    await page.keyboard.press('Control+Enter')
    await composer.type('Second line')
    assert.equal(await composer.inputValue(), 'First line\nSecond line', 'Ctrl+Enter must insert newline')
    const sentBefore = await page.evaluate(() => (globalThis.__mockTmuxSent || []).length)
    assert.equal(sentBefore, 0, 'Ctrl+Enter MUST NOT send the message')

    // 5. CRITICAL: Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V work natively in the composer.
    await page.keyboard.press('Control+a')
    await page.keyboard.press('Control+c')
    await page.keyboard.press('Control+x')
    assert.equal(await composer.inputValue(), '', 'Ctrl+X must cut selected text')
    await page.keyboard.press('Control+v')
    assert.equal(await composer.inputValue(), 'First line\nSecond line', 'Ctrl+V must paste text back')

    // 6. Plain Enter sends the multi-line message safely via tmuxSend.
    await page.keyboard.press('Enter')
    await page.waitForFunction(() => (globalThis.__mockTmuxSent || []).length === 1)
    const sent = await page.evaluate(() => globalThis.__mockTmuxSent[0])
    assert.equal(sent.text, 'First line\nSecond line')
    assert.equal(sent.submit, true)
    await page.locator('.agent-body', { hasText: 'Processed your prompt (2 line(s))' }).waitFor()

    // 7. Media / file upload via SFTP into .omnimea-uploads/ and auto-attach path.
    const fileInput = page.locator('input.hidden-input').first()
    await fileInput.setInputFiles({
      name: 'diagram.png',
      mimeType: 'image/png',
      buffer: Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64'),
    })
    await page.locator('.att-chip', { hasText: 'diagram.png' }).waitFor()
    //    A pasted image stays while the chat view is rebuilt (here: to the CLI
    //    and back), shows a thumbnail, opens full size on click; the sent message shows it too.
    await page.locator('header .agent-toggle').first().click()
    await page.locator('.agent-shell').waitFor({ state: 'detached' })
    await page.locator('header .agent-toggle').first().click()
    await page.locator('.att-chip', { hasText: 'diagram.png' }).waitFor()
    //    The thumbnail really loads: the preview server sends the app's CSP, which once had no blob:.
    const thumbLoaded = (sel) =>
      page.waitForFunction((q) => [...document.querySelectorAll(q)].some((i) => i.complete && i.naturalWidth > 0), sel, { timeout: 5000 })
    await thumbLoaded('.att-chip img')
    await page.locator('.att-chip .att-thumb-btn').click()
    await page.locator('.lightbox img').waitFor()
    await thumbLoaded('.lightbox img')
    await page.keyboard.press('Escape')
    await page.locator('.lightbox').waitFor({ state: 'detached' })
    await page.locator('.send-btn').click()
    await page.locator('.user-att-thumb img').first().waitFor()
    await thumbLoaded('.user-att-thumb img')
    await page.waitForFunction(() => (globalThis.__mockTmuxSent || []).length === 2)
    const sent2 = await page.evaluate(() => globalThis.__mockTmuxSent[1])
    assert.match(sent2.text, /\/home\/alice\/project\/\.omnimea-uploads\/\d+-diagram\.png/)

    // 8. Clickable text artifact opens in-app ArtifactViewer (Markdown rendered + Raw toggle).
    await page.locator('.artifact-pill', { hasText: 'PLAN.md' }).first().click()
    const viewer = page.locator('.viewer[role="dialog"]')
    await viewer.waitFor()
    await viewer.locator('.md h1', { hasText: 'Omnimea Agent Plan' }).waitFor()
    if (shotDir) {
      await page.screenshot({ path: path.join(shotDir, 'desktop-artifact-viewer.png') })
    }
    await viewer.getByRole('button', { name: 'Исходник' }).click()
    await viewer.locator('.code-view', { hasText: '# Omnimea Agent Plan' }).waitFor()
    await page.keyboard.press('Escape')
    await viewer.waitFor({ state: 'detached' })

    // 9. Clickable binary artifact downloads via SFTP and opens with OS viewer (openLocal).
    await page.locator('.artifact-pill', { hasText: 'architecture.pdf' }).first().click()
    await page.locator('.banner.info', { hasText: 'architecture.pdf' }).waitFor()

    // 10. Session Workspace Files drawer browses <pane_cwd> and opens files.
    await headerMenu(page, /^Артефакты/)
    const drawer = page.locator('.files-drawer')
    await drawer.waitFor()
    await drawer.getByRole('button', { name: 'docs' }).click()
    await drawer.getByRole('button', { name: /PLAN\.md/ }).click()
    await viewer.waitFor()
    await page.keyboard.press('Escape')
    await viewer.waitFor({ state: 'detached' })

    // 11. Multi-agent tmux session switcher & opening a second agent session in a new tab.
    //     The host's sessions open from «nas ▾» over the tabs (the chat has no session menu of its own).
    assert.equal(await page.locator('.agent-bar, .agent-pill').count(), 0, 'no session picker in the chat')
    await page.locator('.tabs .grp-host', { hasText: 'nas' }).click()
    await page.locator('.tmux-screen').waitFor()
    await page.locator('.tmux-card', { has: page.locator('.sess-name', { hasText: 'codex-api' }) }).locator('.card-more').click()
    await page.getByRole('menuitem', { name: 'Открыть в новой вкладке' }).click()
    await page.locator('.tabs .tab.active', { hasText: 'codex-api' }).waitFor()
    assert.equal(await page.locator('.tabs .tab:not(.home)').count(), 2, 'two open agent tabs')
    await page.locator('.tabs .tab', { hasText: 'Claude Code' }).first().locator('.open').click()
    await page.locator('.tabs .tab.active', { hasText: 'Claude Code' }).waitFor()

    // 12. Verify local history was kept (the vault's encrypted agent data).
    const stored = await page.evaluate(() => JSON.parse(globalThis.__omnimeaAgentStore.getItem('omnimea.agentHistory.v2') || '{}'))
    const histKeys = Object.keys(stored.sessions || {})
    assert.ok(histKeys.length >= 1, 'local history must be saved')
    assert.ok(stored.sessions[histKeys[0]].messages.length >= 2, 'saved messages present')

    // 13. Toggle back to CLI (xterm) seamlessly.
    await page.locator('.agent-toggle').click()
    await page.locator('.agent-shell').waitFor({ state: 'detached' })
    assert.equal(await page.locator('.term-frame:not(.hidden)').count(), 1, 'back to xterm CLI')

    // 14. Mobile viewport check (Android phone 390x844).
    const mobileCtx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, locale: 'ru-RU' })
    const mPage = await mobileCtx.newPage()
    mPage.on('pageerror', (e) => errors.push(e.message))
    await mPage.goto(base + '#/hosts')
    await mPage.addStyleTag({ content: '.mockbar { display: none !important }' })
    await mPage.locator('.host').filter({ hasText: 'nas' }).first().click()
    await mPage.locator('.tmux-screen').waitFor()
    await mPage.locator('.tmux-card', { hasText: 'Claude Code' }).first().locator('.chat-beta-btn').click()
    await mPage.locator('.agent-shell').waitFor()
    await mPage.locator('.md h3', { hasText: 'Key Highlights' }).waitFor()
    // Ensure camera, gallery, and file buttons are present and fit without horizontal overflow.
    assert.equal(await mPage.getByRole('button', { name: 'Сделать фото (камера)' }).count(), 1)
    assert.equal(await mPage.getByRole('button', { name: 'Фото или видео' }).count(), 1)
    assert.equal(
      await mPage.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth),
      true,
      'mobile Agent Chat has no horizontal overflow',
    )
    if (shotDir) {
      await mPage.screenshot({ path: path.join(shotDir, 'mobile-agent-chat.png') })
    }
    await mobileCtx.close()

    // 15. Verify UsageRings popover + ModelPicker menu right next to it + persistent draft + editable attachment system prompt.
    await page.locator('.agent-toggle').click()
    await page.locator('.agent-shell').waitFor()
    await page.locator('header .rings-btn').click()
    await page.locator('.rings-pop').waitFor()
    await page.keyboard.press('Escape')
    await page.locator('.rings-pop').waitFor({ state: 'detached' })

    //     The model is in the header's ⋯ (one toolbar row: CLI, files, search, palette, rings, ⋯).
    await page.locator('header .more-btn').click()
    await page.getByRole('menuitem', { name: /^Модель/ }).click()
    await page.locator('.model-pop').waitFor()
    const mpBg = await page.locator('.model-pop').evaluate((el) => getComputedStyle(el).backgroundColor)
    assert.ok(mpBg && mpBg !== 'rgba(0, 0, 0, 0)' && mpBg !== 'transparent', `ModelPicker background must be opaque, got ${mpBg}`)
    await page.locator('.model-pop .pop-item').first().click()
    await page.locator('.model-pop').waitFor({ state: 'detached' })
    //     Clearing the chat is in ⋯ and asks first (no trash can next to the input, 2026-12-13).
    assert.equal(await page.getByRole('button', { name: 'Очистить локальную историю' }).count(), 0, 'no trash can in the composer')
    const msgsBefore = await page.locator('.msg').count()
    await headerMenu(page, 'Очистить чат…')
    assert.match(await page.locator('.dialog').innerText(), /Очистить чат\?[\s\S]*Сессия агента на сервере останется/)
    await page.locator('.dialog button', { hasText: 'Отмена' }).click()
    assert.equal(await page.locator('.msg').count(), msgsBefore, 'cancelled: the chat stays')

    // Verify TUI Keypad toggle works in composer toolbar
    await page.getByRole('button', { name: 'Пульт ↑↓ Enter' }).click()
    await page.locator('.tui-keypad.standalone').waitFor()
    await page.locator('.tui-keypad.standalone .kp-btn', { hasText: 'Enter' }).click()
    await page.getByRole('button', { name: 'Пульт ↑↓ Enter' }).click()
    await page.locator('.tui-keypad.standalone').waitFor({ state: 'detached' })

    // Verify editable attachment system prompt pill appears when file attached
    await page.locator('input[type="file"]').first().setInputFiles({
      name: 'note.txt',
      mimeType: 'text/plain',
      buffer: Buffer.from('hello'),
    })
    await page.locator('.sys-prompt-pill').waitFor()
    await page.locator('.sys-prompt-pill').click()
    await page.locator('.sys-prompt-input').fill('Custom review prompt')
    await page.locator('.composer-input').fill('Check this note')
    await page.locator('.send-btn').click()
    await page.locator('.user-att-chip', { hasText: 'note.txt' }).first().waitFor()

    // Verify draft persists to localStorage
    await page.locator('.composer-input').fill('Unsent draft text')
    await page.waitForTimeout(350)
    const drafts = await page.evaluate(() => JSON.parse(globalThis.__omnimeaAgentStore.getItem('omnimea.agentDrafts.v1') || '{}'))
    assert.ok(Object.values(drafts).includes('Unsent draft text'), 'unsent draft must persist')

    // 15b. Verify Back from Agent Chat goes to Tmux Session Picker screen, then Back -> Hosts -> Exit,
    // AND verify CSS theme vars & Chat view persist across reload!
    const hasBgVar = await page.evaluate(() => Boolean(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim()))
    assert.ok(hasBgVar, 'CSS theme variables must be applied on AgentChat')
    // Back #1 opens the Session Choice Screen (`ui.side` was already closed in step 1b)
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.tmux-screen').waitFor()
    await page.locator('.tmux-card').first().waitFor()
    assert.ok((await page.locator('.tmux-card').count()) >= 3, 'session choice cards (ACP + tmux + CLI) must render')
    await page.locator('.tmux-card:not(.saved-acp-card):not(.acp-card):not(.std-cli-card) .chat-beta-btn').first().click()
    await page.locator('.composer-input').waitFor()
    // Back -> Tmux Session Picker -> Back -> Hosts -> Back -> exit
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.tmux-screen').waitFor()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.host').first().waitFor()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'exit')
    // Reload app and reopen `nas`: its new-connection menu (2026-12-12), the chat chosen there
    // again, styling intact.
    await page.reload()
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.tmux-card', { hasText: 'Claude Code' }).first().locator('.chat-beta-btn').click()
    await page.locator('.composer-input').waitFor()
    const hasBgAfterReload = await page.evaluate(() => Boolean(getComputedStyle(document.documentElement).getPropertyValue('--bg').trim()))
    assert.ok(hasBgAfterReload, 'CSS theme variables must survive reload')

    // 15c. Phase 1: Git Diff inline comments -> sends focused review prompt to agent!
    await headerMenu(page, /^Git Diff/)
    await page.locator('.diff-pane').waitFor()
    await page.locator('.dline.add').first().click()
    await page.locator('.inline-in').fill('Add unit test for empty token')
    await page.locator('.inline-form button[type="submit"]').click()
    await page.locator('.inline-note', { hasText: 'Add unit test for empty token' }).waitFor()
    const sentBeforeDiff = await page.evaluate(() => (globalThis.__mockTmuxSent || []).length)
    await page.locator('.send-rev').click()
    await page.waitForTimeout(150)
    const sentAfterDiff = await page.evaluate(() => globalThis.__mockTmuxSent || [])
    assert.ok(sentAfterDiff.length > sentBeforeDiff, 'Git diff review prompt must be sent')
    assert.ok(sentAfterDiff.at(-1).text.includes('Add unit test for empty token'), 'review prompt includes inline comment')

    // 15d. Phase 1: New Session / Git Worktree modal + .omnimea-setup.sh security preview
    await page.evaluate(() => window.__omnimeaBack()) // close right-side Files panel (reopened on reload)
    await page.evaluate(() => window.__omnimeaBack()) // close diff drawer
    await page.evaluate(() => window.__omnimeaBack()) // open Tmux Session Picker
    await page.locator('.tmux-screen').waitFor()
    await page.locator('.tmux-st.st-blocked').first().waitFor()
    // One dialog for a new agent (2026-12-12): the folder, picked in a browser of the host's
    // folders, then how it runs.
    await page.locator('.tmux-screen .new-agent-btn').click()
    await page.locator('.spawn-dialog .acp-agent-row').first().waitFor()
    await page.getByRole('button', { name: 'Обзор…' }).click()
    const picker = page.getByRole('dialog', { name: 'Выбор папки' })
    await picker.getByRole('button', { name: 'docs' }).click()
    await picker.locator('.fp-path', { hasText: '/docs' }).waitFor()
    await picker.getByRole('button', { name: 'На уровень выше' }).click()
    await picker.getByRole('button', { name: 'Выбрать эту папку' }).click()
    await picker.waitFor({ state: 'detached' })
    await page.getByRole('radio', { name: /Терминал \(tmux\)/ }).click()
    await page.locator('.spawn-dialog').waitFor()
    await page.locator('.setup-box').waitFor()
    await page.locator('.spawn-dialog input[placeholder="feat-auth"]').fill('wt-phase1')
    await page.getByRole('button', { name: 'Запустить сессию' }).click()
    await page.locator('.spawn-dialog').waitFor({ state: 'hidden' })
    await page.locator('.tabs .tab.active', { hasText: 'wt-phase1' }).waitFor()

    // 15e. Phase 1: Cross-host Inbox screen sorted by blocked first + 1-tap open
    await page.goto(base + '#/inbox')
    await page.locator('.inbox-card.st-blocked').first().waitFor()
    await page.locator('.inbox-card.st-blocked').first().click()
    await page.locator('.agent-shell').waitFor()

    // 15f. First Back gesture closes open right side panel (`Оформление`), returning to Chat closes `Оформление`,
    //      switching Chat -> CLI on a normal-buffer shell attaches via `tmux attach-session ... \; select-window ... \; select-pane ...`,
    //      AND choosing `Solarized Light` in `Оформление` persists across app reload!
    await page.getByRole('button', { name: 'Оформление' }).click()
    await page.getByRole('radiogroup', { name: 'Схемы терминала' }).getByRole('radio', { name: 'Solarized Light' }).click()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    // Switch Chat -> CLI -> verify normal-buffer PTY receives properly escaped `tmux attach-session` (never `[ -z "$TMUX" ]`)
    await page.locator('header .agent-toggle').first().click()
    await page.waitForTimeout(150)
    const writes = await page.evaluate(() => globalThis.__mockTermWrites || [])
    assert.ok(
      writes.some((w) => w.text.includes("tmux -T RGB,hyperlinks attach-session -t ") && w.text.includes('\\; select-window -t ') && !w.text.includes('[ -z "$TMUX" ]')),
      'normal-buffer PTY must attach with properly escaped tmux attach-session command',
    )
    await page.getByRole('button', { name: 'Оформление' }).click()
    await page.locator('.agent-toggle').first().click()
    await page.locator('.agent-shell').waitFor()
    const themesStillOpen = await page.getByRole('heading', { name: 'Оформление' }).count()
    assert.equal(themesStillOpen, 0, 'returning to Chat must close the Оформление panel')
    // Reload app and reopen `nas` -> Solarized Light scheme MUST survive reload (once written:
    // the agent data is written in batches, and when the window closes or hides).
    await page.waitForFunction(() => /solarized/i.test(globalThis.__mockAgentData?.['omnimea.hostView.v1'] ?? ''))
    await page.goto(base + '#/hosts')
    await page.reload()
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.tmux-card', { hasText: 'Claude Code' }).first().locator('.chat-beta-btn').click()
    await page.locator('.composer-input').waitFor()
    const savedTheme = await page.evaluate(() => document.documentElement.dataset.theme)
    assert.equal(savedTheme, 'light', 'Solarized Light chosen in Оформление must survive reload')

    // 15g. Composer focus automatically dismisses `Оформление`, AND ModelPicker groups models + Effort slider!
    await page.getByRole('button', { name: 'Оформление' }).click()
    await page.getByRole('heading', { name: 'Оформление' }).waitFor()
    await page.locator('.composer-input').click()
    await page.getByRole('heading', { name: 'Оформление' }).waitFor({ state: 'hidden' })

    await headerMenu(page, /^Модель/)
    await page.locator('.effort-slider').waitFor()
    const familyCount = await page.locator('.mp-list .mp-item').count()
    assert.ok(familyCount <= 5, `deduplicated model families should be compact, got ${familyCount}`)
    await page.locator('.effort-tick', { hasText: 'Средний' }).click()
    await page.locator('.mp-item', { hasText: 'Gemini 4 Neon' }).first().click()
    await page.waitForTimeout(100)
    const sentForModel = await page.evaluate(() => globalThis.__mockTmuxSent || [])
    assert.ok(sentForModel.some((x) => x.text.includes('/model gemini-4-neon-medium')), 'effort slider + model pick must send medium variant')

    // 15h. Phase 2.3: Git Checkpoints tab -> create snapshot & safe restore with confirmation
    await headerMenu(page, /^Git Diff/)
    await page.locator('.dtab', { hasText: 'Чекпоинты' }).click()
    await page.locator('.cp-pane').waitFor()
    await page.locator('.cp-bar button', { hasText: 'Снимок' }).click()
    await page.locator('.cp-card', { hasText: 'manual' }).first().waitFor()
    await page.locator('.cp-card .cp-restore').first().click()
    await page.getByRole('dialog').getByRole('button', { name: 'Откатить' }).click()
    await page.waitForTimeout(150)
    const restoredRef = await page.evaluate(() => globalThis.__mockRestoredRef || '')
    assert.ok(restoredRef.startsWith('refs/omnimea/checkpoints/'), 'checkpoint restore must pass hidden ref')
    await page.evaluate(() => window.__omnimeaBack()) // close checkpoints drawer

    // 15i. Phase 2.3: Mid-thread Handoff modal -> hands off to Codex CLI
    await headerMenu(page, /^Передать агенту/)
    await page.locator('.handoff-dialog').waitFor()
    await page.locator('.handoff-dialog input[placeholder="codex-handoff"]').fill('codex-takeover')
    await page.locator('.handoff-dialog button[type="submit"]').click()
    await page.locator('.handoff-dialog').waitFor({ state: 'hidden' })
    await page.locator('.tabs .tab.active', { hasText: 'codex-takeover' }).waitFor()

    // 15j. Phase 2.1 User-Journey Endurance Suite:
    // Dedicated ACP tab, survives Editor + Inbox + Back + Session Picker, native ask_question (single & multi),
    // native permission_request, Effort slider over acpSetModel, and strikethrough/checkbox Markdown!
    const tabsBeforeAcp = await page.locator('.tabs .tab:not(.home)').count()
    await page.evaluate(() => window.__omnimeaBack()) // open Session Picker
    await page.locator('.tmux-screen').waitFor()
    await page.locator('.new-agent-btn').click()
    await page.locator('.acp-dialog').waitFor()
    await page.locator('.acp-agent-row', { hasText: 'Antigravity CLI' }).click()
    // Picking an agent only selects it; the session starts with the button, as in tmux.
    await page.locator('.acp-agent-row.on', { hasText: 'Antigravity CLI' }).waitFor()
    if (process.env.TERM_SHOTS) await page.screenshot({ path: `${process.env.TERM_SHOTS}/acp-launch.png` })
    await page.waitForTimeout(300)
    assert.equal(await page.locator('.tabs .tab.acp-tab.active').count(), 0, 'picking an ACP agent must not start it')
    await page.locator('.acp-dialog .spawn-foot .btn.accent').click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    assert.equal(await page.locator('.tabs .tab:not(.home)').count(), tabsBeforeAcp + 1, 'ACP must open its own dedicated tab')
    await page.locator('.tabs .tab.acp-tab.active', { hasText: 'Antigravity CLI' }).waitFor()
    await page.locator('.tabs .tab.acp-tab.active .tab-sub', { hasText: 'ACP' }).waitFor()

    // Send prompt -> verify Markdown strikethrough + task checkboxes + table + file chip
    await page.locator('.composer-input').fill('Check status and docs')
    await page.locator('.send-btn').click()
    await page.locator('.msg.agent del', { hasText: 'старое поведение' }).waitFor()
    await page.locator('.msg.agent .task-box.checked').waitFor()
    await page.locator('.msg.agent table th').first().waitFor()

    // Journey #1: Open file chip -> ArtifactViewer -> Open in Editor -> Back -> ACP tab & messages STILL ALIVE!
    await page.locator('.msg.agent .path-chip', { hasText: 'PLAN.md' }).first().click()
    await page.locator('.viewer[role="dialog"]').waitFor()
    await page.getByRole('button', { name: 'В редакторе' }).click()
    await page.waitForFunction(() => location.hash.includes('#/editor'))
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.msg.agent del', { hasText: 'старое поведение' }).waitFor()

    // Journey #2: Navigate to Inbox -> ACP session listed -> tap card -> returns straight to ACP tab!
    await navTo(page, /Агенты/)
    await page.locator('.inbox-card .ic-acp').first().waitFor()
    await page.locator('.inbox-card', { hasText: 'ACP' }).first().click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.msg.agent del', { hasText: 'старое поведение' }).waitFor()

    // Journey #3: Back gesture opens Session Picker (does NOT kill ACP!) -> tap ACP card -> returns to ACP!
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.tmux-screen .acp-card').first().waitFor()
    await page.locator('.tmux-screen .acp-card .tmux-card-main').first().click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.msg.agent del', { hasText: 'старое поведение' }).waitFor()

    // Journey #4a: Interactive ACP ask_question (single-select, 1-tap submit!)
    await page.locator('.composer-input').fill('Ask a question')
    await page.locator('.send-btn').click()
    await page.locator('.acp-question-card').waitFor()
    await page.locator('.acp-question-card .q-opt', { hasText: 'Тёмная (Recommended)' }).click()
    await page.locator('.acp-question-card').waitFor({ state: 'hidden' })
    await page.locator('.msg.agent', { hasText: 'Тёмная (Recommended)' }).waitFor()

    // Journey #4b: Interactive ACP ask_question (multi-select checkboxes + Submit)
    await page.locator('.composer-input').fill('Ask multi question')
    await page.locator('.send-btn').click()
    await page.locator('.acp-question-card').waitFor()
    await page.locator('.acp-question-card .q-opt', { hasText: 'Android APK' }).click()
    await page.locator('.acp-question-card .q-opt', { hasText: 'Windows EXE' }).click()
    await page.locator('.acp-question-card .q-send').click()
    await page.locator('.acp-question-card').waitFor({ state: 'hidden' })

    // (2026-12-22) A question hidden with «Скрыть» is not asked again when the chat's past brings it
    //   back (each opening of the chat showed it again).
    const askAgain = () =>
      page.evaluate(() =>
        globalThis.__mockAcpHandlers.get(globalThis.__mockAcpSeq)({
          acp_id: globalThis.__mockAcpSeq,
          type: 'question',
          request_id: 'toolu_hide_me',
          questions: [{ question: 'Which phone number?', options: ['Type it', 'Later'], is_multi_select: false }],
        }),
      )
    await askAgain()
    const hideCard = page.locator('.acp-question-card', { hasText: 'Which phone number?' })
    await hideCard.waitFor()
    await hideCard.getByRole('button', { name: 'Скрыть' }).click()
    await hideCard.waitFor({ state: 'detached' })
    await askAgain()
    await page.waitForTimeout(150)
    assert.equal(await hideCard.count(), 0, 'hidden once, not asked again')
    await page.locator('.msg.agent', { hasText: 'Android APK, Windows EXE' }).waitFor()

    // Journey #5: Native ACP permission_request Approve card
    await page.locator('.composer-input').fill('Please approve tests')
    await page.locator('.send-btn').click()
    await page.locator('.acp-perm-card').waitFor()
    await page.locator('.acp-perm-actions button', { hasText: 'Allow once' }).click()
    await page.locator('.msg.agent', { hasText: 'Permission approved' }).waitFor()

    // Journey #6: ACP ModelPicker + Effort slider calls acpSetModel
    await headerMenu(page, /^Модель/)
    await page.locator('.model-pop .effort-slider').waitFor()
    assert.equal(await page.locator('.model-pop .mp-tui').count(), 0, 'no «/model in the CLI» over ACP: it went as a model id')
    assert.equal(await page.locator('.model-pop .mp-item.active').count(), 1, 'one model in use')
    await page.locator('.model-pop .effort-ticks button', { hasText: 'Высокий' }).click()
    await page.keyboard.press('Escape') // close popover
    await page.locator('.model-pop').waitFor({ state: 'detached' })
    await page.locator('.composer-input').fill('Verify new model')
    await page.locator('.send-btn').click()
    await page.locator('.msg.agent', { hasText: 'gemini-4-neon-high' }).waitFor()

    // (2026-12-22) An agent with an effort option of its own (Claude's adapter): its levels in the
    //   model list, chosen apart from the model; a model the host's agent does not know says what to do.
    const emitNow = (ev) => page.evaluate((ev) => globalThis.__mockAcpHandlers.get(globalThis.__mockAcpSeq)({ acp_id: globalThis.__mockAcpSeq, ...ev }), ev)
    const levels = ['default', 'low', 'medium', 'high', 'xhigh', 'max'].map((id) => ({ id, label: id[0].toUpperCase() + id.slice(1) }))
    await emitNow({ type: 'effort_changed', levels, current: 'medium' })
    await headerMenu(page, /^Модель/)
    // A slider over the levels in their order; «Auto» is a button beside it.
    const slider = page.locator('.model-pop input.effort-slider')
    await slider.waitFor()
    const sliderBox = await slider.boundingBox()
    assert.ok(sliderBox.width > 150 && sliderBox.height >= 16, `the slider is seen: ${JSON.stringify(sliderBox)}`)
    assert.equal(await page.locator('.model-pop .effort-tick').count(), 5, 'the agent\'s own levels, Auto apart')
    assert.equal(await slider.inputValue(), '1', 'medium in use')
    const effortIs = (level) => page.waitForFunction((l) => globalThis.__mockAcpEffort?.get(globalThis.__mockAcpSeq) === l, level)
    // Each stop is over its label.
    const tick = await page.locator('.model-pop .effort-tick', { hasText: 'Оч. высокий' }).boundingBox()
    await page.mouse.click(tick.x + tick.width / 2, sliderBox.y + sliderBox.height / 2)
    await effortIs('xhigh')
    await page.locator('.model-pop .effort-val', { hasText: 'Оч. высокий' }).waitFor()
    await page.locator('.model-pop .effort-auto').click()
    await effortIs('default')
    await page.locator('.model-pop .effort-auto[aria-pressed="true"]').waitFor()
    // From «Auto», the level the thumb stands over is chosen by a click on it.
    const high = await page.locator('.model-pop .effort-tick', { hasText: /^Высокий$/ }).boundingBox()
    await page.mouse.click(high.x + high.width / 2, sliderBox.y + sliderBox.height / 2)
    await effortIs('high')
    await page.locator('.model-pop .effort-tick', { hasText: 'Низкий' }).click()
    await effortIs('low')
    await page.waitForFunction(() => document.querySelector('.model-pop .effort-slider').value === '0')
    // Codex's seven levels: the slider still, names at its ends.
    const seven = ['low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'persistent'].map((id) => ({ id, label: id[0].toUpperCase() + id.slice(1) }))
    await emitNow({ type: 'effort_changed', levels: seven, current: 'xhigh' })
    await page.waitForFunction(() => document.querySelector('.model-pop .effort-slider').max === '6')
    assert.equal(await page.locator('.model-pop .effort-auto').count(), 0, 'no Auto where the agent has none')
    const fits = await page.locator('.model-pop').evaluate((el) => el.scrollWidth <= el.clientWidth + 1)
    assert.ok(fits, 'seven levels fit')
    if (process.env.SHOT) await page.locator('.model-pop').screenshot({ path: process.env.SHOT + '/slider7.png' })

    // (2026-12-23) The agent's permission mode and other options, its slash commands, and a message
    //   into the running turn: what its own terminal has and the chat lost.
    if (await page.locator('.model-pop').count()) await page.keyboard.press('Escape')
    await page.locator('.model-pop').waitFor({ state: 'detached' })
    const chip = page.locator('.opts-chip')
    await page.waitForFunction(() => document.querySelector('.opts-chip')?.innerText.trim() === 'Спрашивать')
    // Codex's options are checked in acp-ui-test.cjs.
    await headerMenu(page, /^Разрешения и режим/)
    await page.locator('.opts-card').waitFor()
    await chip.click()
    await page.locator('.opts-card').waitFor({ state: 'detached' })

    const inputA = page.locator('.composer-input')
    const names = () => page.locator('.slash-name').evaluateAll((els) => els.map((e) => e.firstChild.textContent))
    await inputA.fill('/')
    await page.locator('.slash').waitFor()
    if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT + '/slash.png' })
    assert.deepEqual(await names(), ['/model', '/permissions', '/new', '/fork', '/resume', '/diff', '/compact', '/context', '/review', '/goal', '$audio:generate'])
    await inputA.fill('/co')
    assert.deepEqual((await names()).slice(0, 2), ['/compact', '/context'])
    const promptsNow = () => page.evaluate(() => globalThis.__mockAcpPrompts?.length ?? 0)
    const sentBeforeSlash = await promptsNow()
    await inputA.press('ArrowDown')
    await inputA.press('ArrowUp')
    await inputA.press('Enter')
    assert.equal(await inputA.inputValue(), '/compact ', 'a part of the name is completed, not sent')
    await page.locator('.slash-hint', { hasText: 'optional instructions' }).waitFor()
    assert.equal(await promptsNow(), sentBeforeSlash)
    await inputA.fill('/context')
    await inputA.press('Enter')
    await page.waitForFunction((n) => globalThis.__mockAcpPrompts?.length === n + 1, sentBeforeSlash)
    assert.equal(await page.evaluate(() => globalThis.__mockAcpPrompts.at(-1)), '/context')
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    await inputA.fill('$')
    assert.deepEqual(await names(), ['$audio:generate'], '$: the skills')
    await inputA.fill('/rev')
    await inputA.press('Escape')
    await page.locator('.slash').waitFor({ state: 'detached' })
    assert.equal(await inputA.inputValue(), '/rev')
    await inputA.fill('see /co')
    assert.equal(await page.locator('.slash').count(), 0, 'a path or a slash in a text is no command')
    //   The app's own: opened here, never sent.
    await inputA.fill('/mode')
    await inputA.press('Escape')
    const beforeOwn = await promptsNow()
    await inputA.press('Enter')
    await page.locator('.opts-card').waitFor()
    assert.equal(await promptsNow(), beforeOwn)
    assert.equal(await inputA.inputValue(), '')
    await page.keyboard.press('Escape')
    await page.locator('.slash-btn').click()
    await page.locator('.slash-row', { hasText: '/model' }).click()
    await page.locator('.model-pop').waitFor()
    await page.keyboard.press('Escape')
    await page.locator('.model-pop').waitFor({ state: 'detached' })

    //   «Now» goes into the running turn where the agent takes it: no stop, and the step begun
    //   before the message ends in its place.
    await emitNow({ type: 'can_steer' })
    await inputA.fill('show steps please')
    await inputA.press('Enter')
    await page.locator('.step.live', { hasText: 'Read src/main.rs' }).waitFor()
    const stopsBefore = await page.evaluate(() => globalThis.__mockAcpCancels ?? 0)
    await inputA.fill('also the docs')
    await inputA.press('Alt+Enter')
    await page.locator('.msg.user', { hasText: 'also the docs' }).waitFor()
    assert.deepEqual(await page.evaluate(() => globalThis.__mockSteered), ['also the docs'])
    assert.equal(await page.evaluate(() => globalThis.__mockAcpCancels ?? 0), stopsBefore, 'the turn was not stopped')
    assert.equal(await page.locator('.queue-card').count(), 0)
    await page.locator('.msg.agent', { hasText: 'Готово: тесты проходят.' }).last().waitFor()
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    assert.equal(await page.locator('.step.live').count(), 0)
    //   Not taken (no turn by the agent's account): sent the old way, not lost.
    await page.evaluate(() => (globalThis.__mockSteerRefuse = true))
    await inputA.fill('show steps please')
    await inputA.press('Enter')
    await page.locator('.step.live').first().waitFor()
    await inputA.fill('refused one')
    await inputA.press('Alt+Enter')
    await page.locator('.msg.user', { hasText: 'refused one' }).waitFor()
    assert.equal(await page.evaluate(() => globalThis.__mockAcpCancels), stopsBefore + 1)
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    await headerMenu(page, /^Модель/)
    await page.locator('.model-pop').waitFor()
    // A model without levels: no slider of the agent's.
    await emitNow({ type: 'effort_changed', levels: [], current: null })
    await page.locator('.model-pop .effort-auto, .model-pop .level-slider').first().waitFor({ state: 'detached' })
    await emitNow({ type: 'effort_changed', levels, current: 'medium' })
    await page.locator('.model-pop .level-slider').waitFor()
    if (process.env.SHOT) await page.locator('.model-pop').screenshot({ path: process.env.SHOT + '/slider.png' })
    await page.evaluate(() => (globalThis.__mockModelFail = "Invalid value for config option model: claude-opus-9-9. Model 'claude-opus-9-9' not found"))
    await page.locator('.model-pop .mp-input').fill('claude-opus-9-9')
    await page.locator('.model-pop .mp-go').click()
    await page.locator('.send-err', { hasText: 'claude update' }).waitFor()
    await page.evaluate(() => delete globalThis.__mockModelFail)
    await page.locator('.send-err button').first().click()
    await page.locator('.send-err').waitFor({ state: 'detached' })

    // Journey #6b (2026-12-13): out of its limit, the agent is woken when the limit comes back: a
    //   button under the error, «Continue» sent at that time.
    const acpNow = () => page.evaluate(() => globalThis.__mockAcpSeq)
    const emit = (ev) => page.evaluate((ev) => globalThis.__mockAcpHandlers.get(globalThis.__mockAcpSeq)({ acp_id: globalThis.__mockAcpSeq, ...ev }), ev)
    await emit({ type: 'error', message: "You've hit your usage limit · resets 3pm (UTC)" })
    const wakeBtn = page.locator('.send-err .err-actions button', { hasText: /^Разбудить в \d/ })
    await wakeBtn.waitFor()
    await wakeBtn.click()
    // Set on the host too (it wakes the agent with no device on).
    await page.locator('.send-err .wake-set', { hasText: 'с сервера' }).waitFor()
    assert.ok(await page.evaluate(() => globalThis.__mockWakes?.has(`acp:${globalThis.__mockAcpSeq}`)), 'the host has the wake-up')
    await page.locator('.send-err .err-actions button', { hasText: 'Отменить' }).click()
    await page.waitForFunction(() => !globalThis.__mockWakes?.has(`acp:${globalThis.__mockAcpSeq}`))
    // A host that cannot keep it: this device sends «Продолжай» itself, as before.
    await page.evaluate(() => (globalThis.__mockWakeFail = true))
    // (2026-12-22) «Another time»: a time of day (not «in N minutes») and the text sent then.
    await page.locator('.send-err .err-actions button', { hasText: 'Другое время…' }).click()
    const wakeDlg = page.locator('dialog[open]', { hasText: 'Разбудить агента' })
    await wakeDlg.waitFor()
    await wakeDlg.locator('button', { hasText: 'К возврату лимита' }).waitFor()
    const in30 = await page.evaluate(() => {
      const d = new Date(Date.now() + 30 * 60_000)
      return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
    })
    await wakeDlg.locator('input[type=time]').fill(in30)
    await wakeDlg.locator('.when', { hasText: in30 }).waitFor()
    await wakeDlg.locator('textarea').fill('Продолжай, лимит вернулся')
    await wakeDlg.getByRole('button', { name: 'Поставить' }).click()
    await page.locator('.send-err .wake-set', { hasText: 'Продолжай, лимит вернулся' }).waitFor()
    const usersBeforeWake = await page.locator('.msg.user').count()
    await page.evaluate(() => {
      const real = Date.now
      globalThis.__realNow = real
      Date.now = () => real() + 3_600_000
    })
    await page.waitForFunction((n) => document.querySelectorAll('.msg.user').length > n, usersBeforeWake, { timeout: 25_000 })
    await page.evaluate(() => ((Date.now = globalThis.__realNow), (globalThis.__mockWakeFail = false)))
    assert.match(await page.locator('.msg.user').last().innerText(), /Продолжай, лимит вернулся/)
    await page.locator('.send-err').waitFor({ state: 'detached' })
    assert.ok((await page.evaluate(() => globalThis.__mockNotifications ?? [])).some((n) => /агент разбужен/.test(n.title)), 'told it was woken')
    // (2026-12-17) Without a limit error too: the chat's ⋯ menu sets the wake-up and cancels it.
    await headerMenu(page, /^Разбудить позже/)
    await wakeDlg.waitFor()
    assert.equal(await wakeDlg.locator('textarea').inputValue(), 'Продолжай, лимит вернулся', 'the last text is the next one')
    await wakeDlg.locator('textarea').fill('Продолжай')
    await wakeDlg.getByRole('button', { name: 'Поставить' }).click()
    await page.waitForFunction(() => globalThis.__mockWakes?.has(`acp:${globalThis.__mockAcpSeq}`))
    await headerMenu(page, /^Отменить пробуждение в \d/)
    await page.waitForFunction(() => !globalThis.__mockWakes?.has(`acp:${globalThis.__mockAcpSeq}`))

    // (2026-12-22) The usage window started on a schedule: its times and the request's text.
    await headerMenu(page, /^Запуск лимита по расписанию/)
    const nudgeDlg = page.locator('dialog[open]', { hasText: 'Запуск окна лимита' })
    await nudgeDlg.waitFor()
    const nudgeTimes = nudgeDlg.locator('input').first()
    const nudgeText = nudgeDlg.locator('input').nth(1)
    assert.equal(await nudgeText.inputValue(), 'Reply with one word: ok', 'the default request')
    await nudgeTimes.fill('06:30, 25:00')
    await nudgeDlg.getByRole('button', { name: 'Сохранить' }).click()
    await nudgeDlg.locator('.error', { hasText: '25:00' }).waitFor()
    await nudgeTimes.fill('06:30, 11:30')
    await nudgeText.fill('ping')
    await nudgeDlg.getByRole('button', { name: 'Сохранить' }).click()
    await nudgeDlg.waitFor({ state: 'detached' })
    assert.deepEqual(await page.evaluate(() => globalThis.__mockNudges), [{ agent: 'antigravity', times: ['06:30', '11:30'], prompt: 'ping' }])
    await headerMenu(page, /^Запуск лимита по расписанию/)
    await nudgeDlg.waitFor()
    assert.equal(await nudgeText.inputValue(), 'ping', 'the request set is shown')
    await nudgeTimes.fill('')
    await nudgeDlg.getByRole('button', { name: 'Сохранить' }).click()
    await nudgeDlg.waitFor({ state: 'detached' })
    assert.deepEqual(await page.evaluate(() => globalThis.__mockNudges[0].times), [], 'off')

    // (2026-12-17) The summary Claude Code goes on from after compacting comes as the user's message:
    //   folded, as thinking is, not a screenful of text.
    await emit({ type: 'user_message_chunk', text: 'This session is being continued from a previous conversation that ran out of context. Summary: SECRET-LONG-SUMMARY' })
    const compact = page.locator('.compact-note', { hasText: 'Чат сжат' })
    await compact.waitFor()
    assert.equal(await page.locator('.thread', { hasText: 'SECRET-LONG-SUMMARY' }).count(), 0, 'folded')
    await compact.locator('.step-head').click()
    await compact.locator('.thought-text', { hasText: 'SECRET-LONG-SUMMARY' }).waitFor()
    await compact.locator('.step-head').click()

    // (2026-12-17) A long chat opens at its end; earlier messages come with «Показать более ранние».
    for (let i = 0; i < 50; i++) {
      await emit({ type: 'user_message_chunk', text: `long-q-${i}` })
      await emit({ type: 'message_chunk', text: `long-a-${i}` })
    }
    const older = page.locator('.older-btn', { hasText: 'Показать более ранние' })
    await older.waitFor()
    assert.equal(await page.locator('.msg.user', { hasText: /^\s*long-q-0\s*$/ }).count(), 0, 'the start is not drawn')
    await page.locator('.msg.agent', { hasText: 'long-a-49' }).waitFor()
    while (await older.count()) await older.click()
    await page.locator('.msg.user', { hasText: /^\s*long-q-0\s*$/ }).waitFor()

    // (2026-12-22) The place in a chat is kept when another screen or tab is shown and it comes back
    //   (it opened at its end, or anywhere); while it lays out, a veil with a ring covers it.
    const q20 = page.locator('.msg.user', { hasText: /^\s*long-q-20\s*$/ })
    await page.locator('.feed-veil').waitFor({ state: 'detached' })
    await q20.evaluate((el) => el.scrollIntoView({ block: 'center' }))
    await page.waitForTimeout(100)
    // Measured in the feed: a banner above it may come and go.
    const inFeed = () => q20.evaluate((el) => el.getBoundingClientRect().top - el.closest('.feed').getBoundingClientRect().top)
    const yBefore = await inFeed()
    await page.evaluate(() => (location.hash = '#/keys'))
    await page.locator('.feed').waitFor({ state: 'detached' })
    await page.evaluate(() => (location.hash = '#/session'))
    await q20.waitFor()
    await page.locator('.feed-veil').waitFor({ state: 'detached' })
    const yAfter = await inFeed()
    assert.ok(Math.abs(yAfter - yBefore) < 40, `the same place: ${yBefore} → ${yAfter}`)
    await page.locator('.jump-bottom').click()
    await page.locator('.jump-bottom').waitFor({ state: 'detached' })

    // Journey #6c' (2026-12-13): the connection goes in the middle of a turn while the agent goes on
    //   on the host: the chat joins it again by itself — the same agent, the same tab — and the
    //   rest of the answer arrives (before, the turn ended with «Request interrupted by user»).
    const keptId = await acpNow()
    const keptTabs = await page.locator('.tabs .tab:not(.home)').count()
    await emit({ type: 'message_chunk', text: 'Начинаю долгую задачу. ' })
    await emit({ type: 'detached' })
    const rejoining = page.locator('.banner', { hasText: 'Подключение…' })
    await rejoining.waitFor()
    await page.waitForFunction((id) => (globalThis.__mockAcpReattached ?? []).includes(id), keptId, { timeout: 10000 })
    await rejoining.waitFor({ state: 'detached' })
    assert.equal(await acpNow(), keptId, 'the same agent, not a new one')
    assert.equal(await page.locator('.tabs .tab:not(.home)').count(), keptTabs, 'in the same tab')
    await emit({ type: 'message_chunk', text: 'Готово после обрыва.' })
    await emit({ type: 'turn_done', stop_reason: 'end_turn' })
    await page.locator('.msg', { hasText: 'Готово после обрыва.' }).waitFor()

    // Journey #6c (2026-12-13): the connection went (a network change): «Reconnect» brings the ACP
    //   chat back in its tab (before, only the SSH came back and the chat stayed closed).
    const tabsBeforeLoss = await page.locator('.tabs .tab:not(.home)').count()
    const lostId = await acpNow()
    await emit({ type: 'closed', reason: 'connection lost' })
    const reconnect = page.locator('.banner.offline button', { hasText: 'Переподключить' })
    await reconnect.click()
    await page.waitForFunction((id) => globalThis.__mockAcpSeq > id, lostId)
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.banner.offline').waitFor({ state: 'detached' })
    assert.equal(await page.locator('.banner.info', { hasText: 'Подключение…' }).count(), 0)
    assert.equal(await page.locator('.tabs .tab:not(.home)').count(), tabsBeforeLoss, 'in the same tab, not a new one')
    await page.locator('.tabs .tab.acp-tab.active').waitFor()

    // Journey #6d (2026-12-13): «finished» is posted, and is a kind of its own in Settings.
    const doneCount = () => page.evaluate(() => (globalThis.__mockNotifications ?? []).filter((n) => n.level === 'done' && !/разбуд/.test(n.title)).length)
    const done0 = await doneCount()
    await page.locator('.composer-input').fill('steps please')
    await page.locator('.send-btn').click()
    await page.evaluate(() => Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true }))
    await page.waitForFunction((n) => (globalThis.__mockNotifications ?? []).filter((x) => x.level === 'done' && !/разбуд/.test(x.title)).length > n, done0)
    await page.evaluate(() => delete document.visibilityState)

    // Journey #6e (2026-12-14, 2026-12-16): an agent another device (the PC) started is in the
    //   host's menu, joined with its conversation so far (no notifications about the past); both
    //   devices go on with it at once: the PC's turn shows here, a message written meanwhile waits
    //   for its end, a permission the PC gave is no longer asked here, the PC's model is shown.
    await page.evaluate(() => (globalThis.__mockAcpRunning = [{ keep: 'a'.repeat(32), here: false, agent: 'antigravity', label: 'Antigravity CLI', cwd: '/home/alice/pc-work', session_id: 'pc-sess-1' }]))
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.tmux-screen-actions button', { hasText: 'Обновить' }).click()
    const pcCard = page.locator('.tmux-screen .elsewhere-card', { hasText: 'на другом устройстве' })
    await pcCard.waitFor()
    const notes0 = await page.evaluate(() => (globalThis.__mockNotifications ?? []).length)
    await pcCard.locator('.tmux-card-main').click()
    await page.locator('.msg.user', { hasText: 'Asked on the other device' }).waitFor()
    await page.locator('.msg.agent', { hasText: 'Answered there.' }).waitFor()
    assert.equal(await page.locator('.acp-question-card').count(), 0, 'a question answered there is not asked here')
    assert.equal(await page.evaluate(() => (globalThis.__mockNotifications ?? []).length), notes0, 'no news about the past')
    assert.ok(!(await page.locator('.composer-input').isDisabled()), 'both devices write')
    const prompts0 = await page.evaluate(() => (globalThis.__mockAcpPrompts ?? []).length)
    await emit({ type: 'user_message_chunk', text: 'Second question from the PC' })
    await emit({ type: 'turn_started' })
    await page.locator('.msg.user', { hasText: 'Second question from the PC' }).waitFor()
    await emit({ type: 'permission_request', request_id: '900', title: 'Run rm on the PC', description: 'rm -rf build', options: [{ option_id: 'allow_once', name: 'Allow', kind: 'allow_once' }] })
    const permCard = page.locator('.acp-perm-card', { hasText: 'Run rm on the PC' })
    await permCard.waitFor()
    await emit({ type: 'answered', request_id: '900' })
    await permCard.waitFor({ state: 'detached' })
    await page.locator('.composer-input').fill('Written here meanwhile')
    await page.locator('.send-btn').click()
    await page.locator('.queue-text', { hasText: 'Written here meanwhile' }).waitFor()
    assert.equal(await page.evaluate(() => (globalThis.__mockAcpPrompts ?? []).length), prompts0, 'waits for the PC\'s turn')
    await emit({ type: 'message_chunk', text: 'PC turn answered.' })
    await emit({ type: 'other_turn_done', stop_reason: 'end_turn' })
    await page.waitForFunction((n) => (globalThis.__mockAcpPrompts ?? []).length > n, prompts0)
    assert.equal(await page.evaluate(() => globalThis.__mockAcpPrompts.at(-1)), 'Written here meanwhile')
    await page.locator('.msg.agent', { hasText: 'PC turn answered.' }).waitFor()
    await emit({ type: 'model_changed', model: 'Claude Opus 5.5' })
    await headerMenu(page, /^Модель/)
    await page.locator('.model-pop .mp-item.active', { hasText: 'Claude Opus 5.5' }).waitFor()
    await page.keyboard.press('Escape')
    await page.locator('.model-pop').waitFor({ state: 'detached' })
    await page.evaluate(() => (globalThis.__mockAcpRunning = []))
    // Wide tabs: a tab is at most a browser tab's width; the sessions scroll
    //   with the mouse wheel anywhere on the bar and with arrows; the host's name stays in sight.
    {
      const vp = page.viewportSize()
      await page.setViewportSize({ width: 900, height: vp.height })
      const strip = page.locator('.tabs .strip')
      const widths = await page.locator('.grp-tabs .tab').evaluateAll((xs) => xs.map((x) => x.getBoundingClientRect().width))
      assert.ok(widths.length >= 3 && widths.every((w) => w <= 280), `tab widths ${widths}`)
      const right = page.getByRole('button', { name: 'Прокрутить вправо' })
      await right.waitFor()
      await strip.evaluate((el) => (el.scrollLeft = 0))
      await page.mouse.move(300, 30)
      await page.mouse.wheel(0, 200)
      await page.waitForFunction(() => document.querySelector('.tabs .strip').scrollLeft > 100)
      await page.getByRole('button', { name: 'Прокрутить влево' }).click()
      await page.waitForFunction(() => document.querySelector('.tabs .strip').scrollLeft === 0)
      await right.click()
      await page.waitForFunction(() => document.querySelector('.tabs .strip').scrollLeft > 100)
      const head = await page.locator('.tab-group .grp-host').first().boundingBox()
      const box = await strip.boundingBox()
      assert.ok(head.x >= box.x - 1 && head.x < box.x + 40, 'the host name stays in sight')
      await page.setViewportSize(vp)
    }
    const tabsJoined = await page.locator('.tabs .tab:not(.home)').count()
    await page.locator('.tabs .tab.acp-tab.active .close').click()
    await page.waitForFunction((n) => document.querySelectorAll('.tabs .tab:not(.home)').length < n, tabsJoined)
    await page.locator('.tabs .tab.acp-tab', { hasText: 'steps please' }).click()
    await page.locator('.tabs .tab.acp-tab.active', { hasText: 'steps please' }).waitFor()

    // Journey #7: Predictable Back from ACP -> Choice Screen -> Back -> Hosts -> tap host card -> returns STRAIGHT to ACP (ACP priority)!
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.tmux-screen .acp-card').first().waitFor()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.host').filter({ hasText: 'nas' }).first().waitFor()
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    // The live ACP session is in the host's menu: one click back to it.
    await page.locator('.tmux-screen .acp-card .tmux-card-main').first().click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    // The same chat (it opens at its end: the long run of messages above is its latest).
    await page.locator('.msg.agent', { hasText: 'long-a-49' }).first().waitFor()

    // Journey #8: Closing the original tmux tab MUST NOT kill the active ACP session!
    await page.locator('.tabs .tab:not(.home):not(.acp-tab) .close').first().click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.composer-input').fill('Still alive after tmux tab closed')
    await page.locator('.send-btn').click()
    await page.locator('.msg.agent', { hasText: 'Still alive after tmux tab closed' }).waitFor()

    // Journey #9: Explicit End ACP closes ACP tab cleanly
    await page.locator('.tabs .tab.acp-tab.active .close').click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor({ state: 'detached' })

    // Journey #10: Resume server-side saved ACP session (`Overview of ACP Features`) from Choice Screen ->
    // replays user_message_chunk as user bubble, agent reply as agent card, AND thinking-card is NOT stuck!
    await page.goto(base + '#/hosts')
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await openArchive(page)
    await page.locator('.tmux-screen .saved-acp-card', { hasText: 'Overview of ACP Features' }).waitFor()
    //     Opening takes seconds on a slow network: the card says it is opening.
    await page.evaluate(() => (globalThis.__mockAcpStartDelay = 800))
    await page.locator('.tmux-screen .saved-acp-card button', { hasText: 'Overview of ACP Features' }).click()
    await page.locator('.saved-acp-card.opening .opening-tag', { hasText: 'Открывается…' }).waitFor()
    await page.locator('.tmux-screen .loading-bar').waitFor()
    await page.evaluate(() => (globalThis.__mockAcpStartDelay = 0))
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.msg.user', { hasText: 'Resumed user prompt from server' }).waitFor()
    await page.locator('.msg.agent', { hasText: 'Resumed ACP reply from server history.' }).waitFor()
    assert.equal(await page.locator('.thinking-card').count(), 0, 'Ready after session/load must clear busy spinner')

    // Journey #11: Switching ACP tab -> tmux tab -> back to ACP tab keeps ALL ACP messages intact,
    // and localStorage `omnimea.acpHistory.v1` persists + merges without duplicating on re-resume!
    await page.locator('.composer-input').fill('Tab switch persistence check')
    await page.locator('.send-btn').click()
    await page.locator('.msg.agent', { hasText: 'Tab switch persistence check' }).waitFor()
    // The ACP session runs over the host menu's connection, hidden (no tab was asked for): its CLI
    // makes it a tab. Then to the SSH tab and back to the ACP tab, more than once.
    const sshTab = page.locator('.tabs .tab:not(.home):not(.acp-tab)').first()
    const acpTab = page.locator('.tabs .tab.acp-tab').first()
    assert.equal(await sshTab.count(), 0, 'no tab for the menu the ACP session was started from')
    await page.locator('header .agent-toggle').click()
    await sshTab.waitFor()
    await page.waitForTimeout(150)
    await acpTab.click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.msg.user', { hasText: 'Resumed user prompt from server' }).waitFor()
    await page.locator('.msg.agent', { hasText: 'Tab switch persistence check' }).waitFor()
    const storedAcp = await page.evaluate(() => {
      const raw = globalThis.__omnimeaAgentStore.getItem('omnimea.acpHistory.v1')
      return raw ? JSON.parse(raw) : null
    })
    assert.ok(storedAcp && Object.keys(storedAcp.sessions || {}).length >= 1, 'ACP history must be persisted in localStorage')
    const savedEntry = Object.values(storedAcp.sessions).find((s) => s.sessionId === 'acp-saved-001')
    assert.ok(savedEntry && savedEntry.messages.length >= 4, 'Persisted ACP history must include replayed and new turns')

    // Close ACP tab and SSH tab, then reconnect to `nas` and resume `acp-saved-001` again ->
    // verify zero duplicate user_message_chunk entries when merging localStorage + server replay!
    await page.locator('.tabs .tab.acp-tab.active .close').click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor({ state: 'detached' })
    await page.locator('.tabs .tab:not(.home) .close').first().click()
    await page.goto(base + '#/hosts')
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await openArchive(page)
    await page.locator('.tmux-screen .saved-acp-card button', { hasText: 'Overview of ACP Features' }).waitFor()
    await page.locator('.tmux-screen .saved-acp-card button', { hasText: 'Overview of ACP Features' }).click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor()
    await page.locator('.msg.user', { hasText: 'Resumed user prompt from server' }).waitFor()
    assert.equal(
      await page.locator('.msg.user', { hasText: 'Resumed user prompt from server' }).count(),
      1,
      'Merging cached + replayed ACP history must not duplicate turns',
    )
    // The agent's work shows as it happens, in order: thinking, reading,
    // editing, running (a failed run in red), with the plan above the composer while it works.
    await page.locator('.composer-input').fill('show steps please')
    await page.keyboard.press('Enter')
    await page.locator('.step.live', { hasText: 'Read src/main.rs' }).waitFor()
    assert.match(await page.locator('.plan-card').innerText(), /План\s*0\/3[\s\S]*Прочитать код/)
    assert.match(await page.locator('.thinking-card').innerText(), /Read src\/main\.rs/)
    await page.locator('.msg.agent', { hasText: 'Готово: тесты проходят.' }).waitFor()
    const turn = page.locator('.msg.agent').filter({ has: page.locator('.step') }).last()
    const steps = await turn.locator('.step .step-title').allInnerTexts()
    assert.deepEqual(steps, ['Размышления', 'Read src/main.rs', 'Edit src/main.rs', 'cargo test', 'cargo test'])
    assert.equal(await turn.locator('.step.fail').count(), 1)
    assert.equal(await turn.locator('.step-loc').first().innerText(), 'main.rs:12')
    await turn.locator('.step', { hasText: 'Edit src/main.rs' }).locator('.step-head').click()
    assert.equal(await turn.locator('.tool-out .add').innerText(), '+let x = 2')
    assert.equal(await turn.locator('.tool-out .del').innerText(), '-let x = 1')
    await page.locator('.plan-card').waitFor({ state: 'detached' })
    assert.equal(await page.locator('.step.live').count(), 0)
    // Messages written while the agent works wait in a queue and go one by
    // one as turns end; "Now" (Alt+Enter) stops the turn and sends at once.
    const composerA = page.locator('.composer-input')
    await composerA.fill('show steps please')
    await page.keyboard.press('Enter')
    await page.locator('.step.live').first().waitFor()
    assert.match(await page.locator('.send-btn').innerText(), /В очередь/)
    await composerA.fill('first queued')
    await page.keyboard.press('Enter')
    await composerA.fill('second queued')
    await page.keyboard.press('Enter')
    assert.deepEqual(await page.locator('.queue-item .queue-text').allInnerTexts(), ['first queued', 'second queued'])
    assert.equal(await page.locator('.msg.user', { hasText: 'first queued' }).count(), 0, 'not sent while the agent works')
    await page.locator('.msg.user', { hasText: 'second queued' }).waitFor()
    await page.locator('.queue-card').waitFor({ state: 'detached' })
    const userOrder = await page.locator('.msg.user').allInnerTexts()
    assert.deepEqual(userOrder.slice(-2).map((x) => x.trim()), ['first queued', 'second queued'])
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    await composerA.fill('show steps please')
    await page.keyboard.press('Enter')
    await page.locator('.step.live').first().waitFor()
    const cancels = await page.evaluate(() => globalThis.__mockAcpCancels ?? 0)
    await composerA.fill('urgent now')
    await page.keyboard.press('Alt+Enter')
    await page.locator('.msg.user', { hasText: 'urgent now' }).waitFor()
    assert.equal(await page.evaluate(() => globalThis.__mockAcpCancels), cancels + 1, 'the running turn was stopped for it')
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    // The agent went on by itself after its turn (a background task it
    // waited for finished) — no prompt of ours, so no answer ends that work. It looked busy for
    // good, a message only went to the queue and Stop did nothing. Now a message goes at once…
    const ownWork = (text) =>
      page.evaluate((text) => {
        const id = globalThis.__mockAcpLastPrompted
        const on = globalThis.__mockAcpHandlers.get(id)
        on({ type: 'tool_call', acp_id: id, tool_call_id: `own-${Date.now()}`, title: 'gh run watch', kind: 'execute', status: 'completed', output: 'rc=0', locations: [] })
        on({ type: 'message_chunk', acp_id: id, text })
      }, text)
    await ownWork('Сборка Windows готова.')
    await page.locator('.thinking-card').waitFor()
    assert.doesNotMatch(await page.locator('.send-btn').innerText(), /В очередь/, 'nothing to wait for: no queue')
    assert.equal(await page.locator('.send-now-btn').count(), 0)
    await composerA.fill('while it works by itself')
    await page.keyboard.press('Enter')
    await page.locator('.msg.user', { hasText: 'while it works by itself' }).waitFor()
    assert.equal(await page.locator('.queue-card').count(), 0, 'sent, not queued')
    assert.equal(await page.evaluate(() => globalThis.__mockAcpPrompts.at(-1)), 'while it works by itself')
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    //     …its busy state ends once it goes quiet…
    await ownWork('Выложил сборки.')
    await page.locator('.thinking-card').waitFor()
    await page.locator('.thinking-card').waitFor({ state: 'detached', timeout: 13000 })
    assert.match(await page.locator('.send-btn').innerText(), /Отправить/)
    //     …and Stop ends it at once, though the agent answers no prompt for it.
    await ownWork('Ещё работаю.')
    await page.locator('.thinking-card .thinking-stop').waitFor()
    const ownCancels = await page.evaluate(() => globalThis.__mockAcpCancels)
    await page.locator('.thinking-card .thinking-stop').click()
    await page.locator('.thinking-card').waitFor({ state: 'detached', timeout: 1500 })
    assert.equal(await page.evaluate(() => globalThis.__mockAcpCancels), ownCancels + 1, 'the agent was told to stop')
    // The right button on a message copies it (the webview's menu was there).
    await page.locator('.msg.agent', { hasText: 'Ещё работаю.' }).last().click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Копировать сообщение' }).click()
    await page.waitForFunction(async () => /Ещё работаю\./.test(await navigator.clipboard.readText()))
    // Close resumed ACP cleanly before continuing
    await page.locator('.tabs .tab.acp-tab.active .close').click()
    await page.locator('.tabs .tab.acp-tab.active').waitFor({ state: 'detached' })
    // Its hidden connection (the host menu it was started from) went with it: a shell to `nas`
    // for the Inbox below.
    await page.goto(base + '#/hosts')
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.std-cli-card button').click()
    await page.locator('.tabs .tab:not(.home)').first().waitFor()

    // 15k. Phase 3.1: herdr-core (`hc`) terminals sit next to tmux panes: listed as `hc · <name>` in the
    //      Inbox, opened in Agent Chat, prompts go to the `hc:<address>` pane, CLI enters with `hc attach`.
    await page.evaluate(() => {
      globalThis.__mockSpawnedPanes = [
        ...(globalThis.__mockSpawnedPanes || []),
        {
          session_id: 'herdr', session_name: 'review', window_index: 0, window_name: 'review / 1',
          pane_id: 'hc:review', pane_index: 0, pane_pid: 7001, pane_title: 'review', current_command: 'claude',
          cwd: '/home/alice/project', width: 200, height: 50, active: true, attached: false, agent: 'claude',
          agent_label: 'Claude Code', agent_command: 'claude', state: 'blocked', state_source: 'osc7501',
          state_reason: 'Approve deploy?', preview: 'Approve deploy?',
        },
      ]
    })
    await page.goto(base + '#/inbox')
    await page.getByRole('button', { name: 'Обновить всех' }).click()
    const hcCard = page.locator('.inbox-card', { hasText: 'hc · review' }).first()
    await hcCard.waitFor()
    assert.ok((await hcCard.textContent()).includes('Approve deploy?'), 'herdr card shows its OSC 7501 message')
    await page.evaluate(() => (globalThis.__mockTermWrites = []))
    await hcCard.click()
    // The agent's TUI first (the default): the CLI goes in with `hc attach`; the chat is a button away.
    await page.waitForFunction(() => (globalThis.__mockTermWrites || []).some((w) => w.text === "hc attach 'review'\n"))
    await page.locator('header .agent-toggle').click()
    await page.locator('.agent-shell').waitFor()
    const hcComposer = page.locator('.composer-input')
    await hcComposer.fill('Ship it')
    await page.keyboard.press('Enter')
    await page.waitForFunction(() => (globalThis.__mockTmuxSent || []).some((s) => s.paneId === 'hc:review' && s.text === 'Ship it'))
    await page.locator('header .agent-toggle').first().click()
    await page.waitForFunction(() => (globalThis.__mockTermWrites || []).some((w) => w.text === "hc attach 'review'\n"))
    const hcWrites = await page.evaluate(() => globalThis.__mockTermWrites || [])
    assert.ok(!hcWrites.some((w) => w.text.includes("select-pane -t 'hc:review'")), 'herdr panes are never attached through tmux')
    await page.locator('.agent-toggle').first().click()
    await page.locator('.agent-shell').waitFor()

    // 15l. Phase 3.2: Quick Actions. A snippet marked "quick" becomes a button above the agent
    //      composer; it runs in its own `omnimea-actions` window in the agent's folder, the sheet
    //      follows the output to the exit code, the result goes to the DRAFT (not sent), and closing
    //      kills only that window.
    await page.locator('nav').getByRole('button', { name: /Сниппеты/ }).click()
    await page.getByRole('button', { name: 'Новый сниппет' }).click()
    await page.getByRole('dialog').getByLabel('Название').fill('Тесты')
    await page.getByRole('dialog').getByLabel('Команда', { exact: true }).fill('cargo test fail_case')
    await page.getByRole('dialog').getByLabel(/Быстрое действие/).check()
    await page.getByRole('dialog').getByRole('button', { name: 'Сохранить' }).click()
    await page.getByRole('dialog').waitFor({ state: 'hidden' })
    await page.goto(base + '#/inbox')
    await page.locator('.inbox-card', { hasText: 'hc · review' }).first().click()
    await page.locator('.agent-shell').waitFor()
    const qaChip = page.locator('.qa-bar .qa-chip', { hasText: 'Тесты' })
    await qaChip.waitFor()
    const sentBeforeQa = await page.evaluate(() => (globalThis.__mockTmuxSent || []).length)
    await qaChip.click()
    const qaSheet = page.locator('.qa-sheet')
    await qaSheet.getByText('Ошибка (код 1)').waitFor({ timeout: 10000 })
    assert.ok((await qaSheet.locator('.qa-out').textContent()).includes('auth::token ... FAILED'), 'sheet shows the output')
    assert.ok(!(await qaSheet.locator('.qa-out').textContent()).includes('__OMNIMEA_ACTION_EXIT__'), 'marker and prompt are hidden')
    if (shotDir) {
      await page.screenshot({ path: path.join(shotDir, '15l-quick-actions-desktop.png') })
      await page.setViewportSize({ width: 412, height: 915 })
      await page.waitForTimeout(300)
      await page.screenshot({ path: path.join(shotDir, '15l-quick-actions-mobile.png') })
      await page.setViewportSize({ width: 1440, height: 900 })
    }
    const qaRun = await page.evaluate(() => (globalThis.__mockQuickRuns || []).at(-1))
    assert.deepEqual([qaRun.command, qaRun.dir, qaRun.label], ['cargo test fail_case', '/home/alice/project', 'Тесты'])
    assert.equal(qaRun.herdr, true, 'next to an hc agent the action runs as an hc terminal (no tmux on such hosts)')
    await qaSheet.getByRole('button', { name: 'Открыть в CLI' }).waitFor()
    await qaSheet.getByRole('button', { name: 'Отправить агенту' }).click()
    const qaDraft = await page.locator('.composer-input').inputValue()
    assert.ok(qaDraft.startsWith('Быстрое действие «Тесты» (`cargo test fail_case`): ошибка (код 1).'), qaDraft)
    assert.ok(qaDraft.includes('auth::token: expected false, got true') && qaDraft.includes('Разберись'), 'draft carries output + ask')
    assert.equal(await page.evaluate(() => (globalThis.__mockTmuxSent || []).length), sentBeforeQa, 'nothing is sent by itself')
    await page.locator('.qa-bar .qa-chip.current').click()
    await qaSheet.getByRole('button', { name: 'Закрыть окно' }).click()
    await qaSheet.waitFor({ state: 'hidden' })
    assert.deepEqual(await page.evaluate(() => globalThis.__mockQuickClosed), [qaRun.paneId])
    await page.locator('.composer-input').fill('')

    // 16. Verify Sync screen renders immediately with Share button + Settings shows Quick PIN lock.
    await page.goto(base + '#/sync')
    await page.getByRole('button', { name: 'Поделиться хранилищем' }).first().waitFor()
    await page.goto(base + '#/settings')
    await page.getByRole('switch', { name: 'Блокировка PIN-кодом' }).waitFor()

    // 17. Verify Quick Start first-launch path goes straight to Hosts with upgrade banner.
    await page.goto(base + '?fresh#/hosts')
    await page.getByRole('button', { name: 'Заблокировать' }).click()
    await page.getByRole('button', { name: 'Начать сразу (к хостам)' }).click()
    await page.locator('.qs-banner').waitFor()
    //     Review 02: no export or copies until the master password and the 24 words are done.
    await page.evaluate(() => (location.hash = '#/sync'))
    await page.locator('.quick-start').waitFor()
    assert.equal(await page.getByRole('button', { name: 'Поделиться хранилищем' }).count(), 0, 'no share for Quick Start')
    assert.equal(await page.locator('.methods').count(), 0, 'no cloud copies for Quick Start')
    await page.locator('.quick-start').getByRole('button', { name: 'Настроить пароль' }).click()
    const promote = page.getByRole('dialog')
    await promote.locator('input[type=password]').nth(0).fill('correct horse battery')
    await promote.locator('input[type=password]').nth(1).fill('correct horse battery')
    await promote.getByRole('button', { name: 'Настроить пароль' }).click()
    await promote.locator('.words li').nth(23).waitFor()
    assert.ok(await promote.getByRole('button', { name: 'Продолжить' }).isDisabled(), 'words not confirmed yet')
    await page.keyboard.press('Escape')
    await promote.locator('.words').waitFor()
    await promote.getByRole('checkbox').check()
    await promote.getByRole('button', { name: 'Продолжить' }).click()
    await promote.waitFor({ state: 'hidden' })
    await page.getByRole('button', { name: 'Поделиться хранилищем' }).first().waitFor()
    assert.equal(await page.locator('.quick-start').count(), 0)

    // 18. Verify step-by-step Android Back navigation stack (window.__omnimeaBack):
    // hosts -> settings -> sync -> Back -> settings -> Back -> hosts -> Back -> exit
    await page.goto(base + '#/hosts')
    await page.getByRole('button', { name: 'Настройки' }).first().click()
    await page.getByRole('heading', { name: 'Настройки' }).waitFor()
    await page.getByRole('button', { name: 'Синхронизация' }).first().click()
    await page.getByRole('heading', { name: 'Синхронизация' }).waitFor()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.getByRole('heading', { name: 'Настройки' }).waitFor()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'handled')
    await page.locator('.host').first().waitFor()
    assert.equal(await page.evaluate(() => window.__omnimeaBack()), 'exit')

    // 19. Claude Code's background sessions screen (recorded on a tablet): a card with its sessions,
    //     no chat bubbles made of its hints; tapping a session moves the selection and opens it.
    await page.evaluate((content) => (globalThis.__mockPaneContent = { '*': content }),
      fs.readFileSync(path.join(__dirname, 'fixtures', 'claude-agents-view.txt'), 'utf8'))
    await page.goto(base + '#/hosts')
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.tmux-card', { hasText: 'Claude Code' }).first().locator('.chat-beta-btn').click()
    const agentsCard = page.locator('.question-card', { hasText: 'Claude Code · фоновые сессии' })
    await agentsCard.waitFor()
    assert.equal(await page.locator('.msg.user', { hasText: 'Sessions at work' }).count(), 0, 'screen hints are not user messages')
    assert.equal(await agentsCard.locator('.q-opt').count(), 2)
    const keysBefore = await page.evaluate(() => (globalThis.__mockTmuxKeys || []).length)
    await agentsCard.locator('.q-opt', { hasText: 'Десктоп-аудит' }).click()
    await page.waitForFunction((n) => (globalThis.__mockTmuxKeys || []).length >= n + 2, keysBefore)
    assert.deepEqual((await page.evaluate(() => globalThis.__mockTmuxKeys)).slice(keysBefore).map((k) => k.key), ['Down', 'Enter'])
    await page.evaluate(() => delete globalThis.__mockPaneContent)

    // 20. The agent's TUI is the default way in (2026-12-11), the chat is a beta behind a button.
    //     a) A tmux card on the choice screen attaches the CLI to the pane: the agent's own TUI.
    await page.evaluate(() => {
      globalThis.__omnimeaAgentStore?.removeItem('omnimea.hostView.v1')
      globalThis.__mockTermWrites = []
      globalThis.__mockTmuxScroll = []
    })
    await page.goto(base + '#/hosts')
    await page.reload()
    const rows = () => page.evaluate(() => (document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? '').replace(/ /g, ' '))
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.tmux-card', { hasText: 'Claude Code' }).first().locator('.chat-beta-btn').waitFor()
    await page.locator('.tmux-card .tmux-card-main', { hasText: 'Claude Code' }).first().click()
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    assert.equal(await page.locator('.agent-shell').count(), 0, 'no chat: the TUI in the CLI')
    assert.match(await page.locator('header .agent-toggle').innerText(), /Чат\s*β/)
    //     b) The wheel scrolls the pane's history in tmux (copy mode, out-of-band), never ↑/↓ into
    //        the agent; typing leaves copy mode first.
    await page.locator('.term-frame:not(.hidden) .xterm-screen').hover()
    const writesBeforeWheel = (await page.evaluate(() => globalThis.__mockTermWrites)).length
    for (let i = 0; i < 12; i++) {
      await page.mouse.wheel(0, -100)
      await page.waitForTimeout(20)
    }
    await page.waitForFunction(() => (globalThis.__mockTmuxScroll || []).reduce((a, x) => a + x.lines, 0) >= 60)
    await page.waitForTimeout(400)
    const scrolls = await page.evaluate(() => globalThis.__mockTmuxScroll)
    // One command on its way at a time; what the wheel adds meanwhile goes in the next one.
    assert.ok(scrolls.length <= 5, `wheel notches are sent together, not one round trip each: ${JSON.stringify(scrolls)}`)
    assert.ok(scrolls.every((x) => x.paneId === '%0' && x.lines > 0))
    const afterWheel = await page.evaluate(() => globalThis.__mockTermWrites)
    assert.ok(!afterWheel.slice(writesBeforeWheel).some((w) => /\x1b\[A|\x1bOA/.test(w.text)), 'no arrow keys sent for the wheel')
    assert.ok(await page.evaluate(() => document.activeElement?.classList.contains('xterm-helper-textarea')), 'keys go to the TUI')
    await page.keyboard.type('x')
    await page.waitForFunction(() => (globalThis.__mockTmuxScroll || []).at(-1)?.lines === 0)
    await page.waitForFunction(() => (globalThis.__mockTermWrites || []).some((w) => w.text === 'x'))
    //     c) Reopening the host goes back into the same pane's TUI.
    assert.equal(JSON.parse(await page.evaluate(() => globalThis.__omnimeaAgentStore.getItem('omnimea.hostView.v1')))[Object.keys(JSON.parse(await page.evaluate(() => globalThis.__omnimeaAgentStore.getItem('omnimea.hostView.v1'))))[0]].view, 'cli')
    //     d) The connection drops in the TUI: the reconnect goes back into the pane by itself.
    await page.evaluate(() => (globalThis.__mockTermWrites = []))
    await page.evaluate(() => globalThis.__mockDrop())
    //        The agent's last screen stays meanwhile, the reconnection shown over it.
    await page.locator('.term-frame:not(.hidden) .held-bar').waitFor()
    assert.match(await rows(), /TMUX-SCREEN claude-dev/, 'the TUI is kept while the connection is down')
    await page.waitForFunction(() => (globalThis.__mockTermWrites || []).some((w) => w.text.startsWith("tmux -T RGB,hyperlinks attach-session -t 'claude-dev'")))
    await page.locator('.term-frame:not(.hidden) .held-bar').waitFor({ state: 'detached' })
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    //     e) The chat (beta) by its button; the connection drops there and stays down; CLI still
    //        works, and once the network is back the CLI goes into the agent's TUI.
    await page.locator('header .agent-toggle').click()
    await page.locator('.agent-shell').waitFor()
    await page.locator('header .agent-toggle[aria-pressed="true"]').waitFor()
    await page.evaluate(() => {
      globalThis.__mockOffline = true
      globalThis.__mockTermWrites = []
      globalThis.__mockDrop()
    })
    await page.locator('.banner.offline').waitFor()
    //        The banner says why (before, only «no connection»: the reason went to the hidden terminal).
    await page.locator('.banner.offline .why', { hasText: 'Network is unreachable' }).waitFor({ timeout: 10000 })
    //        On a phone the text keeps its width: the buttons wrap below it, none runs off screen.
    {
      const was = page.viewportSize()
      await page.setViewportSize({ width: 393, height: 850 })
      await page.waitForTimeout(150)
      const text = await page.locator('.banner.offline > .grow').boundingBox()
      const btns = await page.locator('.banner.offline > .btn').evaluateAll((bs) => bs.map((b) => b.getBoundingClientRect().right))
      if (process.env.BANNER_SHOT) await page.locator('.banner.offline').screenshot({ path: process.env.BANNER_SHOT })
      assert.ok(text.width > 250, `banner text is not squeezed on a phone: ${text.width}`)
      assert.ok(btns.every((r) => r <= 393), `banner buttons stay on screen: ${btns}`)
      await page.setViewportSize(was)
    }
    //        …and its connection log has each step.
    await page.locator('.banner.offline button', { hasText: 'Журнал' }).click()
    const connLog = page.locator('dialog', { hasText: 'Журнал соединения' })
    await connLog.locator('li.bad', { hasText: 'Не удалось: Network is unreachable' }).first().waitFor()
    assert.ok(await connLog.locator('li', { hasText: 'Поиск адреса' }).count() > 0)
    await page.keyboard.press('Escape')
    await connLog.waitFor({ state: 'detached' })
    await page.locator('header .agent-toggle').click()
    await page.locator('.agent-shell').waitFor({ state: 'detached' })
    assert.equal(await page.locator('.term-frame:not(.hidden)').count(), 1, 'the CLI while the connection is down')
    await page.locator('.term-frame:not(.hidden) .held-bar', { hasText: 'Network is unreachable' }).waitFor({ timeout: 10000 })
    await page.evaluate(() => (globalThis.__mockOffline = false))
    await page.waitForFunction(() => (globalThis.__mockTermWrites || []).some((w) => w.text.startsWith("tmux -T RGB,hyperlinks attach-session -t 'claude-dev'")), null, { timeout: 20000 })
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    assert.ok(!/Связь потеряна[\s\S]*TMUX-SCREEN[\s\S]*Связь потеряна/.test(await rows()), 'one clean screen')
    //     f) The connection drops and comes back while the chat is shown: the CLI behind it is back in
    //        the pane by itself, the CLI button shows the agent's TUI.
    await page.locator('header .agent-toggle').click()
    await page.locator('.agent-shell').waitFor()
    await page.evaluate(() => {
      globalThis.__mockTermWrites = []
      globalThis.__mockDrop()
    })
    await page.waitForFunction(() => (globalThis.__mockTermWrites || []).some((w) => w.text.startsWith("tmux -T RGB,hyperlinks attach-session -t 'claude-dev'")), null, { timeout: 20000 })
    await page.locator('header .agent-toggle').click()
    await page.locator('.agent-shell').waitFor({ state: 'detached' })
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))

    //     g) Phone: an up/down swipe in the agent's TUI scrolls tmux's history (no ↑/↓ to the agent).
    const tCtx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, locale: 'ru-RU' })
    const tPage = await tCtx.newPage()
    tPage.on('pageerror', (e) => errors.push(e.message))
    await tPage.goto(base + '#/hosts')
    await tPage.addStyleTag({ content: '.mockbar { display: none !important }' })
    await tPage.locator('.host').filter({ hasText: 'nas' }).first().click()
    //        A phone's ⋯ is a sheet from the bottom: big rows, the session named on top, Back closes it.
    await tPage.locator('.tmux-card', { has: tPage.locator('.sess-name', { hasText: 'claude-dev' }) }).locator('.card-more').click()
    const sheet = tPage.locator('.menu.sheet')
    await sheet.waitFor()
    assert.match(await sheet.locator('.head').innerText(), /project · Claude Code[\s\S]*tmux «claude-dev»/)
    const rowH = await sheet.getByRole('menuitem', { name: 'Переименовать' }).evaluate((el) => el.getBoundingClientRect().height)
    assert.ok(rowH >= 44, `sheet rows are finger-sized (${rowH}px)`)
    const sb = await sheet.boundingBox()
    assert.ok(Math.abs(sb.y + sb.height - 844) < 2, 'the sheet sits on the bottom edge')
    assert.equal(await tPage.evaluate(() => window.__omnimeaBack()), 'handled')
    await sheet.waitFor({ state: 'detached' })
    await tPage.locator('.tmux-card .tmux-card-main', { hasText: 'Claude Code' }).first().click()
    await tPage.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    const box = await tPage.locator('.term-frame:not(.hidden) .xterm-screen').boundingBox()
    const cdp = await tCtx.newCDPSession(tPage)
    const x0 = box.x + box.width / 2
    const touch = (type, y) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x: x0, y }] })
    await tPage.evaluate(() => ((globalThis.__mockTmuxScroll = []), (globalThis.__mockTermWrites = [])))
    await touch('touchStart', box.y + 100)
    for (let y = box.y + 110; y <= box.y + 300; y += 10) await touch('touchMove', y)
    await touch('touchEnd')
    await tPage.waitForFunction(() => (globalThis.__mockTmuxScroll || []).some((x) => x.paneId === '%0' && x.lines > 0))
    const swiped = await tPage.evaluate(() => globalThis.__mockTermWrites)
    assert.ok(!swiped.some((w) => /\x1b\[[AB]|\x1bO[AB]/.test(w.text)), 'a swipe sends no arrow keys')
    await tCtx.close()

    // 21. Phase 3.2: a gone quota. The Inbox card of an agent in Error says when the limit resets
    //     and how to switch account; the chat says it too and puts `/login` into the draft.
    await page.evaluate(() => {
      globalThis.__mockSpawnedPanes = [
        ...(globalThis.__mockSpawnedPanes || []),
        {
          session_id: '$9', session_name: 'oc-free', window_index: 0, window_name: 'opencode',
          pane_id: '%90', pane_index: 0, pane_pid: 9001, pane_title: 'opencode', current_command: 'opencode',
          cwd: '/home/alice/project', width: 200, height: 50, active: true, attached: false, agent: 'opencode',
          agent_label: 'OpenCode', agent_command: 'opencode', state: 'error', state_source: 'manifest',
          state_reason: 'Free usage exceeded, subscribe to Go [retrying in 13h 11m attempt #1',
          preview: 'Free usage exceeded',
        },
      ]
    })
    await page.goto(base + '#/inbox')
    await page.getByRole('button', { name: 'Обновить всех' }).click()
    const ocCard = page.locator('.inbox-card', { hasText: 'oc-free' }).first()
    await ocCard.locator('.ic-quota', { hasText: '13h 11m' }).waitFor()
    assert.match(await ocCard.locator('.ic-quota').innerText(), /opencode auth login/)
    await page.evaluate(() => {
      globalThis.__mockPaneContent = { '*': "⏺ Working on it\n⎿  You've hit your limit · resets 3pm (Europe/Moscow)\n\n❯ \n" }
    })
    await page.goto(base + '#/hosts')
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.tmux-card .tmux-card-main', { hasText: 'Claude Code' }).first().click()
    await page.locator('header .agent-toggle').click()
    const qb = page.locator('.quota-banner')
    await qb.waitFor()
    assert.match(await qb.innerText(), /3pm \(Europe\/Moscow\)[\s\S]*\/login/)
    await qb.getByRole('button', { name: 'В черновик' }).click()
    assert.equal(await page.locator('.composer-input').inputValue(), '/login')
    await page.evaluate(() => (globalThis.__mockPaneContent = {}))

    // 22. Sessions, 2026-12-11: a second connection to a host already open, tabs of a host grouped
    //     under its name, the session's own name first, ACP as the richer way into a tmux agent.
    await page.evaluate(() => {
      globalThis.__omnimeaAgentStore?.removeItem('omnimea.hostView.v1')
      localStorage.setItem('omnimea.test.noParser', '1')
      localStorage.removeItem('omnimea.parserChat')
    })
    await page.goto(base + '#/hosts')
    await page.reload()
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.tmux-card .tmux-card-main', { hasText: 'claude-dev' }).first().click()
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    const firstTab = page.locator('.tabs .tab').filter({ hasText: 'claude-dev' })
    assert.equal(await firstTab.locator('.tab-lbl').innerText(), 'claude-dev', 'the tab is called after its session')
    assert.doesNotMatch(await page.locator('.session header').first().innerText(), /claude-dev|nas/, 'the header does not repeat the tab')
    //     a) The host's group "+" opens its new-connection menu (2026-12-12): no tab until something
    //        is chosen there; the shell is first, the agents under it, a line each.
    const group = page.locator('.tabs .tab-group', { has: page.locator('.grp-host', { hasText: 'nas' }) })
    assert.match(await group.locator('.grp-add').innerText(), /соединение/, 'the "+" says what it adds')
    await group.locator('.grp-add').click()
    await page.locator('.tmux-screen').waitFor()
    assert.equal((await page.locator('.tmux-screen h3').innerText()).trim(), 'nas', 'the host and no hints')
    assert.equal(await page.locator('.tmux-screen .open-conns').count(), 0)
    assert.equal(await group.locator('.grp-tabs .tab').count(), 1, 'no tab for the menu')
    assert.match(await group.locator('.grp-add').getAttribute('class'), /\bon\b/, 'the host block shows its menu is in front')
    await page.locator('.tmux-grid.compact .tmux-card').first().waitFor()
    const order = await page.locator('.tmux-screen').evaluate((el) => {
      const std = el.querySelector('.std-cli-card')
      const agents = el.querySelector('.tmux-grid.compact')
      return std && agents ? std.compareDocumentPosition(agents) & Node.DOCUMENT_POSITION_FOLLOWING : 0
    })
    assert.ok(order, 'the terminal first, the agents below it')
    //        A card: the folder on top, the state in words, then agent · tmux session.
    const devCard = page.locator('.tmux-card', { has: page.locator('.sess-name', { hasText: 'claude-dev' }) }).first()
    assert.equal(await devCard.locator('.card-title').innerText(), 'project')
    assert.match((await devCard.locator('.tmux-card-sub').textContent()).replace(/\s+/g, ' '), /Claude Code ?· tmux «claude-dev»/)
    assert.match(await page.locator('.tmux-screen .tmux-st').first().innerText(), /\S/, 'the state is a word, not a dot')
    //        Cancelled: the menu goes, no tab was made; chosen: the tab appears.
    await page.getByRole('button', { name: 'Отмена (вкладка не создаётся)' }).click()
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    assert.equal(await group.locator('.grp-tabs .tab').count(), 1)
    await group.locator('.grp-host').click()
    await page.locator('.tmux-screen').waitFor()
    //        Without the parsed chat a tmux session opens in its TUI only.
    assert.equal(await page.locator('.tmux-screen .chat-beta-btn').count(), 0, 'no parsed chat on the session cards')
    await page.locator('.std-cli-card button').click()
    await page.waitForFunction(() => document.querySelectorAll('.tabs .tab-group .grp-tabs .tab').length === 2)
    assert.equal(await page.locator('.tabs .grp-host', { hasText: 'nas' }).count(), 1, 'the host is named once, over all its tabs')
    const tabA = group.locator('.grp-tabs .tab').nth(0)
    const tabB = group.locator('.grp-tabs .tab').nth(1)
    assert.match(await tabB.locator('.tab-lbl').innerText(), /Терминал/)
    //     Switching tabs: each keeps its own place (tab B, the shell, is not tab A's session).
    for (let i = 0; i < 2; i++) {
      await tabA.locator('.open').click()
      await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
      assert.equal(await page.locator('header .agent-toggle').count(), 0, 'no chat toggle in the TUI')
      await page.locator('header .pane-usage .rings-btn').waitFor()
      await tabB.locator('.open').click()
      await page.waitForFunction(() => !/TMUX-SCREEN/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? '-'))
      assert.doesNotMatch(await page.locator('.session header').first().innerText(), /claude-dev/, 'tab B is not on tab A\'s session')
    }
    //        «Терминал» chosen while the host's sessions are still being listed:
    //        the new tab stays a plain shell. Before, the list coming back put it into the first tmux
    //        session, the one tab A shows, and both tabs mirrored it.
    await page.evaluate(() => {
      globalThis.__mockTmuxListDelay = 900
      globalThis.__mockTermWrites = []
    })
    await group.locator('.grp-add').click()
    await page.locator('.tmux-screen:visible .new-agent-btn:enabled').waitFor()
    await page.locator('.std-cli-card button').click()
    await page.waitForFunction(() => document.querySelectorAll('.tabs .tab-group .grp-tabs .tab').length === 3)
    await page.waitForTimeout(1800)
    const tabC = group.locator('.grp-tabs .tab').nth(2)
    const writesC = await page.evaluate(() => globalThis.__mockTermWrites)
    assert.ok(!writesC.some((w) => /^(tmux (-T \S+ )?attach|hc attach)/.test(w.text)), `a new terminal goes into no session: ${JSON.stringify(writesC.map((w) => w.text))}`)
    assert.doesNotMatch(await page.evaluate(() => document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''), /TMUX-SCREEN/)
    //        A session another tab shows is marked «вкладка»; its card goes to that tab, not into a
    //        second copy here.
    await page.evaluate(() => (globalThis.__mockTmuxListDelay = 0))
    await page.locator('header .sessions-btn').click()
    const shownCard = page.locator('.tmux-screen:visible .tmux-card', { has: page.locator('.sess-name', { hasText: 'claude-dev' }) }).first()
    await shownCard.locator('.in-tab').waitFor()
    await page.evaluate(() => (globalThis.__mockTermWrites = []))
    await shownCard.locator('.tmux-card-main').click()
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    assert.match(await tabA.getAttribute('class'), /\bactive\b/, 'tab A, which shows it')
    assert.ok(!(await page.evaluate(() => globalThis.__mockTermWrites)).some((w) => /^tmux (-T \S+ )?attach/.test(w.text)), 'not attached a second time')
    await tabC.click({ button: 'middle' })
    await page.waitForFunction(() => document.querySelectorAll('.tabs .tab-group .grp-tabs .tab').length === 2)
    await tabB.locator('.open').click()
    //     b) One list of sessions: tmux sessions by name, ACP next to them; ⚡ ACP opens the agent over ACP.
    await page.locator('header .sessions-btn').click()
    const agyCard = page.locator('.tmux-card', { has: page.locator('.sess-name', { hasText: 'agy-ops' }) }).first()
    await agyCard.locator('.card-more').click()
    await page.getByRole('menuitem', { name: /Открыть как чат \(ACP\)/ }).click()
    await page.locator('.tabs .tab.acp-tab.active .tab-sub', { hasText: 'ACP' }).waitFor()
    //        An ACP session gets its 5h/weekly limits from the host too (Claude: Anthropic's own usage API).
    await page.locator('header .rings-btn').click()
    await page.locator('.rings-pop', { hasText: '73%' }).waitFor()
    await page.keyboard.press('Escape')
    //        (2026-12-22) Its own answer (ACP `quota/status`) first; the last known limits stay, with
    //        their age, when nothing answers, and a window past its reset is whole again.
    const limitsUsage = (h5, week, age, reset) => ({
      model: null, context_pct: null, context_detail: null, limit_5h_pct: h5, limit_5h_detail: `${h5}%`, limit_weekly_pct: week,
      limit_weekly_detail: `${week}%`, limit_5h_resets_at: Math.floor(Date.now() / 1000) + reset, limit_weekly_resets_at: null, limits_age: age,
    })
    await page.evaluate((u) => (globalThis.__mockAcpQuota = u), limitsUsage(41, 87, 0, 7190))
    await page.locator('header .rings-btn').click()
    await page.locator('.rings-pop .refresh-mini').click()
    await page.locator('.rings-pop', { hasText: '41% · ↻ 2h 0m' }).waitFor()
    assert.equal(await page.locator('.rings-pop .age').count(), 0, 'fresh limits have no age')
    await page.keyboard.press('Escape')
    await page.evaluate(() => {
      const s = globalThis.__omnimeaAgentStore
      const u = JSON.parse(s.getItem('omnimea.agentUsage.v1'))
      for (const k of Object.values(u.limits)) k.at -= 40 * 60_000
      s.setItem('omnimea.agentUsage.v1', JSON.stringify(u))
      globalThis.__mockAcpQuota = undefined
      globalThis.__mockProbeFail = true
    })
    await tabB.locator('.open').click()
    await page.locator('.tabs .tab.acp-tab').last().locator('.open').click()
    await page.locator('header .rings-btn').click()
    await page.locator('.rings-pop .age', { hasText: '40 мин' }).waitFor()
    await page.locator('.rings-pop', { hasText: '41%' }).waitFor()
    if (process.env.SHOT) await page.locator('.rings-pop').screenshot({ path: process.env.SHOT + '/limits.png' })
    await page.keyboard.press('Escape')
    await page.evaluate(() => delete globalThis.__mockProbeFail)
    //        «nas ▾» over the tabs: the host's sessions, ACP next to the tmux ones.
    await page.locator('.tabs .grp-host', { hasText: 'nas' }).click()
    await page.locator('.tmux-screen .acp-card').first().waitFor()
    await page.locator('.tmux-screen:visible .tmux-card .sess-name', { hasText: 'claude-dev' }).first().waitFor()
    const devCount = await page.locator('.tmux-screen:visible .tmux-card .sess-name', { hasText: 'claude-dev' }).count()
    assert.equal(devCount, 1, 'tmux sessions are listed by name')
    //     d) ACP for Claude: no Node.js on the host is said plainly, and the install command goes onto
    //        the host's prompt (not run) with one button.
    await tabB.locator('.open').click()
    await page.waitForTimeout(200)
    if (!(await page.locator('.tmux-screen').isVisible())) await page.locator('header .sessions-btn').click()
    await page.locator('.tmux-card', { has: page.locator('.sess-name', { hasText: 'claude-dev' }) }).locator('.card-more').click()
    await page.getByRole('menuitem', { name: 'Переименовать' }).waitFor()
    assert.equal(await page.getByRole('menuitem', { name: /Открыть как чат/ }).count(), 0, 'no ACP without an ACP server for the agent')
    await page.keyboard.press('Escape')
    await page.locator('.tmux-screen .new-agent-btn').click()
    const claudeInstall = page.locator('.acp-agent-item', { hasText: 'Claude Code' }).locator('.acp-install')
    await claudeInstall.waitFor()
    assert.match(await claudeInstall.innerText(), /Node\.js 22\+/)
    const claudeCmd = await claudeInstall.locator('code').innerText()
    assert.match(claudeCmd, /nodejs\.org\/dist\/latest-v24\.x/, 'Node 24 from nodejs.org, not Ubuntu\'s 18')
    assert.match(claudeCmd, /sha256sum -c/, 'its checksum checked')
    assert.match(claudeCmd, /npm i -g --prefix ~\/\.local @agentclientprotocol\/claude-agent-acp$/)
    assert.doesNotMatch(claudeCmd, /sudo|apt/)
    assert.equal(await page.locator('.acp-agent-item', { hasText: 'Gemini' }).count(), 0, 'Gemini CLI is gone')
    await page.locator('.acp-agent-item', { hasText: 'Qwen Code' }).locator('.acp-agent-row:not([disabled])').waitFor()
    await claudeInstall.locator('.acp-install-btn').click()
    await page.waitForFunction(() => /\$ A=\$\(uname -m\)/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    //     f) The side menu (the reviewer's variant, 2026-12-13): Hosts and Agents are unfolded at first
    //        (their latest five); the name goes to the screen, the arrow folds the list; a host's
    //        connections are under it, each with its state in words and a red × that closes it.
    const side = page.locator('nav.sidebar')
    const hostsFold = side.getByRole('button', { name: /: Хосты$/ })
    assert.equal(await hostsFold.getAttribute('aria-expanded'), 'true', 'unfolded until folded')
    await hostsFold.click()
    assert.equal(await side.locator('.host-row').count(), 0, 'the arrow folds')
    await hostsFold.click()
    assert.equal(await hostsFold.getAttribute('aria-expanded'), 'true')
    const screenBefore = await page.evaluate(() => location.hash)
    await side.getByRole('button', { name: /^Хосты/ }).click()
    await page.waitForFunction(() => location.hash.startsWith('#/hosts'))
    assert.ok(!screenBefore.startsWith('#/hosts'), 'the name went to the screen')
    const hostRows = side.locator('.host-row')
    assert.ok((await hostRows.count()) <= 5, 'five hosts at first')
    assert.match(await hostRows.first().innerText(), /nas/, 'the open host first')
    await side.getByRole('button', { name: /^Ещё \d+/ }).first().click()
    assert.ok((await hostRows.count()) > 5, 'all of them on "more"')
    const conns = side.locator('.conn-row')
    // Its shell only: the TUI and the ACP chat are agents, under «Агенты» (not twice).
    await page.waitForFunction(() => document.querySelectorAll('nav.sidebar .conn-row').length === 1)
    assert.match(await conns.first().innerText(), /Терминал/)
    const agentsFold = side.getByRole('button', { name: /: Агенты$/ })
    if ((await agentsFold.getAttribute('aria-expanded')) !== 'true') await agentsFold.click()
    const devRow = side.locator('.agent-row', { hasText: 'project · Claude Code' }).first()
    await devRow.waitFor()
    assert.match(await devRow.locator('.sub-st').innerText(), /^(ждёт ответа|работает|готово|свободен|ошибка) · nas$/, 'the state in words, then the host')
    const agentRows = await side.locator('.agent-row').allInnerTexts()
    assert.ok(agentRows.some((r) => /Claude Code/.test(r)) && agentRows.some((r) => /· ACP/.test(r)), 'the TUI and the ACP chat are under Агенты')
    //        A host's right click: its connections, each closable.
    await side.locator('.host-row', { hasText: 'nas' }).first().click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Закрыть: claude-dev' }).waitFor()
    await page.getByRole('menuitem', { name: /Закрыть соединения \(3\)/ }).waitFor()
    await page.keyboard.press('Escape')
    //        The red × on an ACP agent closes its chat.
    await side.locator('.agent-row:has(.x-btn)').first().locator('.x-btn').click()
    await page.waitForFunction(() => document.querySelectorAll('nav.sidebar .agent-row .x-btn').length === 0)
    assert.equal(await conns.count(), 1)
    assert.equal(await page.locator('.tabs .tab.acp-tab').count(), 0, 'the ACP tab closed')
    //        A tab's right click closes that connection (and nothing in the panes menu does).
    await tabA.locator('.open').click()
    await page.getByRole('button', { name: 'Панели', exact: true }).click()
    assert.equal(await page.getByRole('menuitem', { name: 'Закрыть соединение' }).count(), 0, 'not in the panes menu')
    await page.keyboard.press('Escape')
    await tabB.click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Новое соединение' }).waitFor()
    await page.getByRole('menuitem', { name: 'Закрыть соединение' }).click()
    await page.waitForFunction(() => document.querySelectorAll('.tabs .grp-tabs .tab').length === 1)
    //     g) Agents' notices in the side menu: one click to the agent.
    const notice = side.locator('.notice', { hasText: 'claude-dev' }).first()
    await notice.waitFor()
    assert.match(await notice.innerText(), /ждёт ответа · nas/)
    await page.goto(base + '#/settings')
    await notice.locator('.notice-main').click()
    await page.waitForFunction(() => location.hash.startsWith('#/session'))
    await page.waitForFunction(() => /TMUX-SCREEN claude-dev/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    assert.equal(await side.locator('.notice', { hasText: 'claude-dev' }).count(), 0, 'an opened notice goes')
    //     c, e) Hosts: the host's menu offers a connection and closing every one; a click on a host is
    //        its menu (a tab once the shell is chosen); the session header closes one.
    await page.goto(base + '#/hosts')
    await page.locator('.host').filter({ hasText: 'nas' }).first().click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Подключиться' }).waitFor()
    await page.getByRole('menuitem', { name: 'Закрыть: claude-dev' }).click()
    await page.waitForFunction(() => !document.querySelector('.tabs .grp-host'))
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    await page.locator('.std-cli-card button').click()
    await page.locator('.tabs .grp-host', { hasText: 'nas' }).waitFor()
    await page.locator('.session header .disconnect').click()
    await page.waitForFunction(() => !document.querySelector('.tabs .grp-host'))

    // 22b. A session's ⋯ menu renames its tmux session and ends it, asked first; a phone gets it as a sheet.
    await page.locator('.host').filter({ hasText: 'nas' }).first().click()
    const codexCard = () => page.locator('.tmux-screen .tmux-card', { has: page.locator('.sess-name', { hasText: /^codex-/ }) })
    await codexCard().locator('.card-more').click()
    await page.getByRole('menuitem', { name: 'Переименовать' }).click()
    await page.locator('.dialog input').fill('codex-renamed')
    await page.locator('.dialog button[type=submit]').click()
    await page.locator('.tmux-screen .sess-name', { hasText: 'codex-renamed' }).waitFor()
    await codexCard().locator('.card-more').click()
    await page.getByRole('menuitem', { name: 'Завершить сессию' }).click()
    assert.match(await page.locator('.dialog').innerText(), /Завершить сессию «codex-renamed»\?/)
    await page.locator('.dialog button', { hasText: 'Отмена' }).click()
    assert.equal(await codexCard().count(), 1, 'cancelled: the session stays')
    await codexCard().locator('.card-more').click()
    await page.getByRole('menuitem', { name: 'Завершить сессию' }).click()
    await page.locator('.dialog button[type=submit]').click()
    await page.waitForFunction(() => ![...document.querySelectorAll('.tmux-screen .sess-name')].some((e) => /codex-/.test(e.textContent)))
    //      A herdr terminal (2026-12-14: both were greyed out): no renaming in herdr, ending works.
    await page.locator('.tmux-screen .sess-toggle', { hasText: 'tmux' }).first().click()
    const hcShell = page.locator('.tmux-screen .tmux-card', { has: page.locator('.sess-name', { hasText: 'warehouse-1' }) })
    await hcShell.locator('.card-more').click()
    assert.ok(await page.getByRole('menuitem', { name: /Переименовать/ }).isDisabled(), 'herdr cannot rename')
    await page.getByRole('menuitem', { name: /Завершить сессию/ }).click()
    await page.locator('.dialog button[type=submit]').click()
    await hcShell.waitFor({ state: 'detached' })
    //      Whether the host is still being listed, or when it was.
    await page.locator('.tmux-screen .refresh-state', { hasText: /обновлено в \d/ }).waitFor()
    await page.locator('.std-cli-card button').click()
    await page.locator('.session header .disconnect').click()
    await page.waitForFunction(() => !document.querySelector('.tabs .grp-host'))

    // 23. Review 03: agent chats are the vault's encrypted data on this device. Locking writes them
    //     and drops them from memory, nothing in localStorage; opening the vault brings them back.
    //     Entries of older versions in localStorage move in for this vault's hosts only.
    await page.evaluate(() => {
      localStorage.setItem('omnimea.agentDrafts.v1', JSON.stringify({ 'nas::old::%1': 'legacy draft', 'other-vault-host::x': 'not mine' }))
    })
    await page.goto(base + '#/hosts')
    await page.reload()
    await page.waitForFunction(() => globalThis.__omnimeaAgentStore?.getItem('omnimea.agentDrafts.v1')?.includes('legacy draft'))
    assert.deepEqual(JSON.parse(await page.evaluate(() => localStorage.getItem('omnimea.agentDrafts.v1'))), { 'other-vault-host::x': 'not mine' })
    await page.evaluate(() => {
      const all = JSON.parse(globalThis.__omnimeaAgentStore.getItem('omnimea.agentDrafts.v1'))
      globalThis.__omnimeaAgentStore.setItem('omnimea.agentDrafts.v1', JSON.stringify({ ...all, 'nas::acp::s1': 'secret draft' }))
    })
    await page.getByRole('button', { name: 'Заблокировать' }).click()
    await page.getByLabel('Мастер-пароль').waitFor()
    assert.equal(await page.evaluate(() => globalThis.__omnimeaAgentStore.getItem('omnimea.agentDrafts.v1')), null, 'nothing in memory once locked')
    const leaked = await page.evaluate(() => Object.keys(localStorage).filter((k) => /secret draft|legacy draft/.test(localStorage.getItem(k) ?? '')))
    assert.deepEqual(leaked, [], 'no chat text in localStorage')
    assert.match(await page.evaluate(() => globalThis.__mockAgentData?.['omnimea.agentDrafts.v1'] ?? ''), /secret draft/, 'written before locking')
    await page.getByLabel('Мастер-пароль').fill('correct horse battery staple')
    await page.getByRole('button', { name: 'Открыть', exact: true }).click()
    await page.waitForFunction(() => globalThis.__omnimeaAgentStore.getItem('omnimea.agentDrafts.v1')?.includes('secret draft'))
    //     "Don't keep": the file goes, memory only until locking.
    await page.goto(base + '#/settings')
    await page.getByRole('radio', { name: 'Не хранить' }).click()
    await page.waitForFunction(() => Object.keys(globalThis.__mockAgentData ?? {}).length === 0)
    await page.getByRole('radio', { name: '2 недели' }).click()
    await page.waitForFunction(() => Object.keys(globalThis.__mockAgentData ?? {}).length > 0)

    assert.deepEqual(errors, [])
    console.log('agent-ui-test: ok')
  } catch (e) {
    console.error('agent-ui-test FAILED:', e.message, (e.stack || '').split('\n').filter((l) => l.includes('agent-ui-test.cjs')).join(' | '))
    await page?.screenshot({ path: 'node_modules/.cache/agent-ui-test-failure.png' }).catch(() => {})
    process.exitCode = 1
  } finally {
    await browser?.close()
    server.kill()
  }
})()
