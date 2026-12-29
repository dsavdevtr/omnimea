// Desktop/tablet interface audit against the mock backend: node scripts/desktop-audit.cjs (after `pnpm build`).
// Walks the screens at several window sizes, saves screenshots and lists layout problems a phone hides:
// horizontal scroll, controls outside the window or overlapping, clipped labels, duplicate buttons,
// small touch targets. Exits non-zero when a check marked `fail` finds something.
//   AUDIT_DIR=<dir>      where screenshots and report.json go (default: ./audit)
//   AUDIT_PANE=<file>    a real tmux capture shown in the Claude Code pane (default: fixtures/claude-agents-view.txt)
const { chromium } = require('playwright-core')
const { spawn } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')

const port = 4184
const server = spawn(process.execPath, ['node_modules/vite/bin/vite.js', 'preview', '--host', '127.0.0.1', '--port', String(port), '--strictPort'], {
  stdio: 'ignore',
})
const base = `http://127.0.0.1:${port}/`
const outDir = process.env.AUDIT_DIR || 'audit'
const paneFile = process.env.AUDIT_PANE || path.join(__dirname, 'fixtures', 'claude-agents-view.txt')

// A 12-inch tablet: 2944×1840 at DPR 2 → 1472×920 CSS pixels.
const sizes = [
  { name: 'laptop', width: 1280, height: 720, touch: false },
  { name: 'tablet', width: 1472, height: 920, touch: true },
  { name: 'fullhd', width: 1920, height: 1080, touch: false },
  { name: 'small', width: 1024, height: 640, touch: true },
]

async function waitForServer() {
  for (let i = 0; i < 300; i++) {
    try {
      if ((await fetch(base)).ok) return
    } catch {}
    await new Promise((r) => setTimeout(r, 100))
  }
  throw new Error('vite preview did not start')
}

