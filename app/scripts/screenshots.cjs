// The pictures for README and docs, from the web build and its made-up data: `pnpm build`, then
// node scripts/screenshots.cjs [out-dir] [scene]. Writes ../docs/images/<lang>/<device>-<scene>.png.
const { chromium } = require('playwright-core')
const { spawn } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')

const port = 4181
const server = spawn(process.execPath, ['node_modules/vite/bin/vite.js', 'preview', '--host', '127.0.0.1', '--port', String(port), '--strictPort', '--bypass-lock'], { stdio: 'ignore' })
const base = `http://127.0.0.1:${port}/`
const out = path.resolve(process.argv[2] || path.join(__dirname, '../../docs/images'))
const only = process.argv[3]

const devices = {
  phone: {
    viewport: { width: 412, height: 892 },
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
    userAgent: 'Mozilla/5.0 (Linux; Android 16; Pixel) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/144.0.0.0 Mobile Safari/537.36',
  },
  desktop: {
    viewport: { width: 1280, height: 800 },
    deviceScaleFactor: 1.5,
    userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/144.0.0.0 Safari/537.36',
  },
}
const langs = { en: 'en-US', ru: 'ru-RU' }

async function waitForServer() {
  for (let i = 0; i < 300; i++) {
    try {
      if ((await fetch(base)).ok) return
    } catch {}
    await new Promise((r) => setTimeout(r, 100))
  }
  throw new Error('vite preview did not start')
}

/** A chat with an agent, told event by event as the agent on the host would. */
async function agentChat(page, s) {
  await page.locator('.host').filter({ hasText: 'build-box' }).first().click()
  await page.locator('.tmux-screen').waitFor()
  await page.locator('.new-agent-btn').click()
  await page.locator('.acp-dialog').waitFor()
  await page.locator('.acp-agent-row', { hasText: 'Claude Code' }).click()
  await page.locator('.acp-dialog input.mono').first().fill('/srv/shop')
  await page.locator('.acp-dialog .spawn-foot .btn.accent').click()
  await page.locator('.acp-dialog').waitFor({ state: 'detached' })
  await page.locator('.composer-input').waitFor()
  await page.waitForTimeout(500)
  const events = [
    { type: 'user_message_chunk', text: s('Checkout fails for orders over 100 items. Find out why and fix it.', 'Заказы больше 100 позиций не оформляются. Найди причину и исправь.') },
    { type: 'plan', entries: [
      { content: s('Reproduce the failure', 'Повторить ошибку'), priority: 'medium', status: 'completed' },
      { content: s('Fix the query', 'Исправить запрос'), priority: 'medium', status: 'completed' },
      { content: s('Run the tests', 'Прогнать тесты'), priority: 'medium', status: 'completed' },
    ] },
    { type: 'tool_call', tool_call_id: 'a', title: 'Read src/orders.ts', kind: 'read', status: 'completed', output: '', locations: ['/srv/shop/src/orders.ts:88'] },
    { type: 'tool_call', tool_call_id: 'b', title: 'Edit src/orders.ts', kind: 'edit', status: 'completed', output: '--- src/orders.ts\n+++ src/orders.ts\n@@ line 88 @@\n-  .limit(100)\n+  .limit(order.items.length)', locations: ['/srv/shop/src/orders.ts'] },
    { type: 'tool_call', tool_call_id: 'c', title: 'npm test', kind: 'execute', status: 'completed', output: 'Tests: 48 passed', locations: [] },
    { type: 'message_chunk', text: s(
      'Fixed. The query for order lines was cut at **100 rows**, so the total did not match and the payment was refused.\n\n- `src/orders.ts`: the limit now follows the order\n- a test with 250 lines was added\n\nAll 48 tests pass. Deploy it?',
      'Исправлено. Запрос строк заказа обрезался на **100 записях**, сумма не сходилась, и оплата отклонялась.\n\n- `src/orders.ts`: предел теперь зависит от заказа\n- добавлен тест на 250 позиций\n\nВсе 48 тестов проходят. Выкатить?') },
    { type: 'usage_update', used: 48200, size: 200000 },
    { type: 'other_turn_done', stop_reason: 'end_turn' },
  ]
  for (const ev of events)
    await page.evaluate((ev) => globalThis.__mockAcpHandlers.get(globalThis.__mockAcpSeq)({ acp_id: globalThis.__mockAcpSeq, ...ev }), ev)
  await page.waitForTimeout(700)
}

