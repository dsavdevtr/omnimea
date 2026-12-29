<!-- Create or edit a tunnel: -L, -R or -D through one of the vault's hosts. -->
<script lang="ts">
  import { api, errorText, type HostView, type TunnelKind, type TunnelView } from '../api'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let { tunnel, hosts, onclose }: { tunnel?: TunnelView; hosts: HostView[]; onclose: (changed: boolean) => void } = $props()

  // svelte-ignore state_referenced_locally
  const [x, first] = [tunnel, hosts[0]?.id ?? '']
  let name = $state(x?.name ?? '')
  let host = $state(x?.host ?? first)
  let kind = $state<TunnelKind>(x?.kind ?? 'local')
  let bindAddress = $state(x && x.bind_address !== '127.0.0.1' ? x.bind_address : '')
  let bindPort = $state(x ? String(x.bind_port) : '')
  let targetHost = $state(x?.target_host ?? '')
  let targetPort = $state(x?.target_port ? String(x.target_port) : '')
  let error = $state('')
  let busy = $state(false)

  async function run(action: () => Promise<unknown>) {
    busy = true
    error = ''
    try {
      await action()
      onclose(true)
    } catch (err) {
      error = errorText(err)
    } finally {
      busy = false
    }
  }

  const save = () =>
    run(() =>
      api.saveTunnel({
        id: x?.id,
        name,
        host,
        kind,
        bind_address: bindAddress || undefined,
        bind_port: Number(bindPort),
        target_host: kind === 'dynamic' ? undefined : targetHost,
        target_port: kind === 'dynamic' || !targetPort ? undefined : Number(targetPort),
      }),
    )
</script>

<Dialog
  title={x ? x.name : t('tunnels.new')}
  onclose={() => onclose(false)}
  onsubmit={save}
  ondelete={x && (() => run(() => api.deleteRecord(x.id)))}
  {error}
  {busy}
  width={560}
>
  <label class="wide">{t('field.name')}<input class="input" bind:value={name} required /></label>
  <label class="wide2">{t('field.host')}
    <select class="input" bind:value={host}>
      {#each hosts as h}<option value={h.id}>{h.name}</option>{/each}
    </select>
  </label>
  <label>{t('field.tunnelType')}
    <select class="input" bind:value={kind}>
      <option value="local">-L {t('tunnels.L')}</option>
      <option value="remote">-R {t('tunnels.R')}</option>
      <option value="dynamic">-D {t('tunnels.D')}</option>
    </select>
  </label>
  <p class="hint wide">{t(`tunnels.hint.${kind}`)}</p>
  <label class="wide2">{t('field.bindAddress')}<input class="input mono" bind:value={bindAddress} placeholder="127.0.0.1" /></label>
  <label>{t('field.bindPort')}<input class="input mono" bind:value={bindPort} inputmode="numeric" required /></label>
  {#if kind !== 'dynamic'}
    <label class="wide2">{t('field.targetHost')}<input class="input mono" bind:value={targetHost} placeholder="localhost" required /></label>
    <label>{t('field.targetPort')}<input class="input mono" bind:value={targetPort} inputmode="numeric" required /></label>
  {/if}
</Dialog>
