/**
 * A text file as the editor shows it: without a BOM, with one line ending, the file's most common
 * (CodeMirror splits lines by one separator). `saved` is the file's own text, so a mixed file is
 * unsaved from the start: saving writes the one ending.
 */
export function shown(raw: string): { content: string; saved: string; eol: '\n' | '\r\n'; bom: boolean } {
  const bom = raw.startsWith('\ufeff')
  const text = bom ? raw.slice(1) : raw
  const crlf = text.split('\r\n').length - 1
  const eol = crlf > text.split('\n').length - 1 - crlf ? '\r\n' : '\n'
  return { content: text.replace(/\r?\n/g, eol), saved: text, eol, bom }
}