async function terminal(page, s, host = 'nas') {
  await page.locator('.host').filter({ hasText: host }).first().click()
  await page.locator('.tmux-screen').waitFor()
  await page.locator('.std-cli-card button').click()
  await page.waitForFunction((h) => document.querySelector('.term-frame .xterm-rows')?.innerText.includes(h), host)
  await page.locator('.term-frame').click()
  for (const cmd of ['uname -a', 'df -h', 'ls']) {
    await page.keyboard.type(cmd)
    await page.keyboard.press('Enter')
    await page.waitForTimeout(150)
  }
}

async function transfers(page, s, lang) {
  await page.goto(base + `#/files?lang=${lang}&theme=dark`)
  const [mine, remote] = [page.locator('.side').nth(0), page.locator('.side').nth(1)]
  await remote.locator('select.source').selectOption({ label: 'nas' })
  await remote.getByRole('button', { name: 'deploy.sh' }).waitFor()
  const allow = page.getByRole('button', { name: s('Allow access', 'Разрешить доступ') })
  if (await allow.isVisible()) await allow.click()
  await mine.getByRole('button', { name: 'Projects', exact: true }).dblclick()
  await mine.getByRole('button', { name: 'site', exact: true }).dblclick()
  const right = page.getByRole('button', { name: s('Copy to the right', 'Скопировать вправо') })
  await mine.getByRole('button', { name: 'nginx.conf.bak' }).click()
  await right.click()
  await remote.getByRole('button', { name: 'nginx.conf.bak' }).waitFor()
  await mine.getByRole('button', { name: /^dump-/ }).click()
  await right.click()
  await page.waitForTimeout(900)
}

async function sync(page, s, lang) {
  await page.goto(base + `#/sync?lang=${lang}&theme=dark`)
  await page.getByRole('list', { name: s('Where to keep a copy', 'Где хранить копию') }).getByRole('button', { name: /Nextcloud/ }).click()
  const dav = page.getByRole('dialog')
  await dav.getByLabel(s('Nextcloud server', 'Сервер Nextcloud')).fill('cloud.example.org')
  await dav.getByLabel(s('Login', 'Логин'), { exact: true }).fill('me')
  await dav.getByLabel(s('Password', 'Пароль'), { exact: true }).fill('secret')
  await dav.getByRole('button', { name: s('Save and sync', 'Сохранить и синхронизировать') }).click()
  await page.getByText(s('me · File written', 'me · Файл записан')).waitFor()
}

