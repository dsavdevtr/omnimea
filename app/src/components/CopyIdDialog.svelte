<!-- ssh-copy-id from the vault: add a key to a host's authorized keys, and log in with it. -->
<script lang="ts">
  import { api, errorText, type HostView, type KeyView } from '../api'
  import { t } from '../i18n'
  import { trusting } from '../trust.svelte'
  import Dialog from './Dialog.svelte'

  let { keyView, hosts, onclose }: { keyView: KeyView; hosts: HostView[]; onclose: () => void } = $props()

  // svelte-ignore state_referenced_locally
  let host = $state(hosts[0]?.id ?? '')
  let useIt = $state(true)
  let error = $state('')
  let done = $state('')
  let busy = $state(false)

  async function send() {
    if (done) return onclose()
    busy = true
    error = ''
    try {
      const added = await trusting((accept) => api.copyId(host, keyView.id, accept, useIt))
      const name = hosts.find((h) => h.id === host)?.name ?? host
      done = t(added ? 'copyId.added' : 'copyId.present', { host: name })
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }
</script>

<Dialog title={t('copyId.title', { key: keyView.name })} onclose={onclose} onsubmit={send} submit={done ? t('copyId.done') : t('copyId.send')} {error} {busy} width={480}>
  {#if done}
    <p class="hint wide ok" role="status">{done}</p>
  {:else}
    <label class="wide">{t('field.host')}
      <select class="input" bind:value={host}>
        {#each hosts as h}<option value={h.id}>{h.name}</option>{/each}
      </select>
    </label>
    <label class="check wide"><input type="checkbox" bind:checked={useIt} />{t('copyId.useIt')}</label>
    <p class="hint wide">{t('copyId.hint')}</p>
  {/if}
</Dialog>

<style>
  .ok {
    color: var(--success) !important;
  }
</style>
