// Licences of everything the app ships, for Settings → About: node scripts/licenses.mjs
// Writes src/licenses.txt from the locked versions (Cargo.lock, pnpm-lock.yaml). Run it after a
// change of dependencies; `--check` only tells whether the file is up to date.
import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const app = join(dirname(fileURLToPath(import.meta.url)), '..')
const out = join(app, 'src/licenses.txt')
const run = (cmd, args, cwd) => execFileSync(cmd, args, { cwd, encoding: 'utf8', maxBuffer: 1 << 28 })

/** Licence and notice files of a package's folder. A choice of licences is taken as the permissive
 *  one with a copyright line, so the general Apache text is not repeated for each package. */
function texts(dir) {
  const files = existsSync(dir) ? readdirSync(dir).filter((f) => /^(licen[sc]e|copying|notice|unlicense|ofl)/i.test(f) && !/\.(rs|js|ts|json|html)$/i.test(f)) : []
  const mit = files.filter((f) => /mit|isc|bsd|zlib/i.test(f))
  const picked = mit.length ? [...mit, ...files.filter((f) => /^notice/i.test(f))] : files
  return picked.flatMap((f) => {
    try {
      return [readFileSync(join(dir, f), 'utf8')]
    } catch {
      return [] // a folder of licences (LICENSES/)
    }
  })
}

const packages = []

// Rust: what the app and the CLI link on any platform; not build tools, not tests.
const meta = JSON.parse(run('cargo', ['metadata', '--format-version', '1', '--locked'], join(app, '..')))
const byId = new Map(meta.packages.map((p) => [p.id, p]))
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]))
const seen = new Set()
const queue = meta.packages.filter((p) => ['omnimea', 'sbvault-cli'].includes(p.name) && !p.source).map((p) => p.id)
while (queue.length) {
  const id = queue.pop()
  if (seen.has(id)) continue
  seen.add(id)
  const p = byId.get(id)
  const macro = p.targets.some((t) => t.kind.includes('proc-macro'))
  if (macro) continue
  if (p.source) packages.push({ name: p.name, version: p.version, license: p.license ?? 'see its files', url: p.repository ?? `https://crates.io/crates/${p.name}`, texts: texts(dirname(p.manifest_path)) })
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) queue.push(d.pkg)
}

// The interface: packages bundled by Vite.
const npm = JSON.parse(run('pnpm', ['licenses', 'list', '--prod', '--json'], app))
for (const [license, list] of Object.entries(npm))
  for (const p of list) packages.push({ name: p.name, version: p.versions.join(', '), license, url: p.homepage ?? `https://www.npmjs.com/package/${p.name}`, texts: texts(p.paths[0]) })

packages.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1))

// One copy of each text, under the packages it covers.
const groups = new Map()
const bare = []
for (const p of packages) {
  if (!p.texts.length) bare.push(p)
  for (const text of p.texts) {
    const clean = text.replace(/\r/g, '').replace(/[ \t]+$/gm, '').trim()
    const key = clean.replace(/\s+/g, ' ')
    if (!groups.has(key)) groups.set(key, { text: clean, of: [] })
    groups.get(key).of.push(`${p.name} ${p.version}`)
  }
}

const line = '='.repeat(78)
const result = `Omnimea uses the open-source software below. Thank you to its authors.

Omnimea itself: GPL-3.0-or-later (LICENSE), with an additional permission for app stores
(LICENSE-EXCEPTION.md). Source code: https://github.com/dsavdevtr/omnimea

${line}
Packages (${packages.length})
${line}
${packages.map((p) => `${p.name} ${p.version} — ${p.license} — ${p.url}`).join('\n')}

Android also ships AndroidX, Material Components and the Kotlin standard library (Apache-2.0),
Windows the WebView2 loader (Microsoft, BSD-3-Clause).
Source code of the MPL-2.0 packages: the addresses above, unchanged.

Packages whose archive has no licence file of its own; the licence named above applies:
${bare.map((p) => `${p.name} ${p.version}`).join(', ') || 'none'}

${[...groups.values()].map((g) => `${line}\n${[...new Set(g.of)].join(', ')}\n${line}\n${g.text}\n`).join('\n')}`

if (process.argv.includes('--check')) {
  const same = existsSync(out) && readFileSync(out, 'utf8') === result
  console.log(same ? 'licenses.txt is up to date' : 'licenses.txt is out of date: node scripts/licenses.mjs')
  process.exit(same ? 0 : 1)
}
writeFileSync(out, result)
console.log(`${packages.length} packages, ${groups.size} texts, ${Math.round(result.length / 1024)} KB; without a file: ${bare.length}`)