const scenes = {
  hosts: { on: ['phone', 'desktop'], run: async () => {} },
  terminal: {
    on: ['phone', 'desktop'],
    run: async (page, s) => {
      await terminal(page, s)
      const hints = page.locator('.keyrow').getByRole('button', { name: s('Hints', 'Подсказки') })
      if (!(await hints.isVisible().catch(() => false))) return
      await page.keyboard.type('sudo ')
      await hints.click()
      await page.getByRole('listbox').waitFor()
    },
  },
  agent: { on: ['phone', 'desktop'], run: agentChat },
  files: { on: ['phone', 'desktop'], run: transfers },
  tunnels: {
    on: ['phone', 'desktop'],
    run: async (page, s, lang) => {
      await page.goto(base + `#/tunnels?lang=${lang}&theme=dark`)
      await page.getByRole('switch').first().waitFor()
      // The phone shows the form of a new tunnel: the table is wider than its screen.
      if (page.viewportSize().width > 600) return
      await page.getByRole('button', { name: s('New tunnel', 'Новый туннель') }).click()
      const form = page.getByRole('dialog')
      await form.getByLabel(s('Name', 'Название'), { exact: true }).fill('Redis')
      await form.locator('select').first().selectOption({ label: 'db-main' })
      await form.getByLabel(s('Listen port', 'Порт прослушивания')).fill('6380')
      await form.getByLabel(s('To: address', 'Куда: адрес')).fill('localhost')
      await form.getByLabel(s('To: port', 'Куда: порт')).fill('6379')
      await page.evaluate(() => document.activeElement.blur())
    },
  },
  sync: { on: ['phone', 'desktop'], run: sync },
  keys: { on: ['phone'], run: async (page, s, lang) => void (await page.goto(base + `#/keys?lang=${lang}&theme=dark`)) },
  editor: {
    on: ['desktop'],
    run: async (page, s) => {
      await terminal(page, s)
      const side = page.locator('aside.sftp')
      const up = side.getByRole('button', { name: s('Up', 'Вверх'), exact: true })
      await up.click()
      await side.getByText('/home', { exact: true }).waitFor()
      await up.click()
      for (const name of ['etc', 'nginx', 'nginx.conf']) await side.locator(`button[title="${name}"]`).click()
      await page.locator('.cm-content').waitFor()
    },
  },
}

;(async () => {
  let browser
  const failed = []
  try {
    await waitForServer()
    browser = await chromium.launch()
    const jobs = []
    for (const [lang, locale] of Object.entries(langs))
      for (const [device, opts] of Object.entries(devices))
        for (const [scene, { on, run }] of Object.entries(scenes))
          if (on.includes(device) && (!only || only === scene)) jobs.push({ lang, locale, device, opts, scene, run })
    const one = async ({ lang, locale, device, opts, scene, run }) => {
      const s = (en, ru) => (lang === 'en' ? en : ru)
      const file = path.join(out, lang, `${device}-${scene}.png`)
      fs.mkdirSync(path.dirname(file), { recursive: true })
      const context = await browser.newContext({ ...opts, locale })
      const page = await context.newPage()
      page.setDefaultTimeout(12000)
      try {
        await page.addInitScript(() => {
          globalThis.__mockAcpAvailable = ['claude', 'codex', 'opencode', 'antigravity']
          addEventListener('DOMContentLoaded', () => {
            const e = document.createElement('style')
            e.textContent = '.mockbar { display: none !important }'
            document.head.append(e)
          })
        })
        await page.goto(base + `#/hosts?lang=${lang}&theme=dark`)
        await page.locator('.host').first().waitFor()
        if (lang === 'en' && scene === 'hosts')
          for (const [from, to] of [['Дом', 'Home'], ['Продакшен', 'Production']]) {
            await page.getByRole('button', { name: `Edit the group ${from}` }).click()
            await page.getByRole('dialog').getByLabel('Name', { exact: true }).fill(to)
            await page.getByRole('dialog').getByRole('button', { name: 'Save' }).click()
            await page.getByRole('dialog').waitFor({ state: 'detached' })
          }
        await run(page, s, lang)
        await page.waitForTimeout(400)
        await page.screenshot({ path: file })
      } catch (e) {
        failed.push(`${lang}/${device}-${scene}: ${e.message.split('\n').slice(0, 3).join(' ')}`)
        await page.screenshot({ path: file }).catch(() => {})
      }
      await context.close()
    }
    // Three at a time.
    await Promise.all([0, 1, 2].map(async () => { for (let j; (j = jobs.shift()); ) await one(j) }))
  } finally {
    await browser?.close()
    server.kill()
  }
  console.log(failed.length ? 'FAILED\n' + failed.join('\n') : 'screenshots: ok')
  process.exitCode = failed.length ? 1 : 0
})()
