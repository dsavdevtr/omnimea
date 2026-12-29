<script lang="ts">
  import { ChevronDown, ChevronRight, GitBranch, MessageSquarePlus, RefreshCw, Send, Trash2, X } from '@lucide/svelte'
  import type { GitDiffResult } from '../api'
  import { t } from '../i18n'

  interface Props {
    diffData: GitDiffResult | null
    loading: boolean
    error: string
    onRefresh: () => void
    onSendReview: (prompt: string) => void
  }

  interface ParsedLine {
    id: string
    file: string
    kind: 'add' | 'del' | 'ctx' | 'hunk'
    oldLine: number | null
    newLine: number | null
    text: string
  }

  interface ParsedFile {
    path: string
    lines: ParsedLine[]
  }

  interface InlineComment {
    id: string
    lineId: string
    file: string
    line: number | null
    code: string
    note: string
  }

  let { diffData, loading, error, onRefresh, onSendReview }: Props = $props()

  let collapsed = $state<Record<string, boolean>>({})
  let activeLineId = $state<string | null>(null)
  let draftNote = $state('')
  let comments = $state<InlineComment[]>([])

  function parseUnifiedDiff(raw: string): ParsedFile[] {
    if (!raw.trim()) return []
    const files: ParsedFile[] = []
    let cur: ParsedFile | null = null
    let oldNo = 0
    let newNo = 0
    let seq = 0

    for (const line of raw.split('\n')) {
      if (line.startsWith('diff --git ')) {
        const m = line.match(/diff --git a\/.+ b\/(.+)$/)
        cur = { path: m ? m[1] : line.slice(11), lines: [] }
        files.push(cur)
        continue
      }
      if (!cur) continue
      if (line.startsWith('--- ') || line.startsWith('+++ ') || line.startsWith('index ') || line.startsWith('new file') || line.startsWith('deleted file')) {
        continue
      }
      if (line.startsWith('@@')) {
        const m = line.match(/@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/)
        if (m) {
          oldNo = Number(m[1])
          newNo = Number(m[2])
        }
        cur.lines.push({ id: `l-${seq++}`, file: cur.path, kind: 'hunk', oldLine: null, newLine: null, text: line })
        continue
      }
      if (line.startsWith('+')) {
        cur.lines.push({ id: `l-${seq++}`, file: cur.path, kind: 'add', oldLine: null, newLine: newNo++, text: line.slice(1) })
      } else if (line.startsWith('-')) {
        cur.lines.push({ id: `l-${seq++}`, file: cur.path, kind: 'del', oldLine: oldNo++, newLine: null, text: line.slice(1) })
      } else if (line.startsWith(' ') || line === '') {
        cur.lines.push({ id: `l-${seq++}`, file: cur.path, kind: 'ctx', oldLine: oldNo++, newLine: newNo++, text: line.slice(1) })
      }
    }
    return files
  }

  const parsedFiles = $derived(parseUnifiedDiff(diffData?.diff ?? ''))

  function toggleLine(line: ParsedLine) {
    if (line.kind === 'hunk') return
    if (activeLineId === line.id) {
      activeLineId = null
      draftNote = ''
    } else {
      activeLineId = line.id
      draftNote = ''
    }
  }

  function addComment(line: ParsedLine) {
    const note = draftNote.trim()
    if (!note) return
    comments = [
      ...comments,
      {
        id: `${line.id}-${Date.now()}`,
        lineId: line.id,
        file: line.file,
        line: line.newLine ?? line.oldLine,
        code: line.text.trim().slice(0, 120),
        note,
      },
    ]
    activeLineId = null
    draftNote = ''
  }

  function removeComment(id: string) {
    comments = comments.filter((c) => c.id !== id)
  }

  function sendAllComments() {
    if (!comments.length) return
    const items = comments.map((c, idx) => {
      const loc = c.line ? `${c.file}:${c.line}` : c.file
      const snippet = c.code ? ` (\`${c.code.replace(/`/g, "'")}\`)` : ''
      return `${idx + 1}. \`${loc}\`${snippet}: ${c.note}`
    })
    const prompt = `Review feedback on git diff (${diffData?.branch || 'HEAD'}):\n${items.join('\n')}`
    comments = []
    activeLineId = null
    draftNote = ''
    onSendReview(prompt)
  }
