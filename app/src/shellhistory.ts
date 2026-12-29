// The shell's own history files (bash, zsh, fish, PowerShell): commands typed before Omnimea,
// for the terminal's hints and the history panel. Read when a terminal opens, kept in memory
// only (never written to the vault: such files may hold what the user would not keep there).

/** On a server, relative to the home folder. */
export const historyFiles = ['.bash_history', '.zsh_history', '.local/share/fish/fish_history']

/** The commands in a history file's text, oldest first, without repeats (the last one stays), at most `max`. */
export function parseHistory(name: string, text: string, max = 1000): string[] {
  const lines = text.split(/\r?\n/)
  let commands: string[]
  if (name.endsWith('fish_history')) {
    // "- cmd: ls -la" then "  when: 1700000000"
    commands = lines.filter((l) => l.startsWith('- cmd: ')).map((l) => l.slice(7).replace(/\\n/g, ' ').replace(/\\\\/g, '\\'))
  } else {
    // zsh's extended form ": 1700000000:0;ls -la"; bash's timestamps "#1700000000" on their own line.
    commands = lines.filter((l) => !/^#\d+$/.test(l)).map((l) => l.replace(/^: \d+:\d+;/, ''))
  }
  const seen = new Set<string>()
  const out: string[] = []
  for (let i = commands.length - 1; i >= 0 && out.length < max; i--) {
    const c = commands[i].trim()
    if (!c || c.length > 1000 || seen.has(c)) continue
    seen.add(c)
    out.push(c)
  }
  return out.reverse()
}
