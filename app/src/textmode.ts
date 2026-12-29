// Plain text, Markdown and logs in the editor: headings, lists, quotes, code, links and emphasis
// (Markdown), and in any text the words the terminal colours (error, warning, ok), numbers,
// dates, times, IP addresses, URLs and quoted strings.
import type { StreamParser } from '@codemirror/language'
import { GREEN, RED, YELLOW } from './termcolors.ts'

interface State {
  /** Inside a ``` fenced block. */
  fence: boolean
}

// Sticky (y) copies: matched at the stream's position only.
const sticky = (re: RegExp) => new RegExp(re.source, re.flags.replace('g', '') + 'y')
const words: [RegExp, string][] = [
  [sticky(RED), 'invalid'],
  [sticky(YELLOW), 'atom'],
  [sticky(GREEN), 'inserted'],
]
const URL = /^[a-z][a-z0-9+.-]*:\/\/[^\s<>()"'`]+/i
const DATE = /^\d{4}-\d{2}-\d{2}(?:[T ]\d{2}:\d{2}(?::\d{2}(?:[.,]\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?)?|^\d{2}:\d{2}:\d{2}(?:[.,]\d+)?/
const IP = /^\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?(?:\/\d{1,2})?/
const NUMBER = /^(?:0x[0-9a-f]+|\d+(?:\.\d+)?)(?:%|(?:[kmgt]i?b?|ms|s)?\b)/i

export const text: StreamParser<State> = {
  name: 'text',
  startState: () => ({ fence: false }),
  copyState: (s) => ({ ...s }),
  token(stream, state) {
    if (stream.sol() && stream.match(/^\s*(```|~~~)/)) {
      state.fence = !state.fence
      stream.skipToEnd()
      return 'meta'
    }
    if (state.fence) {
      stream.skipToEnd()
      return 'monospace'
    }
    if (stream.sol()) {
      if (stream.match(/^#{1,6}\s.*/)) return 'heading'
      if (stream.match(/^\s*>.*/)) return 'quote'
      if (stream.match(/^\s*(?:[-*+]|\d+[.)])\s/)) return 'list'
      if (stream.match(/^\s*(?:[-*_]\s*){3,}$/)) return 'meta'
    }
    if (stream.match(/^`[^`]+`/)) return 'monospace'
    if (stream.match(/^\*\*[^*]+\*\*|^__[^_]+__/)) return 'strong'
    if (stream.match(/^\[[^\]]+\]\([^)]+\)/)) return 'link'
    if (stream.match(URL)) return 'url'
    // Words start only after a non-word character: "terror" is not an error.
    const before = stream.pos > 0 ? stream.string[stream.pos - 1] : ' '
    if (!/\w/.test(before)) {
      for (const [re, style] of words) {
        re.lastIndex = stream.pos
        const m = re.exec(stream.string)
        if (m) {
          stream.pos += m[0].length
          return style
        }
      }
      if (stream.match(DATE) || stream.match(IP)) return 'number'
      if (stream.match(NUMBER)) return 'number'
      if (stream.match(/^"(?:[^"\\]|\\.)*"/)) return 'string'
    }
    if (stream.match(/^\w+/)) return null
    stream.next()
    return null
  },
}
