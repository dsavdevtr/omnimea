// Checks of src/termlinks.ts (addresses a program wrapped itself): node scripts/termlinks-test.mjs
import assert from 'node:assert/strict'
import { continuesBelow, copiedSelection, joinWrappedSelection, pathLinksAt, wrappedLinksAt } from '../src/termlinks.ts'

/** A buffer of plain rows (one cell per character); `wrapped` marks rows xterm wrapped itself. */
function buffer(rows, wrapped = new Set()) {
  const line = (text, i) => ({
    isWrapped: wrapped.has(i),
    length: COLS,
    translateToString: (trim) => (trim ? text.replace(/\s+$/, '') : text.padEnd(COLS)),
    getCell: (x) => ({ getChars: () => (x < text.length ? text[x] : ''), getWidth: () => 1 }),
  })
  return { length: rows.length, getLine: (y) => (y >= 0 && y < rows.length ? line(rows[y], y) : undefined) }
}
const COLS = 40

// agy: the sign-in address in full-width rows, no indentation.
const url = 'https://accounts.example.com/o/oauth2/auth?client_id=884354919052-abc&redirect_uri=https%3A%2F%2Fx.example%2Fcb&state=Ww6f'
const rows = ['Open the URL below in your browser:', '─'.repeat(COLS)]
for (let i = 0; i < url.length; i += COLS) rows.push(url.slice(i, i + COLS))
rows.push('─'.repeat(COLS), 'After authenticating, paste the code:')
const b = buffer(rows)
const first = 2
const last = first + Math.ceil(url.length / COLS) - 1
for (let y = first; y <= last; y++) {
  const links = wrappedLinksAt(b, y, COLS)
  assert.equal(links.length, 1, `row ${y}`)
  assert.equal(links[0].text, url)
  assert.deepEqual(links[0].start, { col: 0, row: first })
  assert.equal(links[0].end.row, last)
}
// The rows around it are not part of it.
assert.equal(wrappedLinksAt(b, 1, COLS).length, 0)
assert.equal(wrappedLinksAt(b, last + 1, COLS).length, 0)
assert.equal(continuesBelow(b, last, COLS), false)

// A copy of the rows drops the breaks inside the address only.
const sel = rows.slice(0, last + 2).join('\n')
assert.equal(joinWrappedSelection(b, sel, 0, last + 1, COLS), [rows[0], rows[1], url, rows[last + 1]].join('\n'))

// An indented TUI (Claude Code, Codex): a margin on the right, the next rows indented.
const ind = '  see ' + 'https://example.com/a/very/long/path/to-something?with=query&and=more-things-here'
const tui = buffer([ind.slice(0, 37), '  ' + ind.slice(37, 72), '  ' + ind.slice(72), '', '  next line'])
const l2 = wrappedLinksAt(tui, 1, COLS)
assert.equal(l2.length, 1)
assert.equal(l2[0].text, ind.slice(6))
assert.deepEqual(l2[0].start, { col: 6, row: 0 })
assert.deepEqual(l2[0].end, { col: 2 + ind.slice(72).length - 1, row: 2 })

// Plain text that ends at the edge does not join the next row.
const prose = buffer(['This sentence happens to run right up to', 'the edge and goes on below it.'])
assert.equal(continuesBelow(prose, 0, COLS), false)
assert.equal(joinWrappedSelection(prose, 'This sentence happens to run right up to\nthe edge', 0, 1, COLS), 'This sentence happens to run right up to\nthe edge')
// A short row with an address does not join either (it ended there).
const short = buffer(['open https://example.com/x', 'next'])
assert.equal(continuesBelow(short, 0, COLS), false)
// A row xterm wrapped itself is its business (one line already).
const soft = buffer([url.slice(0, COLS), url.slice(COLS, 2 * COLS)], new Set([1]))
assert.equal(continuesBelow(soft, 0, COLS), false)
assert.equal(wrappedLinksAt(soft, 0, COLS).length, 0)
// Trailing sentence punctuation is not part of the address.
const dot = 'https://example.com/' + 'x'.repeat(30) + '/end.'
const pb = buffer([dot.slice(0, COLS), dot.slice(COLS)])
assert.equal(wrappedLinksAt(pb, 1, COLS)[0].text, dot.slice(0, -1))

// A triple click selects one row of the address: the whole address is copied (it was 84 characters of 443).
for (let y = first; y <= last; y++) {
  const rowText = b.getLine(y).translateToString(true)
  assert.equal(copiedSelection(b, rowText, y, y, COLS), url, `row ${y} selected whole`)
}
// The indented TUI rows: the first row keeps the words before the address.
assert.equal(copiedSelection(tui, tui.getLine(0).translateToString(true), 0, 0, COLS), 'see ' + ind.slice(6))
assert.equal(copiedSelection(tui, tui.getLine(1).translateToString(true), 1, 1, COLS), ind.slice(6))
// Part of a row is copied as selected; an address alone loses the blanks around it.
assert.equal(copiedSelection(b, url.slice(5, 12), first, first, COLS), url.slice(5, 12))
assert.equal(copiedSelection(short, '  https://example.com/x ', 0, 0, COLS), 'https://example.com/x')
assert.equal(copiedSelection(prose, 'This sentence', 0, 0, COLS), 'This sentence')

// Files in the text: whole on one row, over rows xterm wrapped, over rows a program broke.
const find = (text) => [...text.matchAll(/(?:sandbox:)?\/[\w./-]+/g)].map((m) => ({ index: m.index, text: m[0] }))
const one = buffer(['see sandbox:/root/work/test.txt ok'])
assert.deepEqual(pathLinksAt(one, 0, COLS, find), [{ text: 'sandbox:/root/work/test.txt', start: { col: 4, row: 0 }, end: { col: 30, row: 0 }, alt: [] }])
const long = '/home/alice/work/project/some/deep/folder/report.md'
const softRows = buffer([long.slice(0, COLS), long.slice(COLS) + ' end'], new Set([1]))
for (const y of [0, 1]) assert.equal(pathLinksAt(softRows, y, COLS, find)[0].text, long)
const broken = buffer(['  ' + long.slice(0, 36), '  ' + long.slice(36) + ' done'])
for (const y of [0, 1]) {
  const [l] = pathLinksAt(broken, y, COLS, find)
  assert.equal(l.text, long)
  assert.deepEqual(l.alt, [long.slice(0, 36)])
}
// A whole name at the edge, then text: the name alone, the joined reading second.
const full = buffer(['wrote to /home/alice/work/proj/notes.md', 'and more text here'])
const [w] = pathLinksAt(full, 0, COLS, find)
assert.equal(w.text, '/home/alice/work/proj/notes.md')
assert.deepEqual(w.alt, ['/home/alice/work/proj/notes.mdand'])
assert.equal(pathLinksAt(full, 1, COLS, find).length, 0)
console.log('termlinks OK')
