// Checks of src/textmode.ts (Node 24 runs the TypeScript file as is): node scripts/textmode-test.mjs
import assert from 'node:assert/strict'
import { StringStream } from '@codemirror/language'
import { text } from '../src/textmode.ts'

// [token text, style] for each styled token of the lines, the state carried between lines.
function tokens(...lines) {
  const state = text.startState(2)
  const out = []
  for (const line of lines) {
    const s = new StringStream(line, 2, 2)
    while (!s.eol()) {
      const style = text.token(s, state)
      assert.ok(s.pos > s.start, `no progress at ${s.pos} in ${JSON.stringify(line)}`)
      if (style) out.push([s.current(), style])
      s.start = s.pos
    }
  }
  return out
}

assert.deepEqual(tokens('# Title'), [['# Title', 'heading']])
assert.deepEqual(tokens('- item with `code`'), [['- ', 'list'], ['`code`', 'monospace']])
assert.deepEqual(tokens('```', 'rm -rf / error', '```', 'ok'), [['```', 'meta'], ['rm -rf / error', 'monospace'], ['```', 'meta'], ['ok', 'inserted']])
assert.deepEqual(tokens('2026-12-04 10:06:01 ERROR connection refused'), [
  ['2026-12-04 10:06:01', 'number'], ['ERROR', 'invalid'], ['refused', 'invalid'],
])
assert.deepEqual(tokens('warning: disk 91% on 203.0.113.11:22'), [['warning', 'atom'], ['91%', 'number'], ['203.0.113.11:22', 'number']])
assert.deepEqual(tokens('see https://example.org/a?b=1 and **this**'), [['https://example.org/a?b=1', 'url'], ['**this**', 'strong']])
// Inside a word, not a word: no colour.
assert.deepEqual(tokens('terror okay v2'), [])
assert.deepEqual(tokens('nginx: active (running) since'), [['active (running)', 'inserted']])
assert.deepEqual(tokens('> quoted error'), [['> quoted error', 'quote']])
console.log('textmode: ok')
