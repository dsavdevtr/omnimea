<!-- A Quick Start vault gets its master password: the password twice, then the 24 recovery words,
     which stay on screen until they are marked as written down (only then can copies leave this
     device: the Rust side refuses them for a Quick Start vault). -->
<script lang="ts">
  import { TriangleAlert } from '@lucide/svelte'
  import { api, errorText } from '../api'
  import Dialog from './Dialog.svelte'
  import PasswordMeter from './PasswordMeter.svelte'
  import Secret from './Secret.svelte'
  import Words from './Words.svelte'
  import { t } from '../i18n'
  import { ui } from '../state.svelte'

  let { onclose, ondone }: { onclose: () => void; ondone?: () => void } = $props()

  let password = $state('')
  let repeat = $state('')
  let busy = $state(false)
  let error = $state('')
  let words = $state<string[]>([])
  let written = $state(false)

  function close() {
    if (words.length && !written) return
    onclose()
  }

  async function submit() {
    if (words.length) return close()
    error = ''
    if (password !== repeat) return void (error = t('unlock.mismatch'))
    busy = true
    try {
      words = (await api.promoteQuickStart(password)).split(/\s+/).filter(Boolean)
      password = repeat = ''
      ui.changes++
      ondone?.()
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }
</script>

<Dialog
  title={words.length ? t('quickStart.wordsTitle') : t('quickStart.title')}
  onclose={close}
  onsubmit={submit}
  {error}
  busy={busy || (words.length > 0 && !written)}
  submit={words.length ? t('unlock.continue') : t('quickStart.setup')}
  width={560}
>
  {#if words.length}
    <p class="wide lead"><TriangleAlert size={16} />{t('quickStart.wordsLead')}</p>
    <div class="wide"><Words {words} /></div>
    <label class="check wide"><input type="checkbox" bind:checked={written} />{t('create.check')}</label>
  {:else}
    <p class="wide muted">{t('quickStart.hint')}</p>
    <label class="wide">
      {t('unlock.newPassword')}
      <Secret autocomplete="new-password" bind:value={password} required />
    </label>
    <label class="wide">
      {t('unlock.repeat')}
      <Secret autocomplete="new-password" bind:value={repeat} required />
    </label>
    <PasswordMeter bind:password bind:repeat />
  {/if}
</Dialog>

<style>
  .lead {
    display: flex;
    gap: var(--space-2);
    margin: 0;
  }
  .lead :global(svg) {
    flex: none;
    color: var(--warning);
    margin-top: 2px;
  }
  .check {
    display: flex;
    gap: var(--space-2);
    align-items: center;
  }
</style>
