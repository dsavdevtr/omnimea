// Checks of src/textfile.ts: node scripts/textfile-test.mjs
import assert from 'node:assert/strict'
import { shown } from '../src/textfile.ts'

// One ending: shown as it is, nothing to save.
assert.deepEqual(shown('a\r\nb\r\n'), { content: 'a\r\nb\r\n', saved: 'a\r\nb\r\n', eol: '\r\n', bom: false })
assert.deepEqual(shown('a\nb'), { content: 'a\nb', saved: 'a\nb', eol: '\n', bom: false })
assert.deepEqual(shown(''), { content: '', saved: '', eol: '\n', bom: false })
// Mixed: the most common ending everywhere, unsaved (content differs from saved).
const mixed = shown('$a = @"\nx\n"@\r\nWrite-Host $a\r\n# end\r\n')
assert.equal(mixed.eol, '\r\n')
assert.equal(mixed.content, '$a = @"\r\nx\r\n"@\r\nWrite-Host $a\r\n# end\r\n')
assert.notEqual(mixed.content, mixed.saved)
assert.equal(shown('a\nb\nc\r\n').eol, '\n')
// BOM: not shown, remembered (save puts it back).
assert.deepEqual(shown('﻿x\r\n'), { content: 'x\r\n', saved: 'x\r\n', eol: '\r\n', bom: true })
console.log('textfile test: ok')