/** Runs in the page: layout problems of what is on screen now. */
function inspect(touch) {
  const W = innerWidth
  const H = innerHeight
  const out = []
  const visible = (el) => {
    const r = el.getBoundingClientRect()
    if (r.width < 1 || r.height < 1) return null
    const st = getComputedStyle(el)
    if (st.visibility === 'hidden' || st.display === 'none' || Number(st.opacity) === 0) return null
    if (el.closest('.mockbar, .xterm, [aria-hidden="true"], .hidden')) return null
    return r
  }
  const label = (el) =>
    (el.getAttribute('aria-label') || el.getAttribute('title') || el.textContent || '').replace(/\s+/g, ' ').trim().slice(0, 60)
  const where = (el) => {
    const parts = []
    for (let e = el; e && e !== document.body && parts.length < 3; e = e.parentElement) {
      const cls = [...e.classList].filter((c) => !c.startsWith('svelte-')).slice(0, 2).join('.')
      parts.unshift(e.tagName.toLowerCase() + (cls ? '.' + cls : ''))
    }
    return parts.join(' > ')
  }
  const se = document.scrollingElement
  if (se.scrollWidth > W + 1) out.push({ check: 'page-hscroll', severity: 'fail', detail: `page is ${se.scrollWidth}px wide in a ${W}px window` })

  const controls = [...document.querySelectorAll('button, a[href], input, select, textarea, [role="button"], [role="tab"]')]
    .map((el) => ({ el, r: visible(el) }))
    .filter((c) => c.r)

  for (const { el, r } of controls) {
    // Outside the window (and not inside something that scrolls sideways on purpose).
    if (r.right > W + 1 || r.left < -1 || r.bottom > H + 1) {
      let scroller = false
      for (let e = el.parentElement; e; e = e.parentElement) {
        const st = getComputedStyle(e)
        if (/(auto|scroll)/.test(st.overflowX + st.overflowY) && (e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1)) {
          scroller = true
          break
        }
      }
      if (!scroller) out.push({ check: 'off-screen', severity: 'fail', detail: `${label(el)} at ${Math.round(r.left)},${Math.round(r.top)}–${Math.round(r.right)},${Math.round(r.bottom)}`, where: where(el) })
    }
    // Clipped label: text wider than the control, cut off without an ellipsis.
    if (el.tagName === 'BUTTON' && el.scrollWidth > el.clientWidth + 2) {
      const st = getComputedStyle(el)
      out.push({ check: 'clipped-label', severity: st.textOverflow === 'ellipsis' ? 'info' : 'warn', detail: `${label(el)} (${el.scrollWidth}>${el.clientWidth}px)`, where: where(el) })
    }
    if (touch && el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA' && (r.width < 28 || r.height < 28)) {
      out.push({ check: 'small-target', severity: 'info', detail: `${label(el) || '(no label)'} ${Math.round(r.width)}×${Math.round(r.height)}`, where: where(el) })
    }
    if ((el.tagName === 'BUTTON' || el.getAttribute('role') === 'button') && !label(el)) {
      out.push({ check: 'no-label', severity: 'warn', detail: 'button without text, title or aria-label', where: where(el) })
    }
  }

  // Overlapping controls (one covering another's middle).
  for (let i = 0; i < controls.length; i++) {
    const a = controls[i]
    const cx = a.r.left + a.r.width / 2
    const cy = a.r.top + a.r.height / 2
    if (cx < 0 || cy < 0 || cx > W || cy > H) continue
    const top = document.elementFromPoint(cx, cy)
    if (!top || a.el.contains(top) || top.contains(a.el)) continue
    const cover = top.closest('button, a[href], input, select, textarea, [role="button"], [role="tab"]')
    if (cover && cover !== a.el && !a.el.closest('dialog, [role="dialog"], .modal, .overlay') && !cover.closest('dialog, [role="dialog"], .modal, .overlay')) {
      out.push({ check: 'overlap', severity: 'warn', detail: `${label(a.el)} is under ${label(cover)}`, where: where(a.el) })
    }
  }

  // Text that does not read on what is behind it (WCAG 2: 4.5, or 3 for large text). The
  // background is the nearest painted one up the tree, ancestors' opacity taken in; disabled
  // controls are exempt, as in WCAG.
  const parse = (c) => {
    const m = /rgba?\(([^)]+)\)/.exec(c)
    if (!m) return null
    const [r, g, b, a = 1] = m[1].split(/[ ,/]+/).filter(Boolean).map(Number)
    return [r, g, b, a]
  }
  const lin = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
  const lum = (c) => 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
  const over = (top, under) => [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3])).concat(1)
  const bgOf = (el) => {
    const layers = []
    for (let e = el; e; e = e.parentElement) {
      const st = getComputedStyle(e)
      if (st.backgroundImage !== 'none' && !st.backgroundImage.startsWith('url')) return null // a gradient: not judged
      const c = parse(st.backgroundColor)
      if (c && c[3] > 0) {
        layers.push(c)
        if (c[3] >= 1) break
      }
    }
    let acc = [255, 255, 255, 1]
    for (const c of layers.reverse()) acc = over(c, acc)
    return acc
  }
  const seenText = new Set()
  for (const el of document.querySelectorAll('body *')) {
    // A terminal scheme's preview shows the scheme as it is (the terminal itself lifts its colours).
    if (!el.childNodes.length || el.closest('svg, .xterm, .mockbar, [aria-hidden="true"], .preview')) continue
    const own = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())
    if (!own) continue
    const r = visible(el)
    if (!r || r.bottom < 0 || r.top > H || r.right < 0 || r.left > W) continue
    if (el.closest('button:disabled, [aria-disabled="true"], input:disabled, .disabled, [disabled]')) continue
    const st = getComputedStyle(el)
    let fg = parse(st.color)
    const bg = bgOf(el)
    if (!fg || !bg) continue
    let alpha = fg[3]
    for (let e = el; e; e = e.parentElement) alpha *= Number(getComputedStyle(e).opacity)
    fg = over([fg[0], fg[1], fg[2], alpha], bg)
    const [x, y] = [lum(fg), lum(bg)].sort((p, q) => q - p)
    const ratio = (x + 0.05) / (y + 0.05)
    const size = parseFloat(st.fontSize)
    const large = size >= 24 || (size >= 18.66 && Number(st.fontWeight) >= 700)
    const min = large ? 3 : 4.5
    if (ratio < min) {
      const text = el.textContent.replace(/\s+/g, ' ').trim().slice(0, 40)
      const key = where(el) + text
      if (seenText.has(key)) continue
      seenText.add(key)
      out.push({ check: 'contrast', severity: ratio < 3 ? 'fail' : 'warn', detail: `"${text}" ${ratio.toFixed(2)} < ${min} (${st.color} on rgb(${bg.slice(0, 3).map(Math.round).join(',')}))`, where: where(el) })
    }
  }

  // Two visible buttons with the same name in the same bar.
  const byName = new Map()
  for (const { el, r } of controls) {
    if (el.tagName !== 'BUTTON') continue
    const name = label(el)
    if (!name || r.top > H || r.bottom < 0) continue
    const bar = el.closest('header, nav, [role="toolbar"], .toolbar, .bar, .head, .header, .top') || el.parentElement
    const key = name.toLowerCase()
    const prev = byName.get(key)
    // Not a duplicate: the same action on every card of a list, or the side menu next to a tab.
    const item = (e) => e.closest('li, .card, .host, .row, .key, .tmux-card')
    const sameList = prev && item(prev.el) && item(el) && item(prev.el) !== item(el) && item(prev.el).className === item(el).className
    const menuAndTab = prev && (!!prev.el.closest('aside, nav, .sidebar, ul') !== !!el.closest('aside, nav, .sidebar, ul'))
    if (prev && !sameList && !menuAndTab && Math.abs(prev.r.top - r.top) < 80 && prev.el !== el) {
      out.push({ check: 'duplicate-button', severity: 'warn', detail: `"${name}" twice (${where(prev.el)} | ${where(el)})` })
    }
    byName.set(key, { el, r, bar })
  }
  return out
}

