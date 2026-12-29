// Unit tests for src/quickactions.ts (Node 24 native TS).
import assert from 'node:assert/strict'
import { EXIT_MARKER, fenced, isQuickAction, outputOf, outputTail } from '../src/quickactions.ts'

const s = (tags) => ({ id: 'x', name: 'n', command: 'c', tags, dangerous: false })
assert.ok(isQuickAction(s(['quick'])) && isQuickAction(s(['ci', ' Quick '])))
assert.ok(!isQuickAction(s([])) && !isQuickAction(s(['quickly'])))

// Running: no marker yet, the whole capture is output.
assert.deepEqual(outputOf('building…\nstep 1\n'), { text: 'building…\nstep 1', exit: null })
// Done: output up to the marker, the shell prompt after it is dropped.
assert.deepEqual(outputOf(`ok 3 passed\n\n${EXIT_MARKER}0\r\nalice@host:~/p$ `), { text: 'ok 3 passed', exit: 0 })
assert.deepEqual(outputOf(`FAILED\n${EXIT_MARKER}101\n$ `), { text: 'FAILED', exit: 101 })
// The last marker wins; a marker without a number (e.g. the command echoing it) is not one.
assert.deepEqual(outputOf(`${EXIT_MARKER}0\nrerun\n${EXIT_MARKER}2\n`).exit, 2)
assert.equal(outputOf(`echo ${EXIT_MARKER}$x\n${EXIT_MARKER}$x\n`).exit, null)

// Long output keeps its end, where errors and summaries are.
const long = 'a'.repeat(5000) + 'END'
assert.ok(outputTail(long).endsWith('END') && outputTail(long).startsWith('…\n') && outputTail(long).length < 4100)
assert.equal(outputTail('short'), 'short')

// Backticks inside output cannot close the fence early.
assert.equal(fenced('x'), '```\nx\n```')
assert.equal(fenced('a ```` b'), '`````\na ```` b\n`````')

console.log('quickactions-test: ok')