</script>

<div class="diff-pane">
  <div class="diff-head">
    <div class="diff-branch">
      <GitBranch size={13} />
      <span class="mono">{diffData?.branch || 'git'}</span>
      {#if diffData?.files.length}
        <span class="diff-count">{diffData.files.length}</span>
      {/if}
    </div>
    <button type="button" class="btn ghost icon small" onclick={onRefresh} disabled={loading} aria-label={t('files.refresh')}>
      <RefreshCw size={13} class={loading ? 'spin' : ''} />
    </button>
  </div>

  {#if loading}
    <div class="diff-state muted">{t('agent.loadingFile')}</div>
  {:else if error}
    <div class="diff-state err">{error}</div>
  {:else if !diffData || !diffData.is_repo}
    <div class="diff-state muted">{t('agent.diffNotRepo')}</div>
  {:else if diffData.files.length === 0 && parsedFiles.length === 0}
    <div class="diff-state muted">{t('agent.diffEmpty')}</div>
  {:else}
    <div class="diff-hint muted">{t('agent.diffTapHint')}</div>
    {#if diffData.truncated}
      <div class="diff-warn">{t('agent.diffTruncated')}</div>
    {/if}

    <div class="diff-body">
      {#if parsedFiles.length === 0}
        <div class="file-list">
          {#each diffData.files as f (f.path)}
            <div class="file-summary">
              <span class="st mono">{f.status}</span>
              <span class="fp mono">{f.path}</span>
              <span class="add">+{f.additions}</span>
              <span class="del">-{f.deletions}</span>
            </div>
          {/each}
        </div>
      {:else}
        {#each parsedFiles as pf (pf.path)}
          {@const meta = diffData.files.find((f) => f.path === pf.path)}
          {@const isClosed = !!collapsed[pf.path]}
          <div class="diff-file">
            <button
              type="button"
              class="df-head"
              onclick={() => (collapsed = { ...collapsed, [pf.path]: !isClosed })}
            >
              {#if isClosed}<ChevronRight size={13} />{:else}<ChevronDown size={13} />{/if}
              <span class="df-path mono">{pf.path}</span>
              {#if meta}
                <span class="add">+{meta.additions}</span>
                <span class="del">-{meta.deletions}</span>
              {/if}
            </button>

            {#if !isClosed}
              <div class="df-lines">
                {#each pf.lines as ln (ln.id)}
                  {@const lineComments = comments.filter((c) => c.lineId === ln.id)}
                  <button
                    type="button"
                    class="dline {ln.kind}"
                    class:active={activeLineId === ln.id}
                    onclick={() => toggleLine(ln)}
                    disabled={ln.kind === 'hunk'}
                  >
                    <span class="lno mono">{ln.newLine ?? ln.oldLine ?? ''}</span>
                    <span class="lsign mono">{ln.kind === 'add' ? '+' : ln.kind === 'del' ? '-' : ln.kind === 'hunk' ? '' : ' '}</span>
                    <span class="ltxt mono">{ln.text}</span>
                    {#if ln.kind !== 'hunk'}
                      <span class="ladd"><MessageSquarePlus size={11} /></span>
                    {/if}
                  </button>

                  {#each lineComments as c (c.id)}
                    <div class="inline-note">
                      <span class="note-txt">{c.note}</span>
                      <button type="button" class="btn ghost icon small" onclick={() => removeComment(c.id)} aria-label={t('dialog.close')}>
                        <X size={12} />
                      </button>
                    </div>
                  {/each}

                  {#if activeLineId === ln.id}
                    <form
                      class="inline-form"
                      onsubmit={(e) => {
                        e.preventDefault()
                        addComment(ln)
                      }}
                    >
                      <input
                        type="text"
                        class="inline-in"
                        bind:value={draftNote}
                        placeholder={t('agent.diffCommentPlaceholder')}
                      />
                      <button type="submit" class="btn accent small" disabled={!draftNote.trim()}>
                        {t('agent.diffAddComment')}
                      </button>
                    </form>
                  {/if}
                {/each}
              </div>
            {/if}
          </div>
        {/each}
      {/if}
    </div>

    {#if comments.length > 0}
      <div class="diff-foot">
        <button type="button" class="btn accent small send-rev" onclick={sendAllComments}>
          <Send size={13} />
          <span>{t('agent.diffSendComments', { n: comments.length })}</span>
        </button>
        <button type="button" class="btn ghost icon small" onclick={() => (comments = [])} title={t('agent.diffClearComments')}>
          <Trash2 size={13} />
        </button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .diff-pane {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .diff-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 10px;
    border-bottom: 1px solid var(--border);
    gap: 6px;
  }
  .diff-branch {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--text);
    min-width: 0;
  }
  .diff-count {
    padding: 0 6px;
    border-radius: 999px;
    background: var(--surface-2);
    color: var(--text-2);
    font-size: 11px;
  }
  .diff-hint {
    padding: 6px 10px 2px;
    font-size: 11px;
  }
  .diff-warn {
    margin: 4px 10px;
    padding: 4px 8px;
    border-radius: 6px;
    background: color-mix(in srgb, var(--warning, #f59e0b) 15%, transparent);
    color: var(--warning, #f59e0b);
    font-size: 11px;
  }
  .diff-state {
    padding: 16px 12px;
    font-size: 12.5px;
    text-align: center;
  }
  .diff-state.err {
    color: var(--danger);
  }
  .diff-body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 6px 8px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .diff-file {
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
    background: var(--bg);
  }
  .df-head {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    border: 0;
    background: var(--surface-2);
    color: var(--text);
    font-size: 11.8px;
    text-align: left;
    cursor: pointer;
  }
  .df-path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .add { color: var(--success, #3ccf8e); font-size: 11px; font-weight: 600; }
  .del { color: var(--danger, #f0525a); font-size: 11px; font-weight: 600; }
  .df-lines {
    display: flex;
    flex-direction: column;
  }
  .dline {
    width: 100%;
    display: flex;
    align-items: flex-start;
    gap: 4px;
    padding: 2px 6px;
    border: 0;
    background: transparent;
    color: var(--text);
    font-size: 11.2px;
    line-height: 1.45;
    text-align: left;
    cursor: pointer;
  }
  .dline.add { background: color-mix(in srgb, var(--success, #3ccf8e) 13%, transparent); }
  .dline.del { background: color-mix(in srgb, var(--danger, #f0525a) 13%, transparent); }
  .dline.hunk {
    background: var(--surface);
    color: var(--text-3);
    cursor: default;
    padding: 3px 6px;
  }
  .dline.active {
    outline: 1px solid var(--accent);
  }
  .lno {
    width: 30px;
    flex: none;
    text-align: right;
    color: var(--text-3);
    font-size: 10px;
    user-select: none;
  }
  .lsign {
    width: 10px;
    flex: none;
    user-select: none;
  }
  .ltxt {
    flex: 1;
    min-width: 0;
    white-space: pre-wrap;
    word-break: break-all;
  }
  .ladd {
    opacity: 0.45;
    flex: none;
    margin-top: 2px;
  }
  .dline:hover .ladd { opacity: 1; color: var(--accent); }
  .inline-form {
    display: flex;
    gap: 5px;
    padding: 6px 8px;
    background: var(--surface);
    border-top: 1px solid var(--border);
    border-bottom: 1px solid var(--border);
  }
  .inline-in {
    flex: 1;
    min-width: 0;
    height: 28px;
    padding: 0 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    font-size: 12px;
  }
  .inline-note {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    padding: 4px 8px 4px 12px;
    background: color-mix(in srgb, var(--accent) 12%, var(--surface));
    border-left: 3px solid var(--accent);
    font-size: 11.8px;
  }
  .note-txt { flex: 1; min-width: 0; word-break: break-word; }
  .diff-foot {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 10px;
    border-top: 1px solid var(--border);
    background: var(--surface);
  }
  .send-rev { flex: 1; justify-content: center; }
  .file-list { display: flex; flex-direction: column; gap: 4px; }
  .file-summary {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 8px;
    border-radius: 6px;
    background: var(--surface-2);
    font-size: 12px;
  }
  .st { width: 18px; color: var(--accent); font-weight: 600; }
  .fp { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
