import { svelte } from '@sveltejs/vite-plugin-svelte'
import { execSync } from 'node:child_process'
import { readFileSync } from 'node:fs'
import { defineConfig } from 'vite'

// `vite preview` (the UI tests) sends the app's own CSP from tauri.conf.json, so the tests meet what
// the WebView enforces: a blob: thumbnail once passed in the browser and was blocked in the app.
const tauri = JSON.parse(readFileSync(new URL('./src-tauri/tauri.conf.json', import.meta.url), 'utf8'))

/** Which build this is: several builds share a version, so the commit and date tell them apart (two
 *  devices with builds of different days once started two agents on one conversation). The Windows
 *  build gets it in OMNIMEA_BUILD (it builds from an archive, with no git). */
function build() {
  if (process.env.OMNIMEA_BUILD) return process.env.OMNIMEA_BUILD
  try {
    const at = execSync('git log -1 --format=%h·%cs', { encoding: 'utf8' }).trim()
    const dirty = execSync('git status --porcelain --untracked-files=no', { encoding: 'utf8' }).trim() ? '+' : ''
    return at + dirty
  } catch {
    return 'dev'
  }
}

// Relative base: the build works from any folder (preview server, Tauri).
export default defineConfig({
  plugins: [svelte()],
  base: './',
  define: { __OMNIMEA_BUILD__: JSON.stringify(build()), __OMNIMEA_VERSION__: JSON.stringify(tauri.version) },
  preview: { headers: { 'Content-Security-Policy': tauri.app.security.csp } },
})
