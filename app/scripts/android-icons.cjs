// node scripts/android-icons.cjs (after icons.cjs).
// Android launcher icons from public/favicon.svg: the adaptive foreground (glyph only, inside the
// 66dp safe circle of 108dp) and legacy square and round icons.
const { chromium } = require('playwright-core')
const fs = require('fs')
const path = require('path')
;(async () => {
  const svg = fs.readFileSync('public/favicon.svg', 'utf8')
  const res = 'src-tauri/gen/android/app/src/main/res'
  // The glyph without the tile and its long shadow (the shadow belongs to the tile).
  const glyph = svg
    .replace(/<rect[^>]*\/>/, '')
    .replace(/<g clip-path[^>]*>.*?<\/g>/, '')
    .replace('viewBox="0 0 32 32"', 'viewBox="-9 -9 50 50"')
  const round = svg.replace(/rx="8"/, 'rx="16"')
  const browser = await chromium.launch()
  const page = await browser.newPage()
  const shot = async (s, size, file) => {
    await page.setViewportSize({ width: size, height: size })
    await page.setContent(`<style>*{margin:0}svg{display:block;width:${size}px;height:${size}px}</style>${s}`)
    fs.writeFileSync(path.join(res, file), await page.screenshot({ omitBackground: true }))
  }
  for (const [d, k] of [['mdpi', 1], ['hdpi', 1.5], ['xhdpi', 2], ['xxhdpi', 3], ['xxxhdpi', 4]]) {
    await shot(glyph, 108 * k, `mipmap-${d}/ic_launcher_foreground.png`)
    await shot(svg, 48 * k, `mipmap-${d}/ic_launcher.png`)
    await shot(round, 48 * k, `mipmap-${d}/ic_launcher_round.png`)
  }
  await browser.close()
})()
