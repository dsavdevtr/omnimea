// Addresses a program wrapped itself. Agents' screens (agy's sign-in link, Claude Code, Codex) break
// a long URL into rows with real line ends, so the terminal sees separate lines: a click opened only
// the first row and a copy carried line breaks. Rows are read as one address when a row runs to the
// right edge with a URL and the next row goes on with URL characters (indented at most a little).

/** The part of an xterm buffer line read here. */
export interface RowLike {
  readonly isWrapped: boolean
  readonly length: number
  translateToString(trimRight?: boolean, startColumn?: number, endColumn?: number): string
  getCell(x: number): { getChars(): string; getWidth(): number } | undefined
}
export interface BufferLike {
  readonly length: number
  getLine(y: number): RowLike | undefined
}

/** Characters an address is made of (RFC 3986, plus `%`). */
const URL_CHARS = /^[A-Za-z0-9\-._~:/?#[\]@!$&'()*+,;=%]+$/
/** A row this close to the right edge counts as full (a TUI keeps a margin of its own). */
const EDGE = 8
/** The next row may be indented this much (a TUI's padding). */
const INDENT = 8
/** At most this many rows make one address. */
const MAX_ROWS = 24

/** The cells of a row with what each holds, wide characters once (their second cell is skipped). */
function cells(row: RowLike, cols: number): { text: string; col: number }[] {
  const out: { text: string; col: number }[] = []
  for (let x = 0; x < Math.min(cols, row.length); x++) {
    const c = row.getCell(x)
    if (!c) break
    if (c.getWidth() === 0) continue
    out.push({ text: c.getChars() || ' ', col: x })
  }
  while (out.length && out[out.length - 1].text === ' ') out.pop()
  return out
}

/** The last word of row `y` is (the start or a part of) an address that goes on in row `y + 1`. */
export function continuesBelow(b: BufferLike, y: number, cols: number): boolean {
  // A row that is nothing but address characters is the middle of an address begun higher up:
  // the rows above are checked in turn.
  for (let r = y; r >= 0 && y - r < MAX_ROWS; r--) {
    const a = b.getLine(r)
    const next = b.getLine(r + 1)
    if (!a || !next || next.isWrapped) return false
    const cs = cells(a, cols)
    if (!cs.length || cs[cs.length - 1].col < cols - EDGE) return false
    const below = /^( *)(\S+)/.exec(next.translateToString(true))
    if (!below || below[1].length > INDENT || !URL_CHARS.test(below[2])) return false
    const text = a.translateToString(true)
    const word = /(\S+)$/.exec(text)?.[1] ?? ''
    if (!URL_CHARS.test(word)) return false
    if (/https?:\/\//i.test(word)) return true
    if (word !== text.trimStart()) return false
  }
  return false
}

/** The rows `[first, last]` that one wrapped address around row `y` spans (`first === last`: none). */
export function wrappedGroup(b: BufferLike, y: number, cols: number): [number, number] {
  let first = y
  while (first > 0 && y - first < MAX_ROWS && continuesBelow(b, first - 1, cols)) first--
  let last = y
  while (last - first < MAX_ROWS && continuesBelow(b, last, cols)) last++
  return [first, last]
}

export interface WrappedLink {
  text: string
  /** 0-based buffer cells, `end` inclusive. */
  start: { col: number; row: number }
  end: { col: number; row: number }
}

/** Addresses spread over more than one row of a wrapped group that touches row `y`. */
export function wrappedLinksAt(b: BufferLike, y: number, cols: number): WrappedLink[] {
  const [first, last] = wrappedGroup(b, y, cols)
  if (first === last) return []
  let text = ''
  const at: { col: number; row: number }[] = []
  for (let r = first; r <= last; r++) {
    const row = b.getLine(r)
    if (!row) return []
    let cs = cells(row, cols)
    // The next rows' indentation is a TUI's padding, not part of the address.
    if (r > first) while (cs.length && cs[0].text === ' ') cs = cs.slice(1)
    for (const c of cs) {
      for (let i = 0; i < c.text.length; i++) at.push({ col: c.col, row: r })
      text += c.text
    }
  }
  const links: WrappedLink[] = []
  for (const m of text.matchAll(/https?:\/\/[^\s"'<>`]+/gi)) {
    let url = m[0]
    // Sentence punctuation after an address is not part of it.
    url = url.replace(/[.,;:!?]+$/, '')
    if (url.length < 10) continue
    const s = at[m.index]
    const e = at[m.index + url.length - 1]
    if (!s || !e || s.row === e.row) continue
    if (y < s.row || y > e.row) continue
    links.push({ text: url, start: s, end: e })
  }
  return links
}

export interface PathLink extends WrappedLink {
  /** How else the path may read: a TUI's rows joined, or only the first of them. */
  alt: string[]
}

const PATH_CHARS = /^[\p{L}\p{N}\p{M}._\/@~=+%:#-]+$/u
const FINISHED = /\.[A-Za-z][A-Za-z0-9]{0,9}(?::\d+)*$/

/** Whether the path that ends row `y` goes on in row `y + 1`: `joined` in all likelihood, `maybe` when
 *  it is a whole name already (the next row may be just text), null when nothing goes on. */
function pathGoesOn(b: BufferLike, y: number, cols: number): 'joined' | 'maybe' | null {
  let ends = ''
  for (let r = y; r >= 0 && y - r < MAX_ROWS; r--) {
    const a = b.getLine(r)
    const next = b.getLine(r + 1)
    if (!a || !next || next.isWrapped) return null
    const cs = cells(a, cols)
    if (!cs.length || cs[cs.length - 1].col < cols - EDGE) return null
    const below = /^( *)(\S+)/.exec(next.translateToString(true))
    if (!below || below[1].length > INDENT || !PATH_CHARS.test(below[2].replace(/[),;!?'"`»]+$/, ''))) return null
    const text = a.translateToString(true)
    const word = (/(\S+)$/.exec(text)?.[1] ?? '').replace(/^[('"`«[]+/, '')
    if (!PATH_CHARS.test(word) || /^https?:/i.test(word)) return null
    ends ||= word
    if (word.includes('/')) return FINISHED.test(ends) ? 'maybe' : 'joined'
    if (word !== text.trimStart()) return null
  }
  return null
}

/** The file paths on row `y` (0-based), whole when xterm or a program broke them into rows. `find`
 *  finds the paths in a text (agent/parser.ts `findPaths`). */
export function pathLinksAt(b: BufferLike, y: number, cols: number, find: (text: string) => { index: number; text: string }[]): PathLink[] {
  const linked = (r: number) => !!b.getLine(r + 1)?.isWrapped || pathGoesOn(b, r, cols) !== null
  let first = y
  while (first > 0 && y - first < MAX_ROWS && linked(first - 1)) first--
  let last = y
  while (last - first < MAX_ROWS && linked(last)) last++
  let text = ''
  const at: { col: number; row: number }[] = []
  /** Where in `text` a program's own line end was dropped, or (`maybe`) kept with what follows it. */
  const cuts: number[] = []
  const breaks = new Map<number, string>()
  for (let r = first; r <= last; r++) {
    const row = b.getLine(r)
    if (!row) return []
    let cs = cells(row, cols)
    if (r > first && !row.isWrapped) {
      while (cs.length && cs[0].text === ' ') cs = cs.slice(1)
      if (pathGoesOn(b, r - 1, cols) === 'maybe') {
        breaks.set(text.length, /^\S*/.exec(cs.map((c) => c.text).join(''))![0].replace(/[.,;:!?)\]'"`»]+$/, ''))
        text += '\n'
        at.push({ col: 0, row: r })
      } else cuts.push(text.length)
    }
    // A row xterm wrapped is full: blanks at its end are the text's own.
    if (b.getLine(r + 1)?.isWrapped) for (let x = cs.length ? cs[cs.length - 1].col + 1 : 0; x < cols; x++) cs.push({ text: ' ', col: x })
    for (const c of cs) {
      for (let i = 0; i < c.text.length; i++) at.push({ col: c.col, row: r })
      text += c.text
    }
  }
  const links: PathLink[] = []
  for (const m of find(text)) {
    const start = at[m.index]
    const stop = m.index + m.text.length
    const end = at[stop - 1]
    if (!start || !end || y < start.row || y > end.row) continue
    const alt = cuts.filter((c) => c > m.index && c < stop).map((c) => text.slice(m.index, c))
    const more = breaks.get(stop)
    if (more) alt.push(m.text + more)
    links.push({ text: m.text, start, end, alt })
  }
  return links
}

/**
 * The selected text with the line breaks inside wrapped addresses dropped. `text` is xterm's own
 * selection (rows joined by `\n`, soft-wrapped rows already without one); `startRow` is the
 * buffer row the selection begins at, `endRow` the one it ends at.
 */
export function joinWrappedSelection(b: BufferLike, text: string, startRow: number, endRow: number, cols: number): string {
  const lines = text.split('\n')
  if (lines.length < 2) return text
  // The buffer row each line of the selection ends at (soft-wrapped rows belong to one line).
  const ends: number[] = []
  let r = startRow
  for (let i = 0; i < lines.length; i++) {
    while (r < endRow && b.getLine(r + 1)?.isWrapped) r++
    ends.push(r)
    r++
  }
  if (ends[ends.length - 1] !== endRow) return text
  let out = lines[0]
  for (let i = 1; i < lines.length; i++) {
    out += continuesBelow(b, ends[i - 1], cols) ? lines[i].replace(/^ {0,8}/, '') : `\n${lines[i]}`
  }
  return out
}

/** What a selection copies: an address a program wrapped joined (`joinWrappedSelection`); one of
 *  its rows selected whole (a triple click selects one row) gives the whole address; an address
 *  alone loses the blanks around it (`agy acp --login` indents its link). Checked on Windows 11: a
 *  triple click copied 84 of 443 characters, a drag two leading blanks (2026-12-17). */
export function copiedSelection(b: BufferLike, text: string, startRow: number, endRow: number, cols: number): string {
  let out = joinWrappedSelection(b, text, startRow, endRow, cols)
  if (startRow === endRow && !out.includes('\n')) {
    const row = b.getLine(startRow)?.translateToString(true) ?? ''
    if (out.trim() && out.trim() === row.trim()) {
      const link = wrappedLinksAt(b, startRow, cols)[0]
      if (link) out = link.start.row === startRow ? row.slice(0, link.start.col).trimStart() + link.text : link.text
    }
  }
  const t = out.trim()
  return /^https?:\/\/\S+$/i.test(t) ? t : out
}