;(async () => {
  let browser
  const report = []
  const pane = fs.readFileSync(paneFile, 'utf8')
  try {
    await waitForServer()
    fs.mkdirSync(outDir, { recursive: true })
    browser = await chromium.launch({ channel: process.env.UI_TEST_CHANNEL || undefined })
    for (const size of sizes) {
      // White is what a light device gets by default (2026-12-12): every size. The grey light
      // theme and the dark one on the laptop.
      for (const theme of ['white', 'light', 'dark']) {
        if (theme !== 'white' && size.name !== 'laptop') continue
        const context = await browser.newContext({
          viewport: { width: size.width, height: size.height },
          deviceScaleFactor: 1,
          hasTouch: size.touch,
          locale: 'ru-RU',
          colorScheme: theme === 'dark' ? 'dark' : 'light',
        })
        const page = await context.newPage()
        const errors = []
        page.on('pageerror', (e) => errors.push(e.message))
        page.on('console', (m) => m.type() === 'error' && errors.push(m.text()))
        await page.addInitScript((content) => {
          globalThis.__mockPaneContent = { '*': content }
        }, pane)
        await page.goto(base + (theme === 'light' ? '#/hosts?theme=light' : '#/hosts'))
        await page.addStyleTag({ content: '.mockbar { display: none !important }' })
        await page.locator('.host').first().waitFor()
        const shown = await page.evaluate(() => document.documentElement.dataset.theme)
        if (shown !== theme) report.push({ size: size.name, theme, screen: '*', check: 'theme', severity: 'fail', detail: `asked ${theme}, shows ${shown}` })

        const shoot = async (screen) => {
          await page.waitForTimeout(250)
          const found = await page.evaluate(inspect, size.touch)
          const file = `${size.name}-${theme}-${screen}.png`
          await page.screenshot({ path: path.join(outDir, file) })
          for (const f of found) report.push({ size: size.name, theme, screen, ...f })
          report.push({ size: size.name, theme, screen, check: 'screenshot', severity: 'none', detail: file })
        }

        for (const screen of ['hosts', 'keys', 'snippets', 'tunnels', 'known', 'sync', 'settings', 'inbox']) {
          await page.goto(base + '#/' + screen)
          await shoot(screen)
        }
        // New host dialog.
        await page.goto(base + '#/hosts')
        const add = page.getByRole('button', { name: /Новый хост|Добавить|Хост/ }).first()
        if (await add.count()) {
          await add.click().catch(() => {})
          await shoot('host-dialog')
          await page.keyboard.press('Escape')
        }

        // A host: the session choice, the terminal, the agent chat with the recorded screen.
        await page.goto(base + '#/hosts')
        await page.locator('.host').filter({ hasText: 'nas' }).first().click()
        await page.locator('.tmux-screen').waitFor()
        await shoot('session-choice')
        await page.locator('.std-cli-card button').click()
        await page.waitForTimeout(400)
        await shoot('session-cli')
        // Back closes side panels first (how many depends on the width), then shows the choice again.
        for (let i = 0; i < 5 && !(await page.locator('.tmux-screen').isVisible()); i++) {
          await page.evaluate(() => window.__omnimeaBack())
          await page.waitForTimeout(150)
        }
        await page.locator('.tmux-screen').waitFor({ timeout: 5000 }).catch(async (e) => {
          await page.screenshot({ path: path.join(outDir, `${size.name}-${theme}-STUCK.png`) })
          throw e
        })
        // The chat is ACP only (2026-12-11): ⚡ ACP on a session whose agent speaks it.
        await page.locator('.tmux-card .acp-up-btn').first().click()
        await page.locator('.agent-shell').waitFor()
        await page.waitForTimeout(1200)
        await shoot('agent-chat')
        if (errors.length) report.push({ size: size.name, theme, screen: '*', check: 'page-errors', severity: 'fail', detail: [...new Set(errors)].join(' | ') })
        await context.close()
      }
    }
  } finally {
    await browser?.close()
    server.kill()
  }
  fs.writeFileSync(path.join(outDir, 'report.json'), JSON.stringify(report, null, 2))
  const issues = report.filter((r) => r.severity !== 'none')
  const counts = {}
  for (const r of issues) counts[`${r.severity}:${r.check}`] = (counts[`${r.severity}:${r.check}`] || 0) + 1
  console.log(JSON.stringify(counts, null, 1))
  const fails = issues.filter((r) => r.severity === 'fail')
  for (const r of fails) console.log(`FAIL ${r.size}/${r.theme}/${r.screen} ${r.check}: ${r.detail} ${r.where || ''}`)
  process.exitCode = fails.length ? 1 : 0
  console.log(fails.length ? 'desktop-audit: problems found' : 'desktop-audit: ok')
})().catch((e) => {
  console.error(e)
  server.kill()
  process.exit(1)
})
