<!-- Keys a phone keyboard lacks, above it: Esc, Tab, Ctrl and Alt (for the next key), arrows,
     Paste, and characters that are hard to reach; ⋯ opens every other key (control keys, F1–F12,
     symbols). Phones and tablets only; which keys sit in the row is a setting. -->
<script lang="ts" module>
  export type RowKey = { id: string; label: string; text?: string; arrow?: 'A' | 'B' | 'C' | 'D' | 'H' | 'F'; mod?: 'ctrl' | 'alt'; paste?: true; hints?: true; select?: true }

  /** Every key the row can have (Settings picks), in the row's order. */
  export const rowKeys: RowKey[] = [
    { id: 'esc', label: 'Esc', text: '\x1b' },
    { id: 'tab', label: 'Tab', text: '\t' },
    // In the row since 2026-12-13: agents' TUIs confirm with it, and the phone's own key may insert a newline.
    { id: 'enter', label: 'Enter', text: '\r' },
    { id: 'hints', label: 'Hints', hints: true },
    { id: 'ctrl', label: 'Ctrl', mod: 'ctrl' },
    { id: 'alt', label: 'Alt', mod: 'alt' },
    { id: 'left', label: '←', arrow: 'D' },
    { id: 'up', label: '↑', arrow: 'A' },
    { id: 'down', label: '↓', arrow: 'B' },
    { id: 'right', label: '→', arrow: 'C' },
    { id: 'home', label: 'Home', arrow: 'H' },
    { id: 'end', label: 'End', arrow: 'F' },
    { id: 'pgup', label: 'PgUp', text: '\x1b[5~' },
    { id: 'pgdn', label: 'PgDn', text: '\x1b[6~' },
    { id: 'paste', label: 'Paste', paste: true },
    // The session's whole text (tmux's history too), to select more than the screen holds (2026-12-21).
    { id: 'select', label: 'Select', select: true },
    { id: '|', label: '|', text: '|' },
    { id: '~', label: '~', text: '~' },
    { id: '/', label: '/', text: '/' },
    { id: '-', label: '-', text: '-' },
    { id: '$', label: '$', text: '$' },
    { id: '*', label: '*', text: '*' },
    { id: '&', label: '&', text: '&' },
    // Under ⋯ unless put in the row (2026-12-12): what agents' TUIs and shells ask for.
    { id: 'stab', label: '⇧Tab', text: '\x1b[Z' },
    { id: 'ctrlc', label: '^C', text: '\x03' },
    { id: 'ctrld', label: '^D', text: '\x04' },
    { id: 'ctrlz', label: '^Z', text: '\x1a' },
    { id: 'ctrlr', label: '^R', text: '\x12' },
    { id: 'ctrll', label: '^L', text: '\x0c' },
    { id: 'ctrla', label: '^A', text: '\x01' },
    { id: 'ctrle', label: '^E', text: '\x05' },
    { id: 'ctrlw', label: '^W', text: '\x17' },
    { id: 'ctrlu', label: '^U', text: '\x15' },
    { id: 'ctrlb', label: '^B', text: '\x02' },
    ...['P', 'Q', 'R', 'S'].map((c, i) => ({ id: `f${i + 1}`, label: `F${i + 1}`, text: `\x1bO${c}` })),
    ...[15, 17, 18, 19, 20, 21, 23, 24].map((n, i) => ({ id: `f${i + 5}`, label: `F${i + 5}`, text: `\x1b[${n}~` })),
    ...['_', '=', ';', ':', "'", '"', '`', '<', '>', '{', '}', '[', ']', '(', ')', '\\', '#', '@', '%', '^', '!', '+', '?'].map((c) => ({ id: c, label: c, text: c })),
  ]
</script>

<script lang="ts">
  import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, ClipboardPaste, Ellipsis, ListChecks, TextSelect } from '@lucide/svelte'
  import { api } from '../api'
  import { t } from '../i18n'
  import { mods, pasteInto, rowKey, textView } from '../sessions.svelte'
  import { ui } from '../state.svelte'

  let { tabKey }: { tabKey: number } = $props()

  const keys = $derived(rowKeys.filter((k) => ui.keyRow.includes(k.id)))
  const more = $derived(rowKeys.filter((k) => !ui.keyRow.includes(k.id)))
  let open = $state(false)
  const icons = { A: ArrowUp, B: ArrowDown, C: ArrowRight, D: ArrowLeft }

  async function press(k: RowKey) {
    if (k.mod) mods[k.mod] = !mods[k.mod]
    else if (k.paste) pasteInto(tabKey, await api.readClipboard().catch(() => ''))
    else if (k.select) {
      open = false
      textView.key = tabKey
    }
    else rowKey(tabKey, k)
  }
</script>

<!-- pointerdown is cancelled so the terminal keeps the focus and the phone keyboard stays open. -->
{#snippet key(k: RowKey)}
  <button
    class="mono"
    class:on={k.mod && mods[k.mod]}
    aria-pressed={k.mod ? mods[k.mod] : undefined}
    aria-label={k.paste ? t('session.paste') : k.hints ? t('session.hints') : k.select ? t('term.selectText') : k.label}
    onpointerdown={(e) => e.preventDefault()}
    onclick={() => press(k)}
  >
    {#if k.paste}<ClipboardPaste size={16} />{:else if k.select}<TextSelect size={16} />{:else if k.hints}<ListChecks size={16} />{:else if k.arrow && k.arrow in icons}{@const Icon = icons[k.arrow as 'A']}<Icon size={16} />{:else}{k.label}{/if}
  </button>
{/snippet}

{#if open}
  <div class="keygrid" role="toolbar" aria-label={t('session.moreKeys')}>
    {#each more as k (k.id)}{@render key(k)}{/each}
  </div>
{/if}
<div class="keyrow" role="toolbar" aria-label={t('session.keys')}>
  {#each keys as k (k.id)}{@render key(k)}{/each}
  <button
    class="more"
    class:on={open}
    aria-expanded={open}
    aria-label={t('session.moreKeys')}
    onpointerdown={(e) => e.preventDefault()}
    onclick={() => (open = !open)}
  ><Ellipsis size={16} /></button>
</div>

<style>
  .keyrow {
    display: flex;
    gap: 4px;
    padding: 6px var(--space-2);
    overflow-x: auto;
    border-top: 1px solid var(--border);
    background: var(--sidebar);
  }
  button {
    flex: 1 0 auto;
    min-width: 40px;
    height: 36px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text);
    font-size: 13px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    touch-action: manipulation;
  }
  .keygrid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(46px, 1fr));
    gap: 4px;
    max-height: calc(var(--app-h, 100dvh) * 0.4);
    padding: 6px var(--space-2);
    overflow-y: auto;
    border-top: 1px solid var(--border);
    background: var(--sidebar);
  }
  .keygrid button {
    min-width: 0;
  }
  .more {
    flex: 0 0 auto;
    position: sticky;
    right: 0;
  }
  button.on {
    background: var(--accent);
    color: var(--on-accent);
    border-color: var(--accent);
  }
</style>
