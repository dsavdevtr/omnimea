<!-- An identity: a user with a password and/or key, for many hosts at once. The password is write-only. -->
<script lang="ts">
  import Secret from './Secret.svelte'
  import { api, errorText, type IdentityView, type KeyView } from '../api'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let { identity, keys, onclose }: { identity?: IdentityView; keys: KeyView[]; onclose: (changed: boolean) => void } = $props()

  // svelte-ignore state_referenced_locally
  const x = identity
  let name = $state(x?.name ?? '')
  let user = $state(x?.user ?? '')
  let key = $state(x?.key ?? '')
  let password = $state('')
  let clearPassword = $state(false)
  let error = $state('')
  let busy = $state(false)

  async function run(action: () => Promise<unknown>) {
    busy = true
    error = ''
    try {
      await action()
      password = ''
      onclose(true)
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }
  const save = () =>
    run(() =>
      api.saveIdentity({ id: x?.id, name, user: user || undefined, key: key || undefined, password: password || undefined, clear_password: clearPassword }),
    )
</script>

<Dialog title={x ? x.name : t('identity.new')} onclose={() => onclose(false)} onsubmit={save} ondelete={x && (() => run(() => api.deleteRecord(x.id)))} {error} {busy} width={520}>
  <label class="wide">{t('field.name')}<input class="input" bind:value={name} required /></label>
  <label class="wide2">{t('field.user')}<input class="input" bind:value={user} /></label>
  <label>{t('field.key')}
    <select class="input" bind:value={key}>
      <option value="">—</option>
      {#each keys as k}<option value={k.id}>{k.name}</option>{/each}
    </select>
  </label>
  <label class="wide">{t('field.password')}
    <Secret autocomplete="new-password" bind:value={password} disabled={clearPassword} placeholder={x?.has_password ? t('field.passwordKept') : ''} />
  </label>
  {#if x?.has_password}<label class="check wide"><input type="checkbox" bind:checked={clearPassword} />{t('field.clearPassword')}</label>{/if}
  <p class="hint wide">{t('identity.hint')}</p>
</Dialog>
