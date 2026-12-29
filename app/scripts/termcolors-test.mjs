// Checks of src/termcolors.ts (Node 24 runs the TypeScript file as is): node scripts/termcolors-test.mjs
import assert from 'node:assert/strict'
import { Colorizer } from '../src/termcolors.ts'

const enc = (s) => new TextEncoder().encode(s)
const c = new Colorizer()
const feed = (s, plain = false) => c.feed(enc(s), plain)
const R = (w) => `\x1b[31m${w}\x1b[39m`
const G = (w) => `\x1b[32m${w}\x1b[39m`

assert.equal(feed('Job failed: permission denied\r\n'), `Job ${R('failed')}: permission ${R('denied')}\r\n`)
// The program's own colour is left alone until it resets it.
assert.equal(feed('\x1b[01;34mfailed_dir error\x1b[0m ok\r\n'), `\x1b[01;34mfailed_dir error\x1b[0m ${G('ok')}\r\n`)
// Never inside a sequence (a window title), even one cut between chunks.
assert.equal(feed('\x1b]0;error title\x07x'), '\x1b]0;error title\x07x')
assert.equal(feed('a \x1b[3') + feed('1mred error\x1b[0m done'), `a \x1b[31mred error\x1b[0m ${G('done')}`)
// Full-screen programs (vim, htop): untouched.
assert.equal(feed('vim error\r\n', true), 'vim error\r\n')
assert.equal(feed('\x1b[?1049hless: error\x1b[?1049l error'), `\x1b[?1049hless: error\x1b[?1049l ${R('error')}`)
assert.equal(feed('Active: active (running) since'), `Active: ${G('active (running)')} since`)
// A character cut between chunks.
const b = enc('ошибка error')
assert.equal(c.feed(b.slice(0, 3), false) + c.feed(b.slice(3), false), `ошибка ${R('error')}`)
assert.equal(feed('errorless okay'), 'errorless okay')
console.log('termcolors: ok')
