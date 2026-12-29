<!-- The frame a session's terminal is shown in; the xterm itself lives in sessions.svelte.ts as long as its tab. -->
<script lang="ts">
  import { api } from '../api'
  import { t } from '../i18n'
  import { tick } from 'svelte'
  import { ClipboardPaste, Copy, FileText, LoaderCircle, RotateCw, TextSelect, WifiOff, X } from '@lucide/svelte'
  import ContextMenu, { type MenuItem } from './ContextMenu.svelte'
  import {
    attach, cancelPaste, clearTermSelection, copyFromTerm, focusTerm, heldScreens, pasteJobs, LOCAL, mouseTaken, osc52Allowed, pasteClipboardInto, reconnectTab, sessions, setOsc52Allowed, refit, retheme, rowKey, scrollCli, selectAllIn, selectAt, inScrollback, swipeScrolls, termFontSize, termSelection, termText, textView, wheelInto,
  } from '../sessions.svelte'
  import { registerBackHandler, ui, uiZoom } from '../state.svelte'
  import { whileVisible } from '../visible'

  let { tabKey }: { tabKey: number } = $props()
  let el: HTMLDivElement

  $effect(() => {
    attach(tabKey, el)
  })
  $effect(() => {
    const ro = new ResizeObserver(() => refit(tabKey))
    ro.observe(el)
    return () => ro.disconnect()
  })
  $effect(() => {
    void [ui.theme, ui.accent, ui.fontSize, ui.uiSize, ui.termScheme]
    retheme()
  })
  // Touch: a sideways swipe moves the cursor (an arrow key per STEP px), a pinch sets the font
  // size, a long press selects the word there (dragging on, up to the finger) and copies it on
  // release. Up and down are xterm's scrolling in the shell; in a full-screen program (tmux, an
  // agent's TUI) there is no scrollback, so they scroll tmux's history or go to the program as the
  // wheel (scrollCli, wheelInto). Caught before xterm (capture) when ours.
  const STEP = 24
  let copied = $state<'' | 'ok' | 'failed'>('')
  const flashCopied = (e?: Event) => {
    copied = (e as CustomEvent | undefined)?.detail === false ? 'failed' : 'ok'
    setTimeout(() => (copied = ''), 1400)
  }
  const copyText = (text: string) => api.writeClipboard(text).then(() => flashCopied(), () => flashCopied(new CustomEvent('x', { detail: false })))

  // Touch selection (a long press, then the finger): kept with a bar to copy it, not copied by
  // itself. The text is kept here too: the terminal drops its highlight when its rows change (the
  // keyboard) or something is typed.
  let picked = $state('')
  const dropPicked = () => {
    picked = ''
    clearTermSelection(tabKey)
  }

  // The text view: the session's whole text (tmux's history too) as ordinary text, selected as
  // much as wanted, by the system's handles on a phone or the mouse; copied from its bar, the
  // right-click menu or Ctrl+C. Opened from the menus and the key row (textView.key).
  let tvText = $state<string | null>(null)
  let tvSel = $state('')
  let tvEl = $state<HTMLPreElement>()
  const tvOpen = $derived(textView.key === tabKey)
  function openTextView() {
    picked = ''
    textView.key = tabKey
  }
  function closeTextView() {
    if (textView.key === tabKey) textView.key = -1
  }
  $effect(() => {
    if (!tvOpen) return void ((tvText = null), (tvSel = ''))
    let gone = false
    // The phone keyboard goes down: the text is read, not typed into.
    ;(document.activeElement as HTMLElement | null)?.blur?.()
    void termText(tabKey).then(async (text) => {
      if (gone) return
      tvText = text
      await tick()
      // The end first: what the screen showed is at the bottom.
      if (tvEl) tvEl.scrollTop = tvEl.scrollHeight
    })
    const onSel = () => {
      const sel = document.getSelection()
      tvSel = sel && tvEl && !sel.isCollapsed && tvEl.contains(sel.anchorNode) ? sel.toString() : ''
    }
    document.addEventListener('selectionchange', onSel)
    const unBack = registerBackHandler(() => (closeTextView(), true))
    return () => {
      gone = true
      document.removeEventListener('selectionchange', onSel)
      unBack()
    }
  })
  const tvCopy = () => void copyText(tvSel || tvText || '')
  function tvSelectAll() {
    if (!tvEl) return
    const r = document.createRange()
    r.selectNodeContents(tvEl)
    const sel = document.getSelection()
    sel?.removeAllRanges()
    sel?.addRange(r)
  }
  function tvKey(e: KeyboardEvent) {
    const copy = (e.code === 'KeyC' && (e.ctrlKey || e.metaKey)) || (e.code === 'Insert' && e.ctrlKey)
    if (copy) {
      e.preventDefault()
      tvCopy()
    } else if (e.code === 'KeyA' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault()
      tvSelectAll()
    } else if (e.key === 'Escape') {
      e.preventDefault()
      closeTextView()
      focusTerm(tabKey)
    }
  }
  function tvMenu(e: MouseEvent) {
    if (matchMedia('(pointer: coarse)').matches) return
    e.preventDefault()
    menu = {
      x: e.clientX,
      y: e.clientY,
      items: [
        { label: t('term.copy'), icon: Copy, keys: 'Ctrl+C', disabled: !tvSel, run: tvCopy },
        { label: t('term.selectAll'), icon: TextSelect, keys: 'Ctrl+A', run: tvSelectAll },
      ],
    }
  }

  // A connection lost under a full-screen program: its last screen stays, with the reconnection
  // over it (sessions.svelte.ts, heldScreens).
  const held = $derived(heldScreens[tabKey])
  const heldTab = $derived(sessions.tabs.find((x) => x.key === tabKey))
  let now = $state(Date.now())
  $effect(() => {
    if (!held) return
    return whileVisible(() => (now = Date.now()), 500)
  })
  const heldLeft = $derived(held ? Math.max(0, Math.ceil((held.at - now) / 1000)) : 0)

  // A mouse's right click: copy (when something is selected), paste, select all, the text view.
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null)
  // Whether the host's programs may copy (OSC 52): asked on their first try, changed here.
  function osc52Item(): MenuItem[] {
    const host = sessions.tabs.find((x) => x.key === tabKey)?.host
    if (!host || host.id === LOCAL || !osc52Allowed(host.id)) return []
    return ['separator', { label: t('term.osc52Off'), run: () => setOsc52Allowed(host.id, false) }]
  }

  function openMenu(e: MouseEvent) {
    if (matchMedia('(pointer: coarse)').matches) return
    e.preventDefault()
    const selected = termSelection(tabKey) !== ''
    menu = {
      x: e.clientX,
      y: e.clientY,
      items: [
        { label: t('term.copy'), icon: Copy, keys: 'Ctrl+C', disabled: !selected, run: () => void copyFromTerm(tabKey) },
        { label: t('term.paste'), icon: ClipboardPaste, keys: 'Ctrl+Shift+V', run: () => void pasteClipboardInto(tabKey) },
        'separator',
        { label: t('term.selectAll'), icon: TextSelect, run: () => selectAllIn(tabKey) },
        // More than the screen holds (tmux keeps its history to itself): as ordinary text.
        { label: t('term.textView'), icon: FileText, run: openTextView },
        // The program takes the mouse: on a Mac a drag is the program's (Option + drag selects here);
        // elsewhere a drag selects here anyway (see below).
        ...(mouseTaken(tabKey) && !selected && /Mac/.test(navigator.platform || '') ? (['separator', { label: t('term.shiftSelect'), disabled: true, run: () => {} }] as MenuItem[]) : []),
        ...osc52Item(),
      ],
    }
  }
  // The right button is ours (the menu) even when the program reads the mouse: otherwise tmux or
  // an agent's TUI takes the click and drops what was selected.
  $effect(() => {
    const own = (e: MouseEvent) => {
      if (e.button === 2 && !matchMedia('(pointer: coarse)').matches) e.stopPropagation()
    }
    el.addEventListener('mousedown', own, { capture: true })
    el.addEventListener('mouseup', own, { capture: true })
    return () => {
      el.removeEventListener('mousedown', own, { capture: true })
      el.removeEventListener('mouseup', own, { capture: true })
    }
  })
  // xterm keeps the links of the row the pointer was last on. A full-screen program (tmux) draws new
  // text in the same row, and a press then met the old links: the row is read again at the press.
  // Told to xterm's screen only (no bubbling), so the program gets no mouse report of it.
  $effect(() => {
    const reread = (e: MouseEvent) => {
      const screen = (e.target as Element | null)?.closest?.('.xterm-screen')
      if (e.button !== 0 || !screen) return
      const box = screen.getBoundingClientRect()
      const away = e.clientY - box.top > box.height / 2 ? box.top + 2 : box.bottom - 2
      for (const clientY of [away, e.clientY]) screen.dispatchEvent(new MouseEvent('mousemove', { clientX: e.clientX, clientY, ctrlKey: e.ctrlKey, metaKey: e.metaKey, view: window }))
    }
    el.addEventListener('mousedown', reread, { capture: true })
    return () => el.removeEventListener('mousedown', reread, { capture: true })
  })
  // A program that reads the mouse (tmux with `mouse on`, an agent's TUI) would take a drag as its
  // own selection, which tmux copies and drops at once on release. A drag selects in the terminal
  // instead and stays selected until copied (right click, Ctrl+C, Ctrl+Shift+C, Ctrl+Insert); a
  // plain click still goes to the program. Done by handing xterm the press with Shift, its own way
  // to select over such a program. Not on a Mac (Option is that key there) or a touch screen.
  $effect(() => {
    if (matchMedia('(pointer: coarse)').matches || /Mac/.test(navigator.platform || '')) return
    let passing = false
    let down: { e: MouseEvent; target: EventTarget } | null = null
    const like = (type: string, e: MouseEvent, shift: boolean) =>
      new MouseEvent(type, {
        bubbles: true, cancelable: true, composed: true, view: window, detail: e.detail,
        screenX: e.screenX, screenY: e.screenY, clientX: e.clientX, clientY: e.clientY,
        ctrlKey: e.ctrlKey, altKey: e.altKey, metaKey: e.metaKey, shiftKey: shift, button: e.button, buttons: e.buttons,
      })
    const press = (e: MouseEvent) => {
      if (passing || e.button !== 0 || e.shiftKey || !e.target || !mouseTaken(tabKey)) return
      if (!(e.target as Element).closest?.('.xterm-screen')) return
      e.stopPropagation()
      e.preventDefault()
      down = { e, target: e.target }
      passing = true
      try {
        e.target.dispatchEvent(like('mousedown', e, true))
      } finally {
        passing = false
      }
    }
    const release = (e: MouseEvent) => {
      const d = down
      if (!d || e.button !== 0) return
      down = null
      if (Math.hypot(e.clientX - d.e.clientX, e.clientY - d.e.clientY) > 3 || termSelection(tabKey)) return
      // A click: to the program as it was, once xterm has ended its (empty) selection.
      setTimeout(() => {
        passing = true
        try {
          d.target.dispatchEvent(like('mousedown', d.e, false))
          d.target.dispatchEvent(like('mouseup', e, false))
        } finally {
          passing = false
        }
      })
    }
    el.addEventListener('mousedown', press, { capture: true })
    window.addEventListener('mouseup', release, { capture: true })
    return () => {
      el.removeEventListener('mousedown', press, { capture: true })
      window.removeEventListener('mouseup', release, { capture: true })
    }
  })
  $effect(() => {
    el.addEventListener('omnimea-copied', flashCopied)
    return () => el.removeEventListener('omnimea-copied', flashCopied)
  })
  $effect(() => {
    type Gesture = { x: number; y: number; sent: number; sideways: boolean; upDown?: boolean; dist?: number; size: number; held?: boolean; text?: string; timer?: number; lastY: number; at: number; speed: number }
    let g: Gesture | null = null
    // A row per row height: the finger moving down shows what came before.
    const rowPx = () => Math.max(8, termFontSize() * 1.25)
    /** The scrollback goes on after a flick, slowing down (px/ms), until it stops or is touched. */
    let gliding = 0
    const glide = (speed: number) => {
      let last = performance.now()
      let px = 0
      const step = (now: number) => {
        const dt = Math.min(50, now - last)
        last = now
        px += speed * dt
        speed *= Math.pow(0.996, dt)
        const rows = Math.trunc(px / rowPx())
        px -= rows * rowPx()
        if (rows) scrollCli(tabKey, rows)
        if (Math.abs(speed) > 0.05 && inScrollback(tabKey)) gliding = requestAnimationFrame(step)
      }
      gliding = requestAnimationFrame(step)
    }
    const apart = (t: TouchList) => Math.hypot(t[0].clientX - t[1].clientX, t[0].clientY - t[1].clientY)
    const start = (e: TouchEvent) => {
      const t = e.touches
      // A new touch on the terminal lets the last selection go (its bar too).
      if (picked) dropPicked()
      if (g?.timer) clearTimeout(g.timer)
      cancelAnimationFrame(gliding)
      g = { lastY: t[0].clientY, at: e.timeStamp, speed: 0, x: t[0].clientX, y: t[0].clientY, sent: 0, sideways: false, dist: t.length === 2 ? apart(t) : undefined, size: ui.fontSize }
      const here = g
      if (t.length === 1)
        here.timer = window.setTimeout(() => {
          here.held = true
          here.text = selectAt(tabKey, here)
          navigator.vibrate?.(20)
        }, 500)
    }
    const move = (e: TouchEvent) => {
      if (!g) return
      const t = e.touches
      if (g.held) {
        e.preventDefault()
        e.stopPropagation()
        g.text = selectAt(tabKey, g, { x: t[0].clientX, y: t[0].clientY })
        return
      }
      if (Math.hypot(t[0].clientX - g.x, t[0].clientY - g.y) > 10) clearTimeout(g.timer)
      if (t.length === 2 && g.dist) {
        e.preventDefault()
        e.stopPropagation()
        ui.fontSize = Math.min(20, Math.max(10, Math.round((g.size * apart(t)) / g.dist)))
        return
      }
      const dx = t[0].clientX - g.x
      const dy = t[0].clientY - g.y
      if (!g.sideways && !g.upDown && Math.abs(dx) > 16 && Math.abs(dx) > 2 * Math.abs(dy)) g.sideways = true
      if (!g.sideways && !g.upDown && Math.abs(dy) > 10 && Math.abs(dy) > Math.abs(dx) && swipeScrolls(tabKey)) g.upDown = true
      if (g.upDown) {
        e.preventDefault()
        e.stopPropagation()
        const dt = e.timeStamp - g.at
        if (dt > 0) g.speed = 0.6 * ((t[0].clientY - g.lastY) / dt) + 0.4 * g.speed
        g.lastY = t[0].clientY
        g.at = e.timeStamp
        const rows = Math.trunc(dy / rowPx())
        const step = rows - g.sent
        if (step) {
          g.sent = rows
          if (!scrollCli(tabKey, step)) wheelInto(tabKey, step, t[0].clientX, t[0].clientY)
        }
        return
      }
      if (!g.sideways) return
      e.preventDefault()
      e.stopPropagation()
      const steps = Math.trunc(dx / STEP)
      for (; g.sent < steps; g.sent++) rowKey(tabKey, { arrow: 'C' })
      for (; g.sent > steps; g.sent--) rowKey(tabKey, { arrow: 'D' })
    }
    const end = (e: TouchEvent) => {
      clearTimeout(g?.timer)
      if (g?.held) {
        e.preventDefault()
        e.stopPropagation()
        // Not copied yet: the bar over the terminal copies it, or opens the whole text.
        if (g.text) picked = g.text
      } else if (g?.upDown && inScrollback(tabKey) && e.timeStamp - g.at < 80 && Math.abs(g.speed) > 0.25) glide(g.speed)
      g = null
    }
    el.addEventListener('touchstart', start, { passive: true, capture: true })
    el.addEventListener('touchmove', move, { passive: false, capture: true })
    el.addEventListener('touchend', end, { capture: true })
    // A touch the system took over (a notification pulled down): no late selection.
    const cancel = () => (clearTimeout(g?.timer), (g = null))
    el.addEventListener('touchcancel', cancel, { capture: true })
    return () => {
      cancel()
      cancelAnimationFrame(gliding)
      el.removeEventListener('touchstart', start, { capture: true })
      el.removeEventListener('touchmove', move, { capture: true })
      el.removeEventListener('touchend', end, { capture: true })
      el.removeEventListener('touchcancel', cancel, { capture: true })
    }
  })
