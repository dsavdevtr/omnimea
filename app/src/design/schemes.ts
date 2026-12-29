// Terminal colour schemes. "shellbridge" (shown as Omnimea) follows the app theme and accent (tokens.json); the
// others are the published palettes of their projects, all under the MIT licence:
// Dracula (draculatheme.com), Nord (nordtheme.com), Solarized (Ethan Schoonover),
// Gruvbox (Pavel Pertsev), Catppuccin Mocha (catppuccin.com), One Dark (Atom),
// Tokyo Night (enkia). Only the colour values are used.
import { terminalTheme, type Accent, type Theme } from './tokens'

type Colors = Record<string, string>

const ansi = (names: string) => names.split(' ')
const order = ansi('black red green yellow blue magenta cyan white brightBlack brightRed brightGreen brightYellow brightBlue brightMagenta brightCyan brightWhite')

/** background, foreground, cursor, selection, then the 16 ANSI colours in order. */
function scheme(bg: string, fg: string, cursor: string, selection: string, colors: string): Colors {
  const out: Colors = { background: bg, foreground: fg, cursor, cursorAccent: bg, selectionBackground: selection }
  ansi(colors).forEach((c, i) => (out[order[i]] = c))
  return out
}

export const schemes: Record<string, { name: string; colors?: Colors }> = {
  shellbridge: { name: 'Omnimea' },
  // The clean white theme as a scheme of its own: white whatever the app theme (tokens.json, terminal.white).
  'omnimea-white': {
    name: 'Omnimea White',
    colors: scheme('#FFFFFF', '#16181D', '#1A56BF', '#CFE0FF', '#16181D #B4232C #0E7445 #7A5500 #1A56BF #8A35B5 #0A6E63 #5B616C #5F6673 #A3131C #0B6339 #664700 #1749A3 #742A99 #085C53 #3A3F48'),
  },
  dracula: {
    name: 'Dracula',
    colors: scheme('#282A36', '#F8F8F2', '#F8F8F2', '#44475A', '#21222C #FF5555 #50FA7B #F1FA8C #BD93F9 #FF79C6 #8BE9FD #F8F8F2 #6272A4 #FF6E6E #69FF94 #FFFFA5 #D6ACFF #FF92DF #A4FFFF #FFFFFF'),
  },
  nord: {
    name: 'Nord',
    colors: scheme('#2E3440', '#D8DEE9', '#D8DEE9', '#434C5E', '#3B4252 #BF616A #A3BE8C #EBCB8B #81A1C1 #B48EAD #88C0D0 #E5E9F0 #4C566A #BF616A #A3BE8C #EBCB8B #81A1C1 #B48EAD #8FBCBB #ECEFF4'),
  },
  // Solarized puts its greys into the bright colours: today's programs print bright green or blue and
  // got grey. The bright ones are the same hues here.
  'solarized-dark': {
    name: 'Solarized Dark',
    colors: scheme('#002B36', '#839496', '#93A1A1', '#073642', '#073642 #DC322F #859900 #B58900 #268BD2 #D33682 #2AA198 #EEE8D5 #586E75 #CB4B16 #859900 #B58900 #268BD2 #6C71C4 #2AA198 #FDF6E3'),
  },
  'solarized-light': {
    name: 'Solarized Light',
    colors: scheme('#FDF6E3', '#657B83', '#586E75', '#EEE8D5', '#073642 #DC322F #859900 #B58900 #268BD2 #D33682 #2AA198 #EEE8D5 #93A1A1 #CB4B16 #859900 #B58900 #268BD2 #6C71C4 #2AA198 #FDF6E3'),
  },
  gruvbox: {
    name: 'Gruvbox Dark',
    colors: scheme('#282828', '#EBDBB2', '#EBDBB2', '#504945', '#282828 #CC241D #98971A #D79921 #458588 #B16286 #689D6A #A89984 #928374 #FB4934 #B8BB26 #FABD2F #83A598 #D3869B #8EC07C #EBDBB2'),
  },
  catppuccin: {
    name: 'Catppuccin Mocha',
    colors: scheme('#1E1E2E', '#CDD6F4', '#F5E0DC', '#585B70', '#45475A #F38BA8 #A6E3A1 #F9E2AF #89B4FA #F5C2E7 #94E2D5 #BAC2DE #585B70 #F38BA8 #A6E3A1 #F9E2AF #89B4FA #F5C2E7 #94E2D5 #A6ADC8'),
  },
  'one-dark': {
    name: 'One Dark',
    colors: scheme('#282C34', '#ABB2BF', '#528BFF', '#3E4451', '#282C34 #E06C75 #98C379 #E5C07B #61AFEF #C678DD #56B6C2 #ABB2BF #5C6370 #E06C75 #98C379 #E5C07B #61AFEF #C678DD #56B6C2 #FFFFFF'),
  },
  'tokyo-night': {
    name: 'Tokyo Night',
    colors: scheme('#1A1B26', '#C0CAF5', '#C0CAF5', '#33467C', '#15161E #F7768E #9ECE6A #E0AF68 #7AA2F7 #BB9AF7 #7DCFFF #A9B1D6 #414868 #F7768E #9ECE6A #E0AF68 #7AA2F7 #BB9AF7 #7DCFFF #C0CAF5'),
  },
}

/** The xterm theme of a scheme id (unknown ids, e.g. from a newer version, fall back to ours). */
export function schemeColors(id: string | null | undefined, theme: Theme, accent: Accent): Colors {
  return (id && schemes[id]?.colors) || terminalTheme(theme, accent)
}

/** The least contrast a program's colours are pulled to: WCAG AA on our own schemes, less on the
 *  published ones, whose own colours stay as their authors made them. */
export function minimumContrast(id: string | null | undefined): number {
  return id && schemes[id]?.colors && id !== 'omnimea-white' ? 3 : 4.5
}
