<!-- Not part of the product: a bar for reviewing the mock-ups (screens, theme, language, accent). -->
<script lang="ts">
  import tokens from '../design/tokens.json'
  import { accents } from '../design/tokens'
  import { ui, type Screen } from '../state.svelte'

  const names: Record<Screen, string> = {
    unlock: 'Вход',
    create: 'Создание',
    hosts: 'Хосты',
    inbox: 'Агенты',
    session: 'Сессия',
    files: 'SFTP',
    editor: 'Редактор',
    tunnels: 'Туннели',
    keys: 'Ключи',
    snippets: 'Сниппеты',
    known: 'Known',
    sync: 'Синхр.',
    settings: 'Настройки',
  }
</script>

<div class="mockbar">
  <span class="tag">МАКЕТ</span>
  {#each Object.entries(names) as [s, n]}
    <button class:on={ui.screen === s} onclick={() => (ui.screen = s as Screen)}>{n}</button>
  {/each}
  <button onclick={() => (ui.palette = !ui.palette)}>Ctrl+K</button>
  <span class="sep"></span>
  <button onclick={() => (ui.theme = ui.theme === 'dark' ? 'light' : 'dark')}>{ui.theme === 'dark' ? '☾' : '☀'}</button>
  <button onclick={() => (ui.lang = ui.lang === 'ru' ? 'en' : 'ru')}>{ui.lang.toUpperCase()}</button>
  {#each accents as a}
    <button class="sw" class:on={ui.accent === a} style:background={tokens.accents[a].dark} onclick={() => (ui.accent = a)} aria-label={a}></button>
  {/each}
</div>

<style>
  .mockbar {
    position: fixed;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    z-index: 30;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 4px 6px;
    border-radius: 10px;
    background: #111;
    color: #ddd;
    font: 500 11px / 1 system-ui, sans-serif;
    box-shadow: 0 6px 24px rgba(0, 0, 0, 0.4);
    opacity: 0.92;
  }
  .tag {
    padding: 4px 6px;
    color: #f5c451;
    font-weight: 700;
    letter-spacing: 0.08em;
  }
  button {
    height: 24px;
    padding: 0 5px;
    white-space: nowrap;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: inherit;
    cursor: pointer;
  }
  button:hover,
  button.on {
    background: #333;
  }
  .sep {
    width: 1px;
    height: 16px;
    background: #444;
    margin: 0 4px;
  }
  .sw {
    width: 16px;
    height: 16px;
    padding: 0;
    border-radius: 50%;
  }
  .sw.on {
    outline: 2px solid #fff;
  }
</style>
