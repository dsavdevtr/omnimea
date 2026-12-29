// Terminal output: words like "error", "warning" and "active (running)" coloured, so they stand out
// in logs and service status. Only plain text is touched: never inside an escape sequence, never
// while the program has a colour of its own on, never on the full-screen (alternate) screen.

export const RED = /\b(errors?|failed|failure|fatal|denied|refused|critical|panic|exception|unreachable|timed out|segfault|not found)\b/gi
export const YELLOW = /\b(warn(?:ing)?s?|deprecated)\b/gi
export const GREEN = /\b(ok|success(?:ful(?:ly)?)?|succeeded|passed|done)\b|\bactive \(running\)/gi

/** One per terminal: carries a sequence or a character cut between two chunks. */
export class Colorizer {
  private decoder = new TextDecoder()
  private carry = ''
  /** The program set a colour of its own (SGR) and has not reset it yet. */
  private colored = false
  /** The full-screen (alternate) screen is on: vim, htop, less. */
  private alt = false

  /** The chunk as text to write, with the words coloured unless `plain`. */
  feed(bytes: Uint8Array, plain: boolean): string {
    let s = this.carry + this.decoder.decode(bytes, { stream: true })
    this.carry = ''
    let out = ''
    let i = 0
    while (i < s.length) {
      const esc = s.indexOf('\x1b', i)
      const text = esc < 0 ? s.slice(i) : s.slice(i, esc)
      out += plain || this.colored || this.alt ? text : paint(text)
      if (esc < 0) break
      const end = sequenceEnd(s, esc)
      if (end < 0) {
        this.carry = s.slice(esc) // finished by the next chunk
        if (this.carry.length > 4096) (out += this.carry), (this.carry = '') // not a sequence after all
        break
      }
      const seq = s.slice(esc, end)
      // SGR: a reset (0, empty, or default foreground 39) ends the program's own colour.
      if (/^\x1b\[[0-9;:]*m$/.test(seq)) this.colored = !/^\x1b\[((0|39|49);?)*m$/.test(seq)
      else if (/^\x1b\[\?(1049|1047|47)[hl]$/.test(seq)) this.alt = seq.endsWith('h')
      out += seq
      i = end
    }
    return out
  }
}

/** Where the escape sequence starting at `at` ends (exclusive); -1 when it is cut off. */
function sequenceEnd(s: string, at: number): number {
  const kind = s[at + 1]
  if (kind === undefined) return -1
  if (kind === '[') {
    for (let j = at + 2; j < s.length; j++) if (s.charCodeAt(j) >= 0x40 && s.charCodeAt(j) <= 0x7e) return j + 1
    return -1
  }
  if (kind === ']' || kind === 'P' || kind === '_' || kind === '^') {
    // OSC / DCS / APC / PM: up to BEL or ESC \
    for (let j = at + 2; j < s.length; j++) {
      if (s[j] === '\x07') return j + 1
      if (s[j] !== '\x1b') continue
      if (j + 1 >= s.length) return -1
      return s[j + 1] === '\\' ? j + 2 : j // another sequence starts: this one ends here
    }
    return -1
  }
  if (kind === '(' || kind === ')' || kind === '#') return at + 3 <= s.length ? at + 3 : -1
  return at + 2
}

function paint(text: string): string {
  if (!/[a-z]/i.test(text)) return text
  return text
    .replace(RED, '\x1b[31m$&\x1b[39m')
    .replace(YELLOW, '\x1b[33m$&\x1b[39m')
    .replace(GREEN, '\x1b[32m$&\x1b[39m')
}
