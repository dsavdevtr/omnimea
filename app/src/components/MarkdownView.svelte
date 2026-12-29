<script lang="ts">
  import { Check, Copy, FileCode2, FileImage, FileText } from '@lucide/svelte'
  import { api } from '../api'
  import { growingMarkdown, type ArtifactRef, type InlineSpan } from '../agent/parser'
  import { t } from '../i18n'
  import { openLink } from '../remotefile.svelte'

  interface Props {
    text: string
    cwd?: string
    onOpenPath?: (ref: ArtifactRef) => void
  }

  let { text, cwd = '', onOpenPath }: Props = $props()
  const parse = growingMarkdown()
  const blocks = $derived(parse(text, cwd))
  let copiedIdx = $state<number | null>(null)

  /** Text that grows while the agent writes: added to, not written anew, so what is selected in it
   *  stays selected. */
  function growing(el: HTMLElement, value: string) {
    const node = document.createTextNode(value)
    el.append(node)
    return {
      update(next: string) {
        if (next === node.data) return
        if (next.startsWith(node.data)) node.appendData(next.slice(node.data.length))
        else node.data = next
      },
    }
  }

  async function copyCode(code: string, idx: number) {
    try {
      await api.writeClipboard(code)
    } catch {
      return
    }
    copiedIdx = idx
    setTimeout(() => {
      if (copiedIdx === idx) copiedIdx = null
    }, 1400)
  }

  function iconOf(kind: ArtifactRef['kind']) {
    if (kind === 'image') return FileImage
    if (kind === 'binary') return FileText
    return FileCode2
  }
</script>

