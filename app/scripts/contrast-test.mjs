// Every colour text is drawn in reads on what it is drawn on (WCAG 2): the interface's text, alert
// and accent colours on each surface of each theme, and the terminal palettes on their background.
// Exits non-zero, listing each pair that falls short.
import fs from 'node:fs'

const tokens = JSON.parse(fs.readFileSync(new URL('../src/design/tokens.json', import.meta.url)))
const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16))
const lin = (v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
const lum = (h) => rgb(h).reduce((s, v, i) => s + lin(v) * [0.2126, 0.7152, 0.0722][i], 0)
const contrast = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p)
  return (x + 0.05) / (y + 0.05)
}

const fails = []
const need = (what, fg, bg, min) => {
  const c = contrast(fg, bg)
  if (c < min) fails.push(`${what}: ${fg} on ${bg} = ${c.toFixed(2)} < ${min}`)
}

for (const [name, th] of Object.entries(tokens.themes)) {
  const surfaces = ['bg', 'sidebar', 'surface', 'surface-2', 'elevated']
  const fam = name === 'dark' ? 'dark' : 'light'
  for (const s of surfaces) {
    for (const t of ['text', 'text-2', 'danger', 'success', 'warning', 'info']) need(`${name} ${t} on ${s}`, th[t], th[s], 4.5)
    // Muted text (counts, hints) is text too: AA.
    need(`${name} text-3 on ${s}`, th['text-3'], th[s], 4.5)
    for (const [acc, a] of Object.entries(tokens.accents)) need(`${name} accent ${acc} on ${s}`, a[fam], th[s], 4.5)
  }
  for (const [acc, a] of Object.entries(tokens.accents)) need(`${name} text on accent ${acc}`, name === 'dark' ? a['on-dark'] : a['on-light'], a[fam], 4.5)
}

for (const [name, p] of Object.entries(tokens.terminal)) {
  for (const [k, v] of Object.entries(p)) {
    if (!/^#[0-9a-f]{6}$/i.test(v) || k === 'background' || k === 'selectionBackground') continue
    // Black on a dark terminal (and white on a light one) is meant as a background colour; xterm's
    // minimumContrastRatio still lifts it to 4.5 when a program writes text in it.
    if (name === 'dark' && (k === 'black' || k === 'brightBlack')) continue
    need(`terminal ${name} ${k}`, v, p.background, 4.5)
  }
  need(`terminal ${name} text on selection`, p.foreground, p.selectionBackground, 4.5)
}

if (fails.length) {
  console.error('contrast-test FAILED:\n  ' + fails.join('\n  '))
  process.exit(1)
}
console.log('contrast-test: ok')
