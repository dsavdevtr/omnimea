// What an ACP agent offers beside a plain chat (2026-12-23): copies of a chat, the archive's rename
// and delete, the goal and background tasks, pictures inside a message, more folders and launch
// flags, the remembered permission mode. And two finds on a tablet: a long question
// whose button was off the screen, a terminal that a finger did not scroll.
const { chromium } = require('playwright-core')
const { spawn } = require('node:child_process')
const assert = require('node:assert/strict')

const port = 4184
const base = `http://127.0.0.1:${port}/`
const server = spawn(process.execPath, ['node_modules/vite/bin/vite.js', 'preview', '--host', '127.0.0.1', '--port', String(port), '--strictPort', '--bypass-lock'], { stdio: 'ignore' })
const shot = (page, name) => (process.env.SHOT ? page.screenshot({ path: `${process.env.SHOT}/${name}.png` }) : undefined)

async function waitForServer() {
  for (let i = 0; i < 300; i++) {
    try {
      if ((await fetch(base)).ok) return
    } catch {}
    await new Promise((r) => setTimeout(r, 100))
  }
  throw new Error('vite preview did not start')
}
async function headerMenu(page, name) {
  await page.locator('header .more-btn').click()
  await page.getByRole('menuitem', { name }).click()
}

;(async () => {
  let browser, page
  const errors = []
  try {
    await waitForServer()
    browser = await chromium.launch({ channel: process.env.UI_TEST_CHANNEL || undefined })
    /** A touch screen of this size, on the host's sessions. */
    const open = async (width, height, isMobile, userAgent) => {
      const ctx = await browser.newContext({ viewport: { width, height }, hasTouch: true, isMobile, userAgent, locale: 'ru-RU' })
      const p = await ctx.newPage()
      p.on('pageerror', (e) => errors.push(e.message))
      await p.addInitScript(() => {
        globalThis.__mockAcpAvailable = ['codex']
        addEventListener('DOMContentLoaded', () => {
          const s = document.createElement('style')
          s.textContent = '.mockbar { display: none !important }'
          document.head.append(s)
        })
      })
      await p.goto(base + '#/hosts')
      await p.locator('.host').filter({ hasText: 'nas' }).first().click()
      await p.locator('.tmux-screen').waitFor()
      return p
    }
    const emit = (ev) => page.evaluate((ev) => globalThis.__mockAcpHandlers.get(globalThis.__mockAcpSeq)({ acp_id: globalThis.__mockAcpSeq, ...ev }), ev)
    const opens = () => page.evaluate(() => globalThis.__mockAcpOpens)
    const picker = async () => {
      if (!(await page.locator('.tmux-screen').count())) await page.evaluate(() => window.__omnimeaBack())
      await page.locator('.tmux-screen').waitFor()
    }
    const launcher = async (agent) => {
      await picker()
      await page.locator('.new-agent-btn').click()
      await page.locator('.acp-dialog').waitFor()
      await page.locator('.acp-agent-row', { hasText: agent }).click()
    }
    const launch = async () => {
      const n = (await opens())?.length ?? 0
      await page.locator('.acp-dialog .spawn-foot .btn.accent').click()
      await page.locator('.acp-dialog').waitFor({ state: 'detached' })
      await page.waitForFunction((n) => (globalThis.__mockAcpOpens?.length ?? 0) > n, n)
      await page.locator('.opts-chip').waitFor()
    }
    const say = async (text) => {
      await page.locator('.composer-input').fill(text)
      await page.locator('.send-btn').click()
      await page.locator('.msg.agent', { hasText: text }).waitFor()
      await page.locator('.thinking-card').waitFor({ state: 'detached' })
    }

    page = await open(1180, 760, true)

    // 1. Launching: another folder, the sandbox, and no questions only after a warning.
    await launcher('Antigravity CLI')
    await page.locator('.acp-dialog input.mono').first().fill('/home/alice/project')
    await page.locator('.add-dir').click()
    const folders = page.getByRole('dialog', { name: 'Выбор папки' })
    await folders.waitFor()
    await folders.getByRole('button', { name: 'Выбрать эту папку' }).click()
    await folders.waitFor({ state: 'detached' })
    // The chat's own folder is not one more.
    assert.equal(await page.locator('.more-dir').count(), 0)
    await page.locator('.add-dir').click()
    await folders.getByRole('button', { name: 'На уровень выше' }).click()
    await page.waitForTimeout(150)
    await folders.getByRole('button', { name: 'Выбрать эту папку' }).click()
    await page.locator('.more-dir').waitFor()
    const more = (await page.locator('.more-dir .mono').innerText()).trim()
    await page.getByLabel('Песочница').check()
    const skip = page.getByLabel('Полный доступ')
    await skip.click()
    await page.getByRole('button', { name: 'Отмена' }).last().click()
    assert.equal(await skip.isChecked(), false, 'refused at the warning')
    await shot(page, 'launch')
    await launch()
    const first = (await opens()).at(-1)
    assert.deepEqual([first.dirs, first.sandbox, first.skip_permissions, first.cwd], [[more], true, false, '/home/alice/project'])
    await page.locator('.opts-chip').click()
    await page.locator('.opts-fact', { hasText: more }).waitFor()
    await page.locator('.opts-fact', { hasText: 'песочнице' }).waitFor()

    // 2. The mode chosen here is the next new chat's too; one that asks nothing is not.
    await page.locator('.opts-row', { hasText: 'Только план' }).click()
    await page.waitForFunction(() => document.querySelector('.opts-chip').innerText.trim() === 'Только план')
    // Antigravity takes full access only as it starts: started again on the same conversation.
    const chip = (text) => page.waitForFunction((text) => document.querySelector('.opts-chip')?.innerText.trim() === text, text)
    const tabsBefore = await page.locator('.tabs .acp-tab').count()
    // The host's own terminal, for the last part: a restart opens another nobody sees.
    await page.evaluate(() => (globalThis.__hostPrint = globalThis.__mockTermPrint))
    const was = await page.evaluate(() => globalThis.__mockAcpSeq)
    const full = page.locator('.opts-row', { hasText: 'Полный доступ' })
    await shot(page, 'agy-full-access')
    await full.click()
    await page.getByRole('button', { name: 'Отмена' }).last().click()
    assert.equal(await page.evaluate(() => globalThis.__mockAcpSeq), was, 'refused at the warning: the agent goes on')
    // Not in the middle of its answer.
    await page.evaluate((id) => globalThis.__mockAcpHandlers.get(id)({ type: 'permission_request', acp_id: id, request_id: 'p1', title: 'ls', description: 'ls', options: [{ option_id: 'n', name: 'Deny', kind: 'reject_once' }] }), was)
    await full.click()
    await page.getByRole('button', { name: 'Отключить', exact: true }).click()
    await page.getByText('Дождитесь конца ответа').first().waitFor()
    assert.equal(await page.evaluate(() => globalThis.__mockAcpSeq), was)
    await page.locator('.acp-perm-actions button', { hasText: 'Deny' }).click()
    await emit({ type: 'turn_done', stop_reason: 'end_turn' })
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    await page.locator('.composer-input').fill('недописанное')
    const reopenOptions = async () => {
      if (!(await page.locator('.opts-card').count())) await page.locator('.opts-chip').click()
      await full.waitFor()
    }
    await reopenOptions()
    await full.click()
    await page.getByRole('button', { name: 'Отключить', exact: true }).click()
    await page.locator('.opts-chip.risky').waitFor()
    await chip('Полный доступ')
    const again = (await opens()).at(-1)
    assert.deepEqual([again.resume, again.skip_permissions, again.sandbox, again.dirs], [`acp-sess-${was}`, true, true, [more]], 'the same chat, opened as it was')
    assert.ok((await page.evaluate(() => globalThis.__mockAcpClosed)).includes(was), 'the old agent is ended')
    assert.equal(await page.locator('.tabs .acp-tab').count(), tabsBefore)
    assert.equal(await page.locator('.composer-input').inputValue(), 'недописанное')
    // Held by another device: not a second agent on the conversation, and it is said.
    const now = await page.evaluate(() => globalThis.__mockAcpSeq)
    await page.evaluate(([id, was]) => (globalThis.__mockAcpRunning = [{ keep: `mock-keep-${id}`, agent: 'antigravity', label: 'Antigravity CLI', cwd: '/home/alice/project', session_id: `acp-sess-${was}`, here: false }]), [now, was])
    const started = (await opens()).length
    await reopenOptions()
    await page.locator('.opts-row', { hasText: 'Только план' }).click()
    await page.getByText('открыт ещё на одном устройстве').first().waitFor()
    assert.equal((await opens()).length, started, 'joined, not started')
    await page.evaluate(() => (globalThis.__mockAcpRunning = []))
    // And back: a mode that asks, by starting it without the flag.
    await page.locator('.composer-input').fill('')
    const last = await page.evaluate(() => globalThis.__mockAcpSeq)
    await page.evaluate((id) => globalThis.__mockAcpHandlers.get(id)({ type: 'features', acp_id: id, features: { version: '1.6.3', fork: true, image: true, title: true, dirs: [], sandbox: false, skip_permissions: true } }), last)
    await emit({ type: 'options', options: [{ id: 'mode', name: 'Mode', category: 'mode', current: 'default', values: ['default', 'accept-edits', 'plan'].map((id) => ({ id, label: id, description: '' })) }] })
    await chip('Полный доступ')
    await reopenOptions()
    await page.locator('.opts-row', { hasText: 'Только план' }).click()
    await chip('Только план')
    assert.equal((await opens()).at(-1).skip_permissions, false)
    assert.equal(await page.locator('.opts-chip.risky').count(), 0)
    await page.keyboard.press('Escape')
    await launcher('Antigravity CLI')
    await launch()
    await page.waitForFunction(() => document.querySelector('.opts-chip').innerText.trim() === 'Только план')
    assert.deepEqual((await opens()).at(-1).dirs, [], 'the folders are of the chat they were chosen for')

    // 3. The commands say whose they are.
    await page.locator('.composer-input').fill('/')
    assert.match(await page.locator('.slash-about').innerText(), /Antigravity CLI 1\.6\.3 · команд: 5/)
    await shot(page, 'slash-about')
    await page.locator('.composer-input').fill('')

    // 4. Back to a message: a new chat cut before it, its text in the composer; the old one stays.
    // The first message of a new chat is never behind the veil of a chat being laid out.
    await page.evaluate(() => {
      globalThis.__veiled = 0
      new MutationObserver(() => document.querySelector('.feed-veil') && globalThis.__veiled++).observe(document.body, { childList: true, subtree: true })
    })
    await say('one')
    assert.equal(await page.evaluate(() => globalThis.__veiled), 0)
    await say('two')
    assert.equal(await page.locator('.back-to').count(), 2)
    assert.equal(await page.locator('.fork-from').count(), 2)
    await shot(page, 'chat-acts')
    const source = await page.evaluate(() => `acp-sess-${globalThis.__mockAcpSeq}`)
    const tabs = await page.locator('.tabs .acp-tab').count()
    await page.locator('.back-to').nth(1).click()
    await page.locator('.msg.user', { hasText: `Copied from ${source}` }).waitFor()
    await page.locator('.msg.agent', { hasText: 'Up to before:2.' }).waitFor()
    assert.equal(await page.locator('.composer-input').inputValue(), 'two')
    assert.equal(await page.locator('.tabs .acp-tab').count(), tabs + 1)
    await page.locator('.banner', { hasText: 'Это копия чата' }).waitFor()
    // It has the source's mode.
    await page.waitForFunction(() => document.querySelector('.opts-chip').innerText.trim() === 'Только план')
    await shot(page, 'fork')
    await page.locator('.banner', { hasText: 'Это копия чата' }).getByRole('button').click()
    // A copy of the copy, from an answer; then a whole one from the ⋯ menu.
    await page.locator('.fork-from').click()
    await page.locator('.msg.agent', { hasText: 'Up to after:copy.' }).waitFor()
    assert.equal(await page.locator('.composer-input').inputValue(), '')
    await headerMenu(page, /^Продолжить в копии чата/)
    await page.locator('.msg.agent', { hasText: 'Up to the end.' }).waitFor()

    // 5. A new name for the open chat.
    await headerMenu(page, /^Переименовать чат/)
    await page.getByRole('dialog').getByRole('textbox').fill('Моё имя')
    await page.getByRole('dialog').getByRole('button', { name: 'Переименовать' }).click()
    await page.locator('.tabs .acp-tab.active', { hasText: 'Моё имя' }).waitFor()

    // 6. A picture goes inside the message as well as by its path.
    const png = await page.evaluate(async () => {
      const c = document.createElement('canvas')
      c.width = 3000
      c.height = 500
      c.getContext('2d').fillRect(0, 0, 3000, 500)
      const b = await new Promise((r) => c.toBlob(r, 'image/png'))
      return [...new Uint8Array(await b.arrayBuffer())]
    })
    await page.locator('input[type=file][accept="image/*,video/*"]').setInputFiles([
      { name: 'big.png', mimeType: 'image/png', buffer: Buffer.from(png) },
      { name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') },
    ])
    await page.waitForFunction(() => document.querySelectorAll('.att-chip').length === 2 && !document.querySelector('.att-progress'))
    await say('look at this')
    assert.deepEqual(await page.evaluate(() => globalThis.__mockAcpImages.at(-1)), [['image/jpeg', true]], 'made smaller; the text file is no picture')
    assert.match(await page.evaluate(() => globalThis.__mockAcpPrompts.at(-1)), /big\.png[\s\S]*notes\.txt/, 'the paths stay')
    await say('no picture')
    assert.deepEqual(await page.evaluate(() => globalThis.__mockAcpImages.at(-1)), [])

    // 7. A long question: all of it can be read, and the button is on the screen.
    const long = Array.from({ length: 40 }, (_, i) => `Строка ${i + 1}: длинное объяснение, что именно надо решить и почему это важно.`).join('\n')
    const options = Array.from({ length: 9 }, (_, i) => `Вариант ${i + 1}: подробное описание этого пути и его последствий для проекта.`)
    const ask = (n) => emit({ type: 'question', request_id: `long-${Date.now()}`, questions: Array.from({ length: n }, () => ({ question: long, options, is_multi_select: true })) })
    const reachable = async (what) => {
      const card = page.locator('.acp-question-card')
      await card.waitFor()
      const send = card.locator('.q-send')
      const box = await send.boundingBox()
      const h = page.viewportSize().height
      const input = await page.locator('.composer-box').boundingBox()
      assert.ok(box && box.y > 0 && box.y + box.height <= input.y, `${what}: the button is over the composer: ${JSON.stringify(box)}`)
      assert.ok(input.y + input.height <= h + 1, `${what}: the composer is on screen`)
      // A finger's swipe reads it to its end.
      const body = await card.locator('.acp-q-body').boundingBox()
      assert.ok(body.height > 60, `${what}: room to read: ${body.height}`)
      const cdp = await page.context().newCDPSession(page)
      const x = body.x + body.width / 2
      for (let round = 0; round < 60; round++) {
        const from = body.y + body.height - 12
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y: from }] })
        for (let y = from; y > body.y + 8; y -= Math.max(8, body.height / 6)) await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y }] })
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
        if (await card.locator('.acp-q-body').evaluate((el) => el.scrollTop + el.clientHeight >= el.scrollHeight - 2)) break
      }
      const last = await card.locator('.q-opt').last().boundingBox()
      assert.ok(last.y >= body.y - 1 && last.y + last.height <= box.y, `${what}: the last choice is reached by swiping`)
      if (!(await send.isEnabled())) await card.locator('.q-opt').last().tap()
      assert.equal(await send.isEnabled(), true)
      return send
    }
    await ask(1)
    await page.locator('.acp-question-card').waitFor()
    await shot(page, 'question-tablet')
    await reachable('tablet')
    // The keyboard is up: half the height is left.
    await page.setViewportSize({ width: 1180, height: 430 })
    await shot(page, 'question-tablet-keyboard')
    assert.ok(await page.locator('.acp-q-top strong').evaluate((el) => {
      const r = el.getBoundingClientRect()
      return el.contains(document.elementFromPoint(r.right - 4, r.top + r.height / 2))
    }), 'the chat does not show over the question')
    await reachable('tablet, keyboard')
    await page.setViewportSize({ width: 390, height: 780 })
    await shot(page, 'question-phone')
    const send = await reachable('phone')
    await send.tap()
    await page.locator('.acp-question-card').waitFor({ state: 'detached' })
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    await ask(3)
    await (await reachable('three questions')).tap()
    await page.locator('.acp-question-card').waitFor({ state: 'detached' })
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    // A permission for a page-long command: its buttons too.
    await emit({ type: 'permission_request', request_id: 'p-long', title: 'Run a script', description: long + long, options: [{ option_id: 'y', name: 'Allow once', kind: 'allow_once' }, { option_id: 'n', name: 'Deny', kind: 'reject_once' }] })
    const deny = page.locator('.acp-perm-actions button', { hasText: 'Deny' })
    const denyBox = await deny.boundingBox()
    assert.ok(denyBox.y + denyBox.height <= (await page.locator('.composer-box').boundingBox()).y, 'the answer is on screen')
    await shot(page, 'permission-phone')
    await deny.tap()
    await page.setViewportSize({ width: 1180, height: 760 })

    // 8. The archive: a new name, and away for good after a question.
    await picker()
    await page.locator('.sess-toggle', { hasText: 'Архив' }).click()
    const old = () => page.locator('.saved-acp-card', { hasText: 'Old refactoring' })
    await old().waitFor()
    assert.equal(await page.locator('.saved-acp-card', { hasText: 'Overview of ACP' }).locator('.card-more').count(), 0, 'an agent that can do neither has no menu')
    await old().locator('.card-more').click()
    await shot(page, 'archive-menu')
    await page.getByRole('menuitem', { name: 'Переименовать' }).click()
    await page.getByRole('dialog').getByRole('textbox').fill('Новое имя')
    await page.getByRole('dialog').getByRole('button', { name: 'Переименовать' }).click()
    const renamed = page.locator('.saved-acp-card', { hasText: 'Новое имя' })
    await renamed.waitFor()
    const drop = async (button) => {
      await renamed.locator('.card-more').click()
      await page.getByRole('menuitem', { name: 'Удалить с сервера' }).click()
      await page.getByRole('dialog').getByRole('button', { name: button }).click()
    }
    await drop('Отмена')
    // The agent refuses: said, and the session stays.
    await page.evaluate(() => (globalThis.__mockSavedFail = 'this conversation is open'))
    await drop('Удалить')
    await page.locator('.banner', { hasText: 'this conversation is open' }).waitFor()
    assert.equal(await renamed.count(), 1)
    await page.evaluate(() => (globalThis.__mockSavedFail = ''))
    await drop('Удалить')
    await renamed.waitFor({ state: 'detached' })
    assert.deepEqual(await page.evaluate(() => globalThis.__mockSavedChanges), [['acp-saved-000', 'Новое имя'], ['acp-saved-000', null]])

    // 9. Codex: a goal and what runs in the background, each stopped from here.
    await launcher('Codex CLI')
    assert.equal(await page.getByLabel('Песочница').count(), 0, "Antigravity's only")
    await launch()
    // Its permission mode and other options, switched as it runs.
    const chipOf = page.locator('.opts-chip')
    await page.waitForFunction(() => document.querySelector('.opts-chip')?.innerText.trim() === 'Авто')
    await chipOf.click()
    await page.locator('.opts-row', { hasText: 'Только чтение' }).click()
    await page.waitForFunction(() => document.querySelector('.opts-chip').innerText.trim() === 'Только чтение')
    const optionSet = () => page.evaluate(() => globalThis.__mockAcpOptions?.get(globalThis.__mockAcpSeq))
    assert.deepEqual(await optionSet(), { mode: 'read-only' })
    await page.locator('.opts-row', { hasText: 'Включён' }).click()
    await page.waitForFunction(() => document.querySelector('.opts-chip').innerText.includes('Быстрый режим'))
    //   No questions at all: only after a warning, and red.
    await page.locator('.opts-row', { hasText: 'Полный доступ' }).click()
    await page.getByRole('button', { name: 'Отмена' }).last().click()
    assert.equal((await optionSet()).mode, 'read-only', 'cancelled: not switched')
    await page.locator('.opts-row', { hasText: 'Полный доступ' }).click()
    await page.getByRole('button', { name: 'Отключить', exact: true }).click()
    await page.locator('.opts-chip.risky', { hasText: 'Полный доступ' }).waitFor()
    if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT + '/options.png' })
    //   The agent's own change (it leaves the plan mode, another device chose).
    await emit({ type: 'option_changed', id: '', value: 'agent' })
    await page.waitForFunction(() => document.querySelector('.opts-chip').innerText.startsWith('Авто'))
    await page.keyboard.press('Escape')
    await page.locator('.opts-card').waitFor({ state: 'detached' })
    await headerMenu(page, /^Цель для агента/)
    await page.getByRole('dialog').getByRole('textbox').fill('Все тесты проходят')
    await page.getByRole('dialog').getByRole('button', { name: 'Задать' }).click()
    await page.locator('.goal-row', { hasText: 'Все тесты проходят' }).waitFor()
    assert.equal(await page.evaluate(() => globalThis.__mockAcpPrompts.at(-1)), '/goal Все тесты проходят')
    await page.locator('.thinking-card').waitFor({ state: 'detached' })
    await emit({ type: 'task', id: 't1', name: 'npm run dev', state: 'running' })
    await emit({ type: 'task', id: 't2', name: 'sleep 300', state: 'running' })
    await page.locator('.task-row', { hasText: 'npm run dev' }).waitFor()
    await shot(page, 'goal-tasks')
    await page.locator('.task-row', { hasText: 'npm run dev' }).getByRole('button').click()
    await page.locator('.task-row', { hasText: 'npm run dev' }).waitFor({ state: 'detached' })
    await emit({ type: 'task', id: 't2', name: '', state: 'completed' })
    await page.locator('.task-row').waitFor({ state: 'detached' })
    await page.getByRole('button', { name: 'Поставить цель на паузу' }).click()
    await page.locator('.goal-row', { hasText: 'на паузе' }).waitFor()
    await page.getByRole('button', { name: 'Продолжить работу над целью' }).click()
    await page.waitForFunction(() => globalThis.__mockAcpPrompts.at(-1) === '/goal resume')
    await page.getByRole('button', { name: 'Снять цель' }).click()
    await page.locator('.goal-row').waitFor({ state: 'detached' })

    // 10. The terminal scrolls by a finger in the plain shell, and goes on after a flick; no keys
    //     are sent (seen on a tablet).
    await picker()
    await page.locator('.std-cli-card button').click()
    const rows = page.locator('.term-frame:not(.hidden) .xterm-rows')
    await rows.waitFor()
    await page.waitForFunction(() => /Linux/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    await page.evaluate(() => globalThis.__hostPrint(Array.from({ length: 300 }, (_, i) => `row-${i + 1}`).join('\r\n') + '\r\n'))
    const top = async () => Number(/row-(\d+)/.exec(await rows.innerText())?.[1])
    await page.waitForFunction(() => /row-300/.test(document.querySelector('.term-frame:not(.hidden) .xterm-rows')?.innerText ?? ''))
    const end = await top()
    await page.evaluate(() => (globalThis.__mockTermWrites = []))
    const cdp = await page.context().newCDPSession(page)
    const screen = await page.locator('.term-frame:not(.hidden) .xterm-screen').boundingBox()
    const swipe = async (dy, ms) => {
      const x = screen.x + screen.width / 2
      const y0 = dy > 0 ? screen.y + 60 : screen.y + 60 - dy
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y: y0 }] })
      for (let i = 1; i <= 10; i++) {
        await page.waitForTimeout(ms / 10)
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y: y0 + (dy * i) / 10 }] })
      }
      // A slow one stops where the finger does.
      if (ms > 500) await page.waitForTimeout(150)
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
    }
    await swipe(300, 600)
    await page.waitForTimeout(300)
    const slow = await top()
    assert.ok(end - slow >= 10 && end - slow <= 25, `300 px down: about as many rows back (${end} → ${slow})`)
    await swipe(300, 80)
    await page.waitForTimeout(1200)
    const flick = await top()
    assert.ok(slow - flick > (end - slow) + 5, `a flick goes on (${slow} → ${flick})`)
    await swipe(-300, 600)
    await page.waitForTimeout(300)
    assert.ok((await top()) > flick, 'and forward again')
    assert.deepEqual(await page.evaluate(() => globalThis.__mockTermWrites), [], 'a swipe types nothing')

    // 11. A turn of the screen and back: the terminal's top line stays.
    await page.evaluate(() => globalThis.__hostPrint(Array.from({ length: 200 }, (_, i) => `row-${i + 1} ${'some words of a long line '.repeat(5)}end`).join('\r\n') + '\r\n'))
    for (let i = 0; i < 40 && !/row-200\s/.test((await rows.innerText()).replace(/\u00a0/g, ' ')); i++) await swipe(-500, 60)
    assert.match((await rows.innerText()).replace(/\u00a0/g, ' '), /row-200\s/)
    await swipe(300, 600)
    await swipe(300, 600)
    await page.waitForTimeout(300)
    const size = page.viewportSize()
    const head = async () => (await page.locator('.term-frame:not(.hidden) .xterm-rows > div').first().innerText()).slice(0, 12)
    const wide = [await head(), await top()]
    await page.setViewportSize({ width: 420, height: 900 })
    await page.waitForTimeout(500)
    // Its top line is the one with the text that was at the top (wrapped anew).
    assert.ok(Math.abs((await top()) - wide[1]) <= 1, `the terminal, turned: ${await top()}, was ${wide[1]}`)
    await page.setViewportSize(size)
    await page.waitForTimeout(500)
    assert.deepEqual([await head(), await top()], wide, 'the terminal, turned back')

    // 12. Copying: a button at each message, and the long press.
    await page.context().close()
    page = await open(390, 780, true, 'Mozilla/5.0 (Linux; Android 13; Phone) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36')
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: base })
    const clip = () => page.evaluate(() => navigator.clipboard.readText())
    await launcher('Antigravity CLI')
    await launch()
    await say('copy me')
    const mine = page.locator('.msg.user').last()
    const its = page.locator('.msg.agent').last()
    await mine.locator('.copy-msg').tap()
    await mine.getByRole('button', { name: 'Скопировано' }).waitFor()
    assert.equal(await clip(), 'copy me')
    await its.locator('.copy-msg').tap()
    await its.getByRole('button', { name: 'Скопировано' }).waitFor()
    assert.match(await clip(), /^ACP structured reply[\s\S]*\| /, 'as the agent wrote it, with its markup')
    assert.ok(await page.locator('.feed').evaluate((el) => el.scrollWidth <= el.clientWidth))
    await shot(page, 'copy-phone')
    //   A long press on the text is the system's: it selects a word, no menu of ours, and what is
    //   selected stays while the agent writes on.
    const touch = await page.context().newCDPSession(page)
    const press = async (loc, dx = 10, dy = 8) => {
      await loc.evaluate((el) => el.scrollIntoView({ block: 'center' }))
      await page.waitForTimeout(200)
      const b = await loc.boundingBox()
      await touch.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: b.x + dx, y: b.y + dy }] })
      await page.waitForTimeout(900)
      await touch.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
      await page.waitForTimeout(200)
    }
    const selected = () => page.evaluate(() => getSelection().toString())
    await press(mine.locator('.user-text'))
    assert.equal(await page.getByRole('menu').count(), 0, 'no menu of ours on the text')
    //   The system's own event is let through on the text, and is ours on a link.
    const sent = (sel) => page.locator(sel).last().evaluate((el) => {
      const e = new PointerEvent('contextmenu', { bubbles: true, cancelable: true, pointerType: 'touch' })
      el.dispatchEvent(e)
      return e.defaultPrevented
    })
    assert.equal(await sent('.msg.agent [data-href]'), true)
    await page.getByRole('menuitem', { name: 'Копировать путь' }).waitFor()
    await page.keyboard.press('Escape')
    await page.getByRole('menu').waitFor({ state: 'detached' })
    //   A long press on a file: our menu, which stays when the finger lifts.
    await press(its.locator('.md [data-href]'), 12, 8)
    await page.evaluate(() => navigator.clipboard.writeText(''))
    await page.getByRole('menuitem', { name: 'Копировать путь' }).tap()
    assert.equal(await clip(), '/home/alice/project/docs/PLAN.md')
    //   The agent writes: the selection and the feed stay; then the feed follows again.
    const event = (ev) => page.evaluate((ev) => {
      const [id, cb] = [...globalThis.__mockAcpHandlers].at(-1)
      cb({ acp_id: id, ...ev })
    }, ev)
    await event({ type: 'message_chunk', text: '\n\nПервые слова ответа' })
    const text = page.locator('.msg.agent').last().locator('.md p').last()
    await text.filter({ hasText: 'Первые слова' }).waitFor()
    await text.evaluate((el) => {
      const node = document.createTreeWalker(el, NodeFilter.SHOW_TEXT)
      while (node.nextNode()) {
        const i = node.currentNode.data.indexOf('слова')
        if (i >= 0) getSelection().setBaseAndExtent(node.currentNode, i, node.currentNode, i + 5)
      }
    })
    assert.equal(await selected(), 'слова')
    const feedAt = () => page.locator('.feed').evaluate((el) => [Math.round(el.scrollTop), Math.round(el.scrollHeight - el.scrollTop - el.clientHeight)])
    const held = (await feedAt())[0]
    await event({ type: 'message_chunk', text: ' и дальше' + ' много слов'.repeat(80) })
    await event({ type: 'message_chunk', text: '\n\nНовый абзац.\n\n```sh\necho one\necho two\n```\n' })
    await page.locator('.msg.agent').last().locator('.code-block').waitFor()
    await page.waitForTimeout(300)
    assert.equal(await selected(), 'слова', 'still selected')
    assert.equal((await feedAt())[0], held, 'the feed did not move')
    //   (A scroll event come late, after the text below grew, is not the user's scroll up.)
    await page.locator('.feed').evaluate((el) => el.dispatchEvent(new Event('scroll')))
    await page.evaluate(() => getSelection().removeAllRanges())
    await event({ type: 'message_chunk', text: '\nКонец.' })
    await page.waitForTimeout(300)
    assert.ok((await feedAt())[1] < 5, 'follows again')
    //   A block of code has its own button.
    await page.locator('.msg.agent').last().locator('.code-block .copy-btn').tap()
    await page.locator('.code-block .copy-btn', { hasText: 'Скопировано' }).waitFor()
    assert.equal((await clip()).trimEnd(), 'echo one\necho two')
    await shot(page, 'copy-code-phone')
    //   So has what a command or a file gave.
    await its.locator('.step-head:not([disabled])', { hasText: 'lib.rs' }).last().tap()
    const out = its.locator('.out-box').last()
    await out.getByRole('button', { name: 'Копировать вывод' }).tap()
    await out.getByRole('button', { name: 'Скопировано' }).waitFor()
    assert.equal((await clip()).trim(), (await out.locator('.tool-out').innerText()).trim())
    await shot(page, 'copy-output-phone')

    // 13. The chat read in the middle: a turn and back leave the same words at the top.
    for (let i = 0; i < 6; i++) await say(`message ${i} ` + 'with a good many words to wrap '.repeat(12))
    const feed = page.locator('.feed')
    /** The word at the top of the feed: its message and place in it. */
    const word = () => feed.evaluate((el) => {
      const r = el.getBoundingClientRect()
      const msgs = [...el.querySelectorAll('.msg')]
      const i = msgs.findIndex((m) => m.getBoundingClientRect().bottom > r.top + 1)
      const m = msgs[i].querySelector('.user-text') ?? msgs[i]
      const q = m.getBoundingClientRect()
      return { i, part: (r.top - q.top) / q.height, scroll: el.scrollTop }
    })
    await feed.evaluate((el) => {
      const r = el.getBoundingClientRect()
      const q = el.querySelectorAll('.msg.user .user-text')[3].getBoundingClientRect()
      el.scrollTop += q.top - r.top + q.height / 2
    })
    await page.waitForTimeout(200)
    const before = await word()
    await page.setViewportSize({ width: 780, height: 390 })
    await page.waitForTimeout(400)
    const turned = await word()
    assert.equal(turned.i, before.i, 'the same message, turned')
    assert.ok(Math.abs(turned.part - before.part) < 0.1, `the same words: ${before.part} → ${turned.part}`)
    await page.setViewportSize({ width: 390, height: 780 })
    await page.waitForTimeout(400)
    const back = await word()
    assert.ok(back.i === before.i && Math.abs(back.scroll - before.scroll) <= 3, `and back: ${JSON.stringify([before, back])}`)
    //   At its end it stays at the end.
    await feed.evaluate((el) => (el.scrollTop = el.scrollHeight))
    await page.waitForTimeout(200)
    for (const [width, height] of [[780, 390], [390, 780]]) {
      await page.setViewportSize({ width, height })
      await page.waitForTimeout(400)
      assert.ok(await feed.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight < 5), 'at the end')
    }

    // 14. Out of sight the core is told so, nothing moves, and the chat waiting to be saved is saved;
    //     the phone's notification counts the chats and terminals on screen.
    assert.deepEqual(await page.evaluate(() => globalThis.__mockShown), [1, 0, 0], 'one chat, not its hidden connection')
    const kept = () => page.evaluate(() => (globalThis.__omnimeaAgentStore.getItem('omnimea.acpHistory.v1') ?? '').includes('Ночной'))
    await event({ type: 'message_chunk', text: '\n\nНочной текст' })
    await page.locator('.msg.agent', { hasText: 'Ночной' }).waitFor()
    assert.equal(await kept(), false, 'not written for every part')
    const sight = (v) => page.evaluate((v) => {
      Object.defineProperty(document, 'visibilityState', { value: v, configurable: true })
      document.dispatchEvent(new Event('visibilitychange'))
    }, v)
    await sight('hidden')
    assert.equal(await page.evaluate(() => globalThis.__mockPace), 'hidden')
    assert.equal(await page.locator('html[data-away]').count(), 1)
    assert.equal(await kept(), true, 'saved on leaving')
    const lit = () => page.locator('.busy-dots').evaluate((el) => [...el.children].findIndex((x) => x.classList.contains('on')))
    const dots = await lit()
    await page.waitForTimeout(700)
    assert.equal(await lit(), dots, 'still')
    await sight('visible')
    assert.equal(await page.evaluate(() => globalThis.__mockPace), 'active')
    assert.equal(await page.locator('html[data-away]').count(), 0)

    assert.deepEqual(errors, [])
    console.log('acp-ui-test: ok')
  } catch (e) {
    console.error('acp-ui-test FAILED:', e.message, (e.stack || '').split('\n').filter((l) => l.includes('acp-ui-test.cjs')).join(' | '), errors)
    await page?.screenshot({ path: 'node_modules/.cache/acp-ui-test-failure.png' }).catch(() => {})
    process.exitCode = 1
  } finally {
    await browser?.close()
    server.kill()
  }
})()