{#snippet renderSpans(spans: InlineSpan[])}
  {#each spans as span}
    {#if span.type === 'text'}
      <span use:growing={span.text}></span>
    {:else if span.type === 'bold'}
      <strong use:growing={span.text}></strong>
    {:else if span.type === 'italic'}
      <em use:growing={span.text}></em>
    {:else if span.type === 'strike'}
      <del use:growing={span.text}></del>
    {:else if span.type === 'code'}
      <code class="inline-code" use:growing={span.text}></code>
    {:else if span.type === 'link'}
      <button
        type="button"
        class="md-link"
        data-href={span.url}
        onclick={() => void openLink(span.url)}
      >{span.label}</button>
    {:else if span.type === 'path'}
      {@const Icon = iconOf(span.ref.kind)}
      <button
        type="button"
        class="path-chip"
        class:binary={span.ref.kind !== 'text'}
        data-href={span.ref.resolved}
        onclick={() => onOpenPath?.(span.ref)}
      >
        <Icon size={12} />
        <span>{span.ref.raw.length > 36 ? '…/' + (span.ref.raw.split('/').pop() ?? span.ref.raw) : span.ref.raw}</span>
      </button>
    {/if}
  {/each}
{/snippet}

<div class="md">
  {#each blocks as block, idx}
    {#if block.type === 'heading'}
      {#if block.level === 1}
        <h1>{@render renderSpans(block.spans)}</h1>
      {:else if block.level === 2}
        <h2>{@render renderSpans(block.spans)}</h2>
      {:else if block.level === 3}
        <h3>{@render renderSpans(block.spans)}</h3>
      {:else}
        <h4>{@render renderSpans(block.spans)}</h4>
      {/if}
    {:else if block.type === 'code'}
      <div class="code-block">
        <div class="code-head">
          <span class="lang">{block.lang || 'text'}</span>
          <button type="button" class="copy-btn" onclick={() => copyCode(block.code, idx)}>
            {#if copiedIdx === idx}
              <Check size={13} />
              <span>{t('session.copied')}</span>
            {:else}
              <Copy size={13} />
              <span>{t('agent.copy')}</span>
            {/if}
          </button>
        </div>
        <pre><code use:growing={block.code}></code></pre>
      </div>
    {:else if block.type === 'blockquote'}
      <blockquote>{@render renderSpans(block.spans)}</blockquote>
    {:else if block.type === 'list'}
      {#if block.ordered}
        <ol>
          {#each block.items as item}
            <li>{@render renderSpans(item)}</li>
          {/each}
        </ol>
      {:else}
        <ul class:task-list={!!block.checked}>
          {#each block.items as item, itemIdx}
            {@const chk = block.checked?.[itemIdx] ?? null}
            <li class:task-item={chk !== null} class:done={chk === true}>
              {#if chk !== null}
                <span class="task-box" class:checked={chk} aria-label={chk ? 'done' : 'todo'}>{chk ? '✓' : ''}</span>
              {/if}
              <span>{@render renderSpans(item)}</span>
            </li>
          {/each}
        </ul>
      {/if}
    {:else if block.type === 'table'}
      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              {#each block.headers as cell}
                <th>{@render renderSpans(cell)}</th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each block.rows as row}
              <tr>
                {#each row as cell}
                  <td>{@render renderSpans(cell)}</td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else if block.type === 'hr'}
      <hr />
    {:else}
      <p>{@render renderSpans(block.spans)}</p>
    {/if}
  {/each}
</div>

<style>
  .md {
    font-family: var(--font-sans, 'Inter', system-ui, sans-serif);
    font-size: 14.5px;
    line-height: 1.6;
    color: var(--text);
    word-break: break-word;
    user-select: text;
    -webkit-user-select: text;
  }
  .md > :first-child {
    margin-top: 0;
  }
  .md > :last-child {
    margin-bottom: 0;
  }
  h1, h2, h3, h4 {
    margin: 14px 0 6px;
    font-weight: 600;
    line-height: 1.35;
  }
  h1 { font-size: 1.25em; }
  h2 { font-size: 1.15em; }
  h3 { font-size: 1.05em; }
  h4 { font-size: 0.98em; }
  p {
    margin: 0 0 10px;
    white-space: normal;
  }
  ul, ol {
    margin: 0 0 10px;
    padding-left: 22px;
  }
  li {
    margin: 3px 0;
  }
  blockquote {
    margin: 8px 0;
    padding: 6px 12px;
    border-left: 3px solid var(--accent);
    background: color-mix(in srgb, var(--accent) 8%, transparent);
    border-radius: 0 var(--radius-sm) var(--radius-sm) 0;
    color: var(--text-2);
  }
  hr {
    border: 0;
    border-top: 1px solid var(--border);
    margin: 12px 0;
  }
  .md-link {
    display: inline;
    padding: 0;
    margin: 0;
    border: 0;
    background: transparent;
    color: var(--accent);
    font: inherit;
    text-align: left;
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .md-link:hover {
    opacity: 0.85;
  }
  .inline-code {
    font-family: var(--font-mono, 'JetBrains Mono', monospace);
    font-size: 0.88em;
    padding: 1px 5px;
    border-radius: 4px;
    background: var(--surface-2);
    border: 1px solid var(--border);
  }
  .path-chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin: 1px 2px;
    padding: 1px 7px;
    border: 1px solid color-mix(in srgb, var(--accent) 42%, var(--border));
    border-radius: 5px;
    background: color-mix(in srgb, var(--accent) 11%, var(--surface-2));
    color: var(--accent);
    font-family: var(--font-mono, 'JetBrains Mono', monospace);
    font-size: 0.84em;
    line-height: 1.4;
    text-align: left;
    vertical-align: baseline;
    cursor: pointer;
    max-width: 100%;
  }
  .path-chip span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .path-chip:hover {
    background: color-mix(in srgb, var(--accent) 20%, var(--surface-2));
  }
  .path-chip.binary {
    border-color: var(--border-strong, var(--border));
    color: var(--text);
    background: var(--surface-2);
  }
  .code-block {
    margin: 10px 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: color-mix(in srgb, var(--bg) 60%, var(--surface));
    overflow: hidden;
  }
  .code-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 5px 10px;
    border-bottom: 1px solid var(--border);
    background: var(--surface-2);
    font-size: 11.5px;
    color: var(--text-2);
  }
  .lang {
    font-family: var(--font-mono, monospace);
    text-transform: lowercase;
  }
  .copy-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px;
    border: 0;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-2);
    font-size: 11.5px;
    cursor: pointer;
  }
  @media (pointer: coarse) {
    .copy-btn {
      min-height: 32px;
      margin: -3px -6px -3px 0;
      padding: 2px 10px;
    }
  }
  .copy-btn:hover {
    background: var(--surface);
    color: var(--text);
  }
  pre {
    margin: 0;
    padding: 10px 12px;
    overflow-x: auto;
    font-family: var(--font-mono, 'JetBrains Mono', monospace);
    font-size: 12.8px;
    line-height: 1.5;
  }
  .table-wrap {
    overflow-x: auto;
    margin: 10px 0;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  th, td {
    padding: 6px 10px;
    border: 1px solid var(--border);
    text-align: left;
  }
  th {
    background: var(--surface-2);
    font-weight: 600;
    white-space: nowrap;
  }
  del {
    opacity: 0.72;
    text-decoration: line-through;
  }
  ul.task-list {
    list-style: none;
    padding-left: 2px;
  }
  li.task-item {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  li.task-item.done > span:last-child {
    opacity: 0.78;
  }
  .task-box {
    display: inline-grid;
    place-items: center;
    width: 16px;
    height: 16px;
    margin-top: 3px;
    flex: none;
    border: 1.5px solid var(--border-strong, var(--border));
    border-radius: 4px;
    font-size: 11px;
    font-weight: 700;
    line-height: 1;
    color: var(--on-accent);
  }
  .task-box.checked {
    background: var(--accent);
    border-color: var(--accent);
  }
</style>
