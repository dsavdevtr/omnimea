<!-- Remote file editor (CodeMirror 6): saves only over the version it opened, sudo when the login
     cannot write, never loses edits without asking. -->
<script lang="ts">
  import Secret from '../components/Secret.svelte'
  import { completeAnyWord, completeFromList, type CompletionSource } from '@codemirror/autocomplete'
  import { HighlightStyle, StreamLanguage, syntaxHighlighting, type StreamParser } from '@codemirror/language'
  import { c, cpp, csharp, java, kotlin } from '@codemirror/legacy-modes/mode/clike'
  import { css } from '@codemirror/legacy-modes/mode/css'
  import { diff } from '@codemirror/legacy-modes/mode/diff'
  import { dockerFile } from '@codemirror/legacy-modes/mode/dockerfile'
  import { go } from '@codemirror/legacy-modes/mode/go'
  import { groovy } from '@codemirror/legacy-modes/mode/groovy'
  import { javascript, json, typescript } from '@codemirror/legacy-modes/mode/javascript'
  import { lua } from '@codemirror/legacy-modes/mode/lua'
  import { nginx } from '@codemirror/legacy-modes/mode/nginx'
  import { perl } from '@codemirror/legacy-modes/mode/perl'
  import { powerShell } from '@codemirror/legacy-modes/mode/powershell'
  import { properties } from '@codemirror/legacy-modes/mode/properties'
  import { python } from '@codemirror/legacy-modes/mode/python'
  import { ruby } from '@codemirror/legacy-modes/mode/ruby'
  import { rust } from '@codemirror/legacy-modes/mode/rust'
  import { shell } from '@codemirror/legacy-modes/mode/shell'
  import { standardSQL } from '@codemirror/legacy-modes/mode/sql'
  import { toml } from '@codemirror/legacy-modes/mode/toml'
  import { html, xml } from '@codemirror/legacy-modes/mode/xml'
  import { yaml } from '@codemirror/legacy-modes/mode/yaml'
  import { commandNames } from '../commands'
  import { text } from '../textmode'
  import { Compartment, EditorState } from '@codemirror/state'
  import { EditorView, highlightWhitespace, keymap } from '@codemirror/view'
  import { showMinimap } from '@replit/codemirror-minimap'
  import { tags } from '@lezer/highlight'
  import { FileText, History, Map as MapIcon, Pilcrow, RotateCcw, Save, ShieldAlert, TriangleAlert, X } from '@lucide/svelte'
  import { basicSetup } from 'codemirror'
  import { untrack } from 'svelte'
  import HistoryDialog from '../components/HistoryDialog.svelte'
  import { askEncoding, baseName, closeEditor, convertEol, dirty, editors, parent, reload, save } from '../files.svelte'
  import { t } from '../i18n'
  import { ui } from '../state.svelte'

  let el = $state<HTMLDivElement>()
  let sudoPassword = $state('')
  let history = $state(false)
  const file = $derived(editors.files[editors.active])

  const highlight = HighlightStyle.define([
    { tag: [tags.keyword, tags.operatorKeyword, tags.controlKeyword], color: 'var(--info)' },
    { tag: [tags.string, tags.special(tags.string), tags.regexp], color: 'var(--success)' },
    { tag: [tags.number, tags.bool, tags.atom, tags.null], color: 'var(--warning)' },
    { tag: [tags.comment, tags.meta], color: 'var(--text-3)', fontStyle: 'italic' },
    { tag: [tags.variableName, tags.definition(tags.variableName), tags.special(tags.variableName)], color: 'var(--accent)' },
    { tag: [tags.propertyName, tags.attributeName, tags.tagName, tags.heading], color: 'var(--info)', fontWeight: '600' },
    { tag: [tags.typeName, tags.className, tags.standard(tags.variableName), tags.standard(tags.name)], color: 'var(--warning)' },
    { tag: [tags.inserted], color: 'var(--success)' },
    { tag: [tags.deleted, tags.invalid], color: 'var(--danger)' },
    { tag: tags.strong, fontWeight: '700' },
    { tag: tags.emphasis, fontStyle: 'italic' },
    { tag: [tags.link, tags.url], color: 'var(--info)', textDecoration: 'underline' },
    { tag: [tags.quote], color: 'var(--text-2)', fontStyle: 'italic' },
    { tag: [tags.monospace], color: 'var(--success)' },
    { tag: [tags.list], color: 'var(--accent)', fontWeight: '600' },
  ])
  const theme = EditorView.theme({
    '&': { height: '100%', backgroundColor: 'var(--surface)', color: 'var(--text)', fontSize: '13px' },
    '.cm-content': { fontFamily: 'var(--font-mono)', caretColor: 'var(--accent)', padding: '10px 0' },
    '.cm-gutters': { backgroundColor: 'var(--surface)', color: 'var(--text-3)', border: 'none' },
    '.cm-activeLine, .cm-activeLineGutter': { backgroundColor: 'color-mix(in srgb, var(--surface-2) 70%, transparent)' },
    '&.cm-focused .cm-selectionBackground, .cm-selectionBackground': {
      backgroundColor: 'color-mix(in srgb, var(--accent) 25%, transparent)',
    },
    '.cm-cursor': { borderLeftColor: 'var(--accent)' },
    '.cm-foldGutter span': { color: 'var(--text-3)' },
    '&.cm-focused': { outline: 'none' },
  })

  // Highlighting by file name, else by the "#!" line; anything else as text (textmode.ts).
  const byExt: Record<string, StreamParser<unknown>> = {
    sh: shell, bash: shell, zsh: shell, ksh: shell, bashrc: shell, profile: shell, zshrc: shell,
    yml: yaml, yaml: yaml, toml, py: python, pyw: python,
    js: javascript, mjs: javascript, cjs: javascript, ts: typescript, json, jsonc: json,
    xml, svg: xml, plist: xml, csproj: xml, html, htm: html, vue: html, css, scss: css, less: css,
    sql: standardSQL, go, rs: rust, lua, pl: perl, pm: perl, rb: ruby, ps1: powerShell, psm1: powerShell,
    c, h: c, cpp, cc: cpp, hpp: cpp, cs: csharp, java, kt: kotlin, kts: kotlin, gradle: groovy, groovy,
    diff, patch: diff,
    md: text, markdown: text, txt: text, log: text, text,
    ini: properties, env: properties, properties, cfg: properties, conf: properties, cnf: properties,
    service: properties, timer: properties, socket: properties, mount: properties, target: properties, path: properties, network: properties,
  }
  const byName: Record<string, StreamParser<unknown>> = {
    dockerfile: dockerFile, containerfile: dockerFile, 'nginx.conf': nginx, jenkinsfile: groovy, vagrantfile: ruby, gemfile: ruby,
    crontab: shell, '.env': properties, '.gitconfig': properties, '.editorconfig': properties,
    sshd_config: properties, ssh_config: properties, config: properties, hosts: properties, fstab: properties,
    makefile: shell, '.profile': shell, '.bashrc': shell, '.bash_profile': shell, '.zshrc': shell,
  }
  const byShebang: [RegExp, StreamParser<unknown>][] = [
    [/\b(ba|z|k|da)?sh\b/, shell], [/python/, python], [/node|deno|bun/, javascript], [/perl/, perl], [/ruby/, ruby], [/lua/, lua], [/pwsh/, powerShell],
  ]
  function language(path: string, content: string) {
    const name = baseName(path).toLowerCase()
    const ext = name.includes('.') ? name.split('.').pop()! : ''
    const first = content.slice(0, 200).split('\n', 1)[0]
    const mode =
      path.includes('/nginx/') || name.endsWith('.nginx') ? nginx
      : (byName[name] ?? byExt[ext] ?? (first.startsWith('#!') ? byShebang.find(([re]) => re.test(first))?.[1] : undefined) ?? text)
    // Words of the file itself, and in shell scripts the usual commands too.
    const sources: CompletionSource[] = [completeAnyWord]
    if (mode === shell) sources.push(completeFromList(commandNames.map((label) => ({ label, type: 'function' }))))
    const lang = StreamLanguage.define(mode)
    // One entry per source: an array under `autocomplete` would be read as a list of words.
    // PowerShell's names have dashes (Write-Host): one word for completion.
    const words = mode === powerShell ? [lang.data.of({ wordChars: '-' })] : []
    return [lang, ...words, ...sources.map((autocomplete) => lang.data.of({ autocomplete }))]
  }

  // Whitespace marks and the minimap: switched in place, so the undo history stays.
  const extras = new Compartment()
  const extrasNow = () => [
    ui.editorWhitespace ? highlightWhitespace() : [],
    ui.editorMinimap
      ? showMinimap.of({ create: () => ({ dom: document.createElement('div') }), displayText: 'blocks', showOverlay: 'always' })
      : [],
  ]
  $effect(() => {
    const ext = extrasNow()
    untrack(() => view)?.dispatch({ effects: extras.reconfigure(ext) })
  })

  // One CodeMirror per open file (and line ending); typing writes into the store, which never
  // re-creates it. The file's own separator, set explicitly, makes a save give back exactly the
  // bytes that were opened (by default CodeMirror would turn CRLF into LF).
  let view: EditorView | undefined
  $effect(() => {
    const f = file
    const eol = f?.eol
    if (!f || !el) return
    view = new EditorView({
      doc: untrack(() => f.content),
      extensions: [
        EditorState.lineSeparator.of(eol!),
        basicSetup,
        keymap.of([{ key: 'Mod-s', preventDefault: true, run: () => (save(f), true) }]),
        language(f.path, untrack(() => f.content)),
        syntaxHighlighting(highlight),
        theme,
        extras.of(untrack(extrasNow)),
        EditorView.updateListener.of((u) => {
          // sliceDoc joins with the file's separator; doc.toString() would always use "\n".
          if (u.docChanged) f.content = u.state.sliceDoc()
        }),
      ],
      parent: el,
    })
    view.focus()
    return () => view?.destroy()
  })
  // Opened from a search: put the cursor on that line.
  $effect(() => {
    const f = file
    const line = f?.goto
    if (!view || !f || !line) return
    const at = view.state.doc.line(Math.min(line, view.state.doc.lines))
    view.dispatch({ selection: { anchor: at.from, head: at.to }, scrollIntoView: true })
    view.focus()
    f.goto = undefined
  })

  // Reloaded from the server: show the new text.
  $effect(() => {
    const content = file?.content
    if (view && content !== undefined && content !== view.state.sliceDoc())
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: content } })
  })

  // A new or chosen tab is scrolled into the strip's view.
  let tabsEl = $state<HTMLElement>()
  $effect(() => {
    void [editors.active, editors.files.length]
    tabsEl?.querySelector('.ftab.active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  })

  async function sudoSave() {
    const pw = sudoPassword
    sudoPassword = ''
    await save(file, { sudo: pw })
    view?.focus()
  }
</script>

{#if file}
  <div class="editor">
    <div class="files-tabs" role="tablist" bind:this={tabsEl}>
      {#each editors.files as f, i (`${f.key}:${f.path}`)}
        <span class="ftab" class:active={i === editors.active}>
          <button class="pick" role="tab" aria-selected={i === editors.active} onclick={() => (editors.active = i)}>
            <FileText size={14} />{baseName(f.path)}<span class="mono muted" title="{f.host}:{f.path}">{f.host}:{parent(f.path)}</span>
          </button>
          {#if dirty(f)}<span class="dirty" title={t('editor.modified')}></span>{/if}
          <button class="close" onclick={() => closeEditor(i)} aria-label="{t('tabs.close')} {baseName(f.path)}"><X size={13} /></button>
        </span>
      {/each}
    </div>
    <div class="toolbar">
      <span class="muted state">{dirty(file) ? t('editor.modified') : t('editor.saved')}</span>
      <span class="spacer"></span>
      <button class="btn ghost icon" class:on={ui.editorWhitespace} onclick={() => (ui.editorWhitespace = !ui.editorWhitespace)} aria-pressed={ui.editorWhitespace} title={t('editor.whitespace')} aria-label={t('editor.whitespace')}><Pilcrow size={16} /></button>
      <button class="btn ghost icon" class:on={ui.editorMinimap} onclick={() => (ui.editorMinimap = !ui.editorMinimap)} aria-pressed={ui.editorMinimap} title={t('editor.minimap')} aria-label={t('editor.minimap')}><MapIcon size={16} /></button>
      <button class="btn ghost" onclick={() => (history = true)}><History size={16} />{t('editor.history')}</button>
      <button class="btn accent" onclick={() => save(file)} disabled={file.busy || !dirty(file)}><Save size={16} />{t('editor.save')}</button>
    </div>
    {#if file.conflict}
      <div class="banner warn" role="alert">
        <TriangleAlert size={16} /><span>{t('editor.conflict')}</span>
        <span class="spacer"></span>
        <button class="btn" onclick={() => reload(file)}><RotateCcw size={15} />{t('editor.reload')}</button>
        <button class="btn danger" onclick={() => save(file, { force: true })}>{t('editor.overwrite')}</button>
      </div>
    {/if}
    {#if file.needSudo}
      <form class="banner" onsubmit={(e) => (e.preventDefault(), sudoSave())}>
        <ShieldAlert size={16} /><span>{t('editor.sudoNeeded')}</span>
        <Secret autocomplete="off" bind:value={sudoPassword} placeholder={t('editor.sudoPassword')} aria-label={t('editor.sudoPassword')} />
        <button class="btn accent" disabled={file.busy}>{t('editor.sudo')}</button>
      </form>
    {/if}
    {#if file.error}<p class="banner bad" role="alert">{file.error}</p>{/if}
    <div class="cm card" bind:this={el}></div>
    <footer class="mono muted">
      <span>{file.host}:{file.path}</span>
      <button class="eol" onclick={() => (askEncoding.file = { key: file.key, path: file.path, current: file.encoding })} disabled={dirty(file)} title={dirty(file) ? t('encoding.saveFirst') : t('encoding.reopen')}>{file.encoding}{file.bom ? ' BOM' : ''}</button>
      <button class="eol" onclick={() => convertEol(file)} title={t('editor.eol')}>{file.eol === '\n' ? 'LF' : 'CRLF'}</button>
      <span class="spacer"></span><span>{file.content.split('\n').length} {t('editor.lines')}</span>
    </footer>
  </div>
  {#if history}<HistoryDialog {file} onclose={() => (history = false)} />{/if}
{:else}
  <div class="empty">
    <FileText size={40} class="muted" />
    <h2>{t('editor.empty')}</h2>
    <p class="muted">{t('editor.pick')}</p>
    <button class="btn" onclick={() => (ui.screen = 'session')}>{t('nav.hosts')}</button>
  </div>
{/if}

<style>
  .editor {
    height: 100%;
    display: flex;
    flex-direction: column;
    padding: var(--space-3);
    gap: var(--space-2);
  }
  .files-tabs {
    display: flex;
    gap: var(--space-1);
    overflow-x: auto;
  }
  .ftab {
    display: flex;
    flex: none;
    white-space: nowrap;
    align-items: center;
    gap: var(--space-2);
    height: 32px;
    padding: 0 var(--space-2) 0 var(--space-3);
    border-radius: var(--radius-sm);
    color: var(--text-2);
  }
  .ftab.active {
    background: var(--surface);
    color: var(--text);
    box-shadow: inset 0 0 0 1px var(--border);
  }
  .ftab button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    height: 100%;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    cursor: pointer;
  }
  .ftab .mono {
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--font-size-xs);
  }
  .ftab .close {
    opacity: 0.5;
  }
  .dirty {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--accent);
  }
  .toolbar {
    display: flex;
    gap: var(--space-2);
  }
  .spacer {
    flex: 1;
  }
  .cm {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .banner {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--info) 12%, transparent);
    font-size: var(--font-size-sm);
  }
  .banner.warn {
    background: color-mix(in srgb, var(--warning) 14%, transparent);
  }
  .banner.bad {
    background: color-mix(in srgb, var(--danger) 14%, transparent);
    color: var(--danger);
    overflow-wrap: anywhere;
  }
  .banner :global(.secret) {
    width: 260px;
  }
  .toolbar .btn.on {
    color: var(--accent);
  }
  .cm :global(.cm-highlightSpace) {
    background-image: radial-gradient(circle at 50% 55%, var(--text-3) 15%, transparent 20%);
  }
  .cm :global(.cm-highlightTab) {
    background-image: none;
    box-shadow: inset 0 -1px 0 var(--text-3);
  }
  .cm :global(.cm-minimap-gutter) {
    background: var(--surface);
    border-left: 1px solid var(--border);
  }
  .eol {
    padding: 0 4px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }
  .state {
    align-self: center;
    font-size: var(--font-size-sm);
  }
  .empty {
    height: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
  }
  .empty h2 {
    margin: var(--space-2) 0 0;
    font-size: var(--font-size-xl);
    font-weight: 600;
  }
  .empty p {
    margin: 0 0 var(--space-3);
  }
  footer {
    display: flex;
    gap: var(--space-4);
    font-size: var(--font-size-xs);
  }
</style>
