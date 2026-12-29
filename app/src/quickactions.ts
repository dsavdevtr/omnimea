// Quick Actions (pure helpers, unit-tested in scripts/agent-test.mjs): which snippets are buttons in
// the agent chat, how a run's output is read, and the prompt that hands a result to the agent.
import type { SnippetView } from './api'

/** tmux session holding Quick Action windows (`crates/sb-core/src/quick.rs`). */
export const QUICK_SESSION = 'omnimea-actions'
/** The snippet tag that turns a snippet into a Quick Action button (no extra vault field needed). */
export const QUICK_TAG = 'quick'
/** Printed by the host-side wrapper after the command (`crates/sb-core/src/quick.rs`). */
export const EXIT_MARKER = '__OMNIMEA_ACTION_EXIT__='
const MAX_PROMPT_OUTPUT = 4000

export const isQuickAction = (s: SnippetView) => s.tags.some((x) => x.trim().toLowerCase() === QUICK_TAG)

/** Output up to the exit marker (the shell prompt after it is dropped) and the exit status, if done. */
export function outputOf(content: string): { text: string; exit: number | null } {
  const lines = content.replace(/\r/g, '').split('\n')
  let at = -1
  for (let i = lines.length - 1; i >= 0; i--) {
    const l = lines[i].trim()
    if (l.startsWith(EXIT_MARKER) && /^-?\d+$/.test(l.slice(EXIT_MARKER.length))) {
      at = i
      break
    }
  }
  const body = at >= 0 ? lines.slice(0, at) : lines
  return { text: body.join('\n').replace(/\s+$/, ''), exit: at >= 0 ? Number(lines[at].trim().slice(EXIT_MARKER.length)) : null }
}

/** Output for a prompt: long output keeps its end (where errors and summaries are). */
export const outputTail = (output: string) => (output.length > MAX_PROMPT_OUTPUT ? '…\n' + output.slice(-MAX_PROMPT_OUTPUT) : output)

/** Fenced block that cannot be closed early by backticks inside the output. */
export function fenced(text: string): string {
  const longest = Math.max(2, ...[...text.matchAll(/`+/g)].map((m) => m[0].length))
  const fence = '`'.repeat(longest + 1)
  return `${fence}\n${text}\n${fence}`
}
