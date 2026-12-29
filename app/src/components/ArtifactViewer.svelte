<script lang="ts">
  import { Check, Code2, Copy, ExternalLink, FileCode2, FileText, Pencil, X } from '@lucide/svelte'
  import { api } from '../api'
  import MarkdownView from './MarkdownView.svelte'
  import type { ArtifactRef } from '../agent/parser'
  import { t } from '../i18n'

  interface Props {
    path: string
    content: string
    loading: boolean
    error: string
    cwd?: string
    onClose: () => void
    onOpenPath?: (ref: ArtifactRef) => void
    onOpenExternal?: () => void
    onOpenInEditor?: () => void
  }

  let { path, content, loading, error, cwd = '', onClose, onOpenPath, onOpenExternal, onOpenInEditor }: Props = $props()

  const isMarkdown = $derived(/\.(?:md|markdown|mdx)$/i.test(path))
  const isDiff = $derived(/\.(?:diff|patch)$/i.test(path))
  let showRaw = $state(false)
  let copied = $state(false)
  const lines = $derived(content.split('\n'))

  $effect(() => {
    void path
    showRaw = false
  })

  function copyAll() {
    api.writeClipboard(content).catch(() => {})
    copied = true
    setTimeout(() => (copied = false), 1400)
  }

  // The keys are the viewer's while it is open: opened from a terminal, Escape went to the program
  // there (an agent stops at it).
  let box: HTMLDivElement
  $effect(() => {
    const before = document.activeElement as HTMLElement | null
    box.focus({ preventScroll: true })
    return () => void (before?.isConnected && before.focus({ preventScroll: true }))
  })

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation()
      onClose()
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="viewer" bind:this={box} tabindex="-1" role="dialog" aria-modal="true" aria-label={path}>
    <header class="head">
      <div class="title">
        <FileCode2 size={16} />
        <span class="path" title={path}>{path}</span>
      </div>
      <div class="actions">
        {#if isMarkdown && !loading && !error}
          <button type="button" class="btn ghost small" onclick={() => (showRaw = !showRaw)}>
            {#if showRaw}
              <FileText size={14} /><span>{t('agent.rendered')}</span>
            {:else}
              <Code2 size={14} /><span>{t('agent.raw')}</span>
            {/if}
          </button>
        {/if}
        {#if !loading && !error}
          <button type="button" class="btn ghost small" onclick={copyAll}>
            {#if copied}<Check size={14} />{:else}<Copy size={14} />{/if}
            <span>{copied ? t('session.copied') : t('agent.copy')}</span>
          </button>
        {/if}
        {#if onOpenInEditor && !loading && !error}
          <button type="button" class="btn ghost small" onclick={onOpenInEditor}>
            <Pencil size={14} /><span>{t('agent.openEditor')}</span>
          </button>
        {/if}
        {#if onOpenExternal}
          <button type="button" class="btn ghost small" onclick={onOpenExternal}>
            <ExternalLink size={14} /><span>{t('agent.openSystem')}</span>
          </button>
        {/if}
        <button type="button" class="btn ghost icon" onclick={onClose} aria-label={t('dialog.close')}>
          <X size={16} />
        </button>
      </div>
    </header>

    <div class="body" data-select>
      {#if loading}
        <div class="state muted">{t('agent.loadingFile')}</div>
      {:else if error}
        <div class="state err">
          <p>{error}</p>
          {#if onOpenExternal}
            <button type="button" class="btn primary" onclick={onOpenExternal}>
              <ExternalLink size={15} /><span>{t('agent.openSystem')}</span>
            </button>
          {/if}
        </div>
      {:else if isMarkdown && !showRaw}
        <div class="md-pad">
          <MarkdownView text={content} {cwd} {onOpenPath} />
        </div>
      {:else}
        <div class="code-view">
          {#each lines as line, idx}
            <div
              class="code-line"
              class:add={isDiff && line.startsWith('+') && !line.startsWith('+++')}
              class:del={isDiff && line.startsWith('-') && !line.startsWith('---')}
              class:hunk={isDiff && line.startsWith('@@')}
            >
              <span class="ln">{idx + 1}</span>
              <span class="tx">{line}</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgb(0 0 0 / 0.58);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
  }
  .viewer {
    outline: none;
    width: min(920px, 100%);
    height: min(calc(var(--app-h, 100dvh) * 0.84), 780px);
    display: flex;
    flex-direction: column;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg, 12px);
    box-shadow: 0 20px 50px rgb(0 0 0 / 0.45);
    overflow: hidden;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    flex-wrap: wrap;
  }
  .title {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex: 1;
    color: var(--text);
  }
  .path {
    font-family: var(--font-mono, monospace);
    font-size: 13px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .btn.small {
    height: 28px;
    padding: 0 9px;
    font-size: 12.5px;
    gap: 5px;
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    user-select: text;
    -webkit-user-select: text;
  }
  .md-pad {
    padding: 18px 22px;
    max-width: 780px;
  }
  .code-view {
    padding: 10px 0;
    font-family: var(--font-mono, monospace);
    font-size: 12.8px;
    line-height: 1.55;
  }
  .code-line {
    display: flex;
    padding: 0 14px;
    white-space: pre;
  }
  .code-line:hover {
    background: color-mix(in srgb, var(--surface-2) 60%, transparent);
  }
  .code-line.add {
    background: color-mix(in srgb, var(--ok, #22c55e) 14%, transparent);
  }
  .code-line.del {
    background: color-mix(in srgb, var(--danger, #ef4444) 14%, transparent);
  }
  .code-line.hunk {
    background: color-mix(in srgb, var(--accent) 12%, transparent);
    color: var(--accent);
  }
  .ln {
    width: 46px;
    flex: none;
    text-align: right;
    padding-right: 14px;
    color: var(--text-3);
    user-select: none;
  }
  .tx {
    flex: 1;
    min-width: 0;
  }
  .state {
    padding: 36px 20px;
    text-align: center;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
  }
  .state.err {
    color: var(--danger);
  }
  @media (max-width: 720px) {
    .backdrop {
      padding: 8px;
    }
    .viewer {
      height: calc(var(--app-h, 100dvh) * 0.92);
    }
  }
</style>
