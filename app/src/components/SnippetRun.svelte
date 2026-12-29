<!-- Fill a snippet's variables, see the final command, then type it into the session (or run it). -->
<script lang="ts">
  import { TriangleAlert } from '@lucide/svelte'
  import type { SnippetView } from '../api'
  import { confirm } from '../confirm.svelte'
  import { t } from '../i18n'
  import { sessions, typeInto } from '../sessions.svelte'
  import { fill, running, variables } from '../snippets.svelte'
  import Dialog from './Dialog.svelte'

  let { snippet }: { snippet: SnippetView } = $props()

  // svelte-ignore state_referenced_locally
  const names = variables(snippet.command)
  let values = $state<Record<string, string>>(Object.fromEntries(names.map((n) => [n, ''])))
  let error = $state('')
  const tab = $derived(sessions.tabs.find((x) => x.key === sessions.active))
  const command = $derived(fill(snippet.command, values))
  const close = () => (running.snippet = null)

  async function go(run: boolean) {
    if (!tab || tab.state !== 'open') return void (error = t('snippets.noSession'))
    if (names.some((n) => !values[n].trim())) return void (error = t('snippets.fillAll'))
    // A dangerous command on a production server is run only after asking.
    if (run && snippet.dangerous && tab.host.prod && !(await confirm(t('snippets.dangerTitle'), t('snippets.danger', { host: tab.host.name, command }), t('snippets.run'))))
      return
    if (typeInto(tab.key, run ? command + '\r' : command)) close()
    else error = t('snippets.noSession')
  }
</script>

<Dialog title={snippet.name} onclose={close} onsubmit={() => go(false)} submit={t('snippets.insert')} {error} width={560}>
  {#each names as n}
    <label class="wide">{n}<input class="input mono" bind:value={values[n]} required /></label>
  {/each}
  <pre class="wide preview mono">{command}</pre>
  {#if snippet.dangerous}<p class="hint wide danger-note"><TriangleAlert size={14} /> {t('snippets.dangerous')}</p>{/if}
  <p class="hint wide">{tab ? t('snippets.into', { host: tab.host.name }) : t('snippets.noSession')}</p>
  <div class="wide run"><button type="button" class="btn" class:danger={snippet.dangerous} onclick={() => go(true)}>{t('snippets.run')}</button></div>
</Dialog>

<style>
  .preview {
    margin: 0;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface);
    font-size: var(--font-size-sm);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .danger-note {
    color: var(--danger) !important;
  }
  .run {
    display: flex;
    justify-content: flex-end;
  }
</style>
