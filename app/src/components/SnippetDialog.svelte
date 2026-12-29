<!-- Create or edit a snippet: a command with {{variables}}, tags, and a "dangerous" mark. -->
<script lang="ts">
  import { api, errorText, type SnippetView } from '../api'
  import { t } from '../i18n'
  import { snippetsChanged, variables } from '../snippets.svelte'
  import { QUICK_TAG } from '../quickactions'
  import Dialog from './Dialog.svelte'

  let { snippet, onclose }: { snippet?: SnippetView; onclose: (changed: boolean) => void } = $props()

  // svelte-ignore state_referenced_locally
  const x = snippet
  let name = $state(x?.name ?? '')
  let command = $state(x?.command ?? '')
  let tags = $state(x?.tags.filter((s) => s.toLowerCase() !== QUICK_TAG).join(', ') ?? '')
  let quick = $state(x?.tags.some((s) => s.toLowerCase() === QUICK_TAG) ?? false)
  let dangerous = $state(x?.dangerous ?? false)
  let error = $state('')
  let busy = $state(false)
  const vars = $derived(variables(command))

  async function run(action: () => Promise<unknown>) {
    busy = true
    error = ''
    try {
      await action()
      snippetsChanged.version++
      onclose(true)
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }
  const save = () =>
    run(() => api.saveSnippet({ id: x?.id, name, command, tags: [...tags.split(',').map((s) => s.trim()).filter((s) => s && s.toLowerCase() !== QUICK_TAG), ...(quick ? [QUICK_TAG] : [])], dangerous }))
</script>

<Dialog title={x ? x.name : t('snippets.new')} onclose={() => onclose(false)} onsubmit={save} ondelete={x && (() => run(() => api.deleteRecord(x.id)))} {error} {busy} width={600}>
  <label class="wide">{t('field.name')}<input class="input" bind:value={name} required /></label>
  <label class="wide">{t('snippets.command')}
    <textarea class="input mono" rows="4" spellcheck="false" bind:value={command} placeholder={'sudo systemctl restart {{service}}'}></textarea>
  </label>
  <p class="hint wide">{vars.length ? t('snippets.vars', { vars: vars.join(', ') }) : t('snippets.varsHint')}</p>
  <label class="wide">{t('field.tags')}<input class="input" bind:value={tags} /></label>
  <label class="check wide"><input type="checkbox" bind:checked={quick} />{t('snippets.quick')}</label>
  <label class="check wide"><input type="checkbox" bind:checked={dangerous} />{t('snippets.markDangerous')}</label>
</Dialog>
