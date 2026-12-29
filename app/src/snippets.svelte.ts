// Running a snippet in the active session: ask for its {{variables}}, then type it in.
import type { SnippetView } from './api'

export const running = $state({ snippet: null as SnippetView | null })

/** Bumped after a snippet is saved or deleted, so open views (Quick Actions) reload the list. */
export const snippetsChanged = $state({ version: 0 })

/** `{{name}}` placeholders, each once, in order of appearance. */
export const variables = (command: string) => [...new Set([...command.matchAll(/\{\{\s*([\w-]+)\s*\}\}/g)].map((m) => m[1]))]

/** Unfilled ones stay visible as {{name}}. */
export const fill = (command: string, values: Record<string, string>) =>
  command.replace(/\{\{\s*([\w-]+)\s*\}\}/g, (all, name: string) => values[name] || all)

export function runSnippet(s: SnippetView) {
  running.snippet = s
}
