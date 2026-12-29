// Checks of src/shellhistory.ts: node scripts/shellhistory-test.mjs
import assert from 'node:assert/strict'
import { parseHistory } from '../src/shellhistory.ts'

assert.deepEqual(parseHistory('.bash_history', 'ls\n#1700000000\ncd /etc\n\nls\n  \n'), ['cd /etc', 'ls'])
assert.deepEqual(parseHistory('.zsh_history', ': 1700000000:0;git status\n: 1700000001:3;docker ps\n'), ['git status', 'docker ps'])
assert.deepEqual(
  parseHistory('.local/share/fish/fish_history', '- cmd: echo a\\nb\n  when: 1700000000\n- cmd: ls\n  when: 1700000001\n'),
  ['echo a b', 'ls'],
)
assert.deepEqual(parseHistory('ConsoleHost_history.txt', 'Get-Process\r\ndir\r\nGet-Process\r\n'), ['dir', 'Get-Process'])
assert.deepEqual(parseHistory('.bash_history', 'a\nb\nc\nd\n', 2), ['c', 'd'])
console.log('shellhistory: ok')
