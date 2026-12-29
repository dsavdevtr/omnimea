// App icons from public/favicon.svg: node scripts/icons.cjs (Chromium renders the SVG).
// Android launcher icons: scripts/android-icons.cjs. iOS (src-tauri/icons/ios, apple.yml copies them
// into the Xcode project): `pnpm tauri icon <a 1024 px square without transparency> -o <dir>`
// and <dir>/ios saved without an alpha channel (App Store refuses one in the 1024 icon).
// Writes src-tauri/icons: PNGs for Linux, icon.ico (Windows) and icon.icns (macOS), both of
// which may hold PNG images as they are.
const { chromium } = require('playwright-core')
const fs = require('node:fs')
const path = require('node:path')

const svg = fs.readFileSync(path.join(__dirname, '../public/favicon.svg'), 'utf8')
const out = path.join(__dirname, '../src-tauri/icons')

;(async () => {
  fs.mkdirSync(out, { recursive: true })
  const browser = await chromium.launch()
  const page = await browser.newPage()
  const png = {}
  for (const size of [32, 128, 256, 512, 1024]) {
    await page.setViewportSize({ width: size, height: size })
    await page.setContent(`<style>*{margin:0}svg{display:block;width:${size}px;height:${size}px}</style>${svg}`)
    png[size] = await page.screenshot({ omitBackground: true })
  }
  await browser.close()

  fs.writeFileSync(path.join(out, '32x32.png'), png[32])
  fs.writeFileSync(path.join(out, '128x128.png'), png[128])
  fs.writeFileSync(path.join(out, '128x128@2x.png'), png[256])
  fs.writeFileSync(path.join(out, 'icon.png'), png[512])

  // ICO: header, one 16-byte entry per image, then the PNGs.
  const icoImages = [png[32], png[256]]
  const ico = [Buffer.from([0, 0, 1, 0, icoImages.length, 0])]
  let offset = 6 + 16 * icoImages.length
  for (const [i, data] of icoImages.entries()) {
    const e = Buffer.alloc(16)
    const side = i === 0 ? 32 : 0 // 0 means 256
    e.writeUInt8(side, 0)
    e.writeUInt8(side, 1)
    e.writeUInt16LE(1, 4) // planes
    e.writeUInt16LE(32, 6) // bits per pixel
    e.writeUInt32LE(data.length, 8)
    e.writeUInt32LE(offset, 12)
    offset += data.length
    ico.push(e)
  }
  fs.writeFileSync(path.join(out, 'icon.ico'), Buffer.concat([...ico, ...icoImages]))

  // ICNS: 'icns' + total length, then (type, length incl. 8-byte header, PNG) per image.
  const parts = [
    ['ic07', png[128]],
    ['ic08', png[256]],
    ['ic09', png[512]],
    ['ic10', png[1024]],
  ].map(([type, data]) => {
    const h = Buffer.alloc(8)
    h.write(type, 0, 'ascii')
    h.writeUInt32BE(data.length + 8, 4)
    return Buffer.concat([h, data])
  })
  const body = Buffer.concat(parts)
  const head = Buffer.alloc(8)
  head.write('icns', 0, 'ascii')
  head.writeUInt32BE(body.length + 8, 4)
  fs.writeFileSync(path.join(out, 'icon.icns'), Buffer.concat([head, body]))
  console.log('icons written to', out)
})()