</script>

<div class="term" class:held={!!held} bind:this={el} oncontextmenu={openMenu} role="presentation"></div>
{#if held && heldTab}
  <div class="held-bar" role="status">
    {#if heldTab.state === 'connecting'}
      <LoaderCircle size={14} class="spin" /><span class="grow">{t('term.heldConnecting')}{#if heldTab.stage}<small>{heldTab.stage}</small>{/if}</span>
    {:else if heldTab.state === 'closed' && heldLeft > 0}
      <LoaderCircle size={14} class="spin" /><span class="grow">{t('term.heldLost', { s: heldLeft })}{#if heldTab.failure}<small>{heldTab.failure}</small>{/if}</span>
    {:else}
      <WifiOff size={14} /><span class="grow">{t('term.heldClosed')}{#if heldTab.failure}<small>{heldTab.failure}</small>{/if}</span>
    {/if}
    {#if heldTab.state !== 'connecting'}
      <button type="button" class="btn primary small" onclick={() => reconnectTab(tabKey)}><RotateCw size={13} /><span>{t('session.reconnect')}</span></button>
    {/if}
    <small class="held-note">{t('term.heldNote')}</small>
  </div>
{/if}
{#if picked && !tvOpen}
  <div class="pick-bar" role="toolbar" aria-label={t('term.menu')}>
    <span class="pick-text mono">{picked.replace(/\s+/g, ' ').slice(0, 60)}</span>
    <button type="button" class="btn primary small" onpointerdown={(e) => e.preventDefault()} onclick={() => (void copyText(picked), dropPicked())}><Copy size={14} /><span>{t('term.copy')}</span></button>
    <button type="button" class="btn ghost small" onpointerdown={(e) => e.preventDefault()} onclick={openTextView}><FileText size={14} /><span>{t('term.textView')}</span></button>
    <button type="button" class="btn ghost icon small" onpointerdown={(e) => e.preventDefault()} onclick={dropPicked} aria-label={t('dialog.close')}><X size={14} /></button>
  </div>
{/if}
{#if tvOpen}
  <div class="textview" role="dialog" aria-modal="true" aria-label={t('term.textViewTitle')}>
    <div class="tv-head">
      <strong>{t('term.textViewTitle')}</strong>
      <span class="grow muted tv-hint">{t('term.textViewHint')}</span>
      <button type="button" class="btn primary small" disabled={!tvText} onclick={tvCopy}><Copy size={14} /><span>{tvSel ? t('term.copy') : t('term.copyAll')}</span></button>
      <button type="button" class="btn ghost small" disabled={!tvText} onclick={tvSelectAll}><TextSelect size={14} /><span>{t('term.selectAll')}</span></button>
      <button type="button" class="btn ghost icon small" onclick={() => (closeTextView(), focusTerm(tabKey))} aria-label={t('dialog.close')}><X size={16} /></button>
    </div>
    {#if tvText === null}
      <div class="tv-state muted"><LoaderCircle size={16} class="spin" /></div>
    {:else if !tvText}
      <div class="tv-state muted">{t('term.textEmpty')}</div>
    {:else}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
      <pre class="tv-body" bind:this={tvEl} tabindex="0" style:font-size="{termFontSize() / uiZoom()}px" onkeydown={tvKey} oncontextmenu={tvMenu}>{tvText}</pre>
    {/if}
  </div>
{/if}
{#if menu}<ContextMenu x={menu.x} y={menu.y} items={menu.items} label={t('term.menu')} onclose={() => ((menu = null), setTimeout(() => focusTerm(tabKey)))} />{/if}
{#if copied}<div class="copied" class:failed={copied === 'failed'} role="status">{t(copied === 'failed' ? 'term.copyFailed' : 'session.copied')}</div>{/if}
{#if pasteJobs[tabKey]}
  {@const job = pasteJobs[tabKey]}
  <div class="pasting" role="status">
    <LoaderCircle size={14} class="spin" />
    <span>{t('paste.progress', { done: job.done, total: job.total })}</span>
    <button type="button" class="btn ghost icon small" onclick={() => cancelPaste(tabKey)} aria-label={t('paste.stop')} title={t('paste.stop')}><X size={14} /></button>
  </div>
{/if}

<style>
  .held-bar,
  .pick-bar {
    position: absolute;
    left: 8px;
    right: 8px;
    top: 8px;
    z-index: 4;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 6px 8px 6px 12px;
    border-radius: var(--radius-md, 10px);
    background: var(--elevated);
    box-shadow: var(--shadow);
    font-size: var(--font-size-sm);
  }
  .held-bar .grow {
    flex: 1 1 140px;
    min-width: 0;
  }
  .pick-bar {
    flex-wrap: nowrap;
  }
  .pick-bar .pick-text {
    flex: 1 1 40px;
    min-width: 0;
  }
  .pick-bar .btn,
  .tv-head .btn {
    flex: none;
  }
  .held-bar small {
    display: block;
    color: var(--text-3);
  }
  .held-bar .held-note {
    flex-basis: 100%;
  }
  .pick-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-2);
  }
  .term.held {
    opacity: 0.55;
  }
  .textview {
    position: absolute;
    inset: 0;
    z-index: 5;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .tv-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
    background: var(--sidebar);
  }
  .tv-head .grow {
    flex: 1 1 120px;
    min-width: 0;
  }
  .tv-hint {
    font-size: var(--font-size-xs);
  }
  /* A phone: the buttons in one row; selecting there is the system's own. */
  @media (max-width: 560px) {
    .tv-head strong,
    .tv-hint {
      display: none;
    }
    .tv-head {
      flex-wrap: nowrap;
      justify-content: flex-end;
    }
  }
  .tv-state {
    display: flex;
    justify-content: center;
    padding: 24px;
  }
  .tv-body {
    flex: 1;
    margin: 0;
    padding: 10px 14px;
    overflow: auto;
    font-family: var(--font-mono);
    line-height: 1.3;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
    -webkit-touch-callout: default;
    touch-action: auto;
    color: var(--text);
    outline: none;
  }
  .copied {
    pointer-events: none;
    position: absolute;
    left: 50%;
    bottom: 16px;
    transform: translateX(-50%);
    padding: 4px 12px;
    border-radius: var(--radius-pill);
    background: var(--elevated);
    box-shadow: var(--shadow);
    font-size: var(--font-size-sm);
  }
  .pasting {
    position: absolute;
    right: 14px;
    bottom: 14px;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 4px 4px 12px;
    border-radius: var(--radius-pill);
    background: var(--elevated);
    box-shadow: var(--shadow);
    font-size: var(--font-size-sm);
  }
  .copied.failed {
    color: var(--danger);
  }
  .term {
    width: 100%;
    height: 100%;
    /* The interface's size (Settings) scales the page; the terminal has its own font size. */
    zoom: calc(1 / var(--ui-zoom, 1));
  }
  .term :global(.term-holder),
  .term :global(.xterm) {
    height: 100%;
  }
  .term :global(.xterm) {
    padding: 10px 0 0 14px;
  }
  /* The grey suggestion after the cursor (hints.svelte.ts). */
  .term :global(.xterm-decoration.ghost) {
    display: flex;
    align-items: center;
    color: var(--text-3);
    white-space: pre;
    overflow: visible;
    pointer-events: none;
    font-family: var(--font-mono);
  }
  .term :global(.xterm-viewport) {
    background: transparent !important;
  }
</style>
