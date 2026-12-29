<script lang="ts">
  import { ArrowDown, ArrowRight, ArrowUp, Pencil, Plus } from '@lucide/svelte'
  import { onDestroy } from 'svelte'
  import { api, errorCode, errorText, type HostView, type TunnelStatus, type TunnelView } from '../api'
  import TunnelDialog from '../components/TunnelDialog.svelte'
  import { bytes, plural, t } from '../i18n'
  import { ui } from '../state.svelte'
  import { trusting } from '../trust.svelte'
  import { whileVisible } from '../visible'

  let tunnels = $state<TunnelView[]>([])
  let hosts = $state<HostView[]>([])
  let status = $state<Record<string, TunnelStatus>>({})
  let errors = $state<Record<string, string>>({})
  let busy = $state<Record<string, boolean>>({})
  let dialog = $state<null | { tunnel?: TunnelView }>(ui.create === 'tunnel' ? {} : null)
  ui.create = ''

  let error = $state('')

  async function load() {
    try {
      ;[tunnels, hosts] = await Promise.all([api.tunnels(), api.hosts()])
    } catch (e) {
      error = errorText(e)
    }
    await poll()
  }
  async function poll() {
    try {
      status = Object.fromEntries((await api.tunnelStatus()).map((s) => [s.id, s]))
    } catch (e) {
      error = errorText(e)
    }
  }
  load()
  onDestroy(whileVisible(poll, 1500))

  const letter = { local: 'L', remote: 'R', dynamic: 'D' } as const
  const hostName = (id: string) => hosts.find((h) => h.id === id)?.name ?? id
  const conns = (n: number) => plural(n, ['соединение', 'соединения', 'соединений'], ['connection', 'connections'])

  async function toggle(x: TunnelView) {
    busy[x.id] = true
    errors[x.id] = ''
    try {
      if (status[x.id]) await api.stopTunnel(x.id)
      else await trusting((accept) => api.startTunnel(x.id, accept))
      await poll()
    } catch (e) {
      // Declining an unknown host key is the user's choice, not an error to show.
      if (errorCode(e) !== 'host_key_unknown') errors[x.id] = errorText(e)
    } finally {
      busy[x.id] = false
    }
  }
</script>

<div class="page">
  <div class="page-head">
    <h1>{t('tunnels.title')}</h1>
    <span class="spacer"></span>
    <button class="btn accent" onclick={() => (dialog = {})} disabled={!hosts.length}><Plus size={16} />{t('tunnels.new')}</button>
  </div>
  {#if error}<p class="page-error" role="alert">{error}</p>{/if}
  <table class="table">
    <thead>
      <tr>
        <th style="width:52px"></th>
        <th>{t('tunnels.name')}</th>
        <th>{t('tunnels.route')}</th>
        <th>{t('tunnels.via')}</th>
        <th>{t('tunnels.traffic')}</th>
        <th style="width:44px"></th>
      </tr>
    </thead>
    <tbody>
      {#each tunnels as x (x.id)}
        {@const s = status[x.id]}
        <tr class:off={!s}>
          <td>
            <button class="switch" class:on={!!s} onclick={() => toggle(x)} disabled={busy[x.id]} role="switch" aria-checked={!!s} aria-label={x.name}></button>
          </td>
          <td>
            <div class="name">
              <span class="badge" class:accent={!!s}>{letter[x.kind]}</span>
              <strong>{x.name}</strong>
            </div>
            <div class="muted kind">{t(`tunnels.${letter[x.kind]}`)}</div>
          </td>
          <td>
            <span class="mono route">
              {x.kind === 'remote' ? t('tunnels.server') : x.bind_address}:{s?.port || x.bind_port}
              <ArrowRight size={13} class="muted" />
              {x.kind === 'dynamic' ? 'SOCKS5' : `${x.target_host}:${x.target_port}`}
            </span>
          </td>
          <td class="nowrap">{hostName(x.host)}</td>
          <td>
            {#if errors[x.id]}
              <span class="err" role="alert">{errors[x.id]}</span>
            {:else if s}
              <span class="traffic">
                <span><ArrowUp size={12} />{bytes(s.sent)}</span>
                <span><ArrowDown size={12} />{bytes(s.received)}</span>
                <span class="muted">{conns(s.active)}</span>
              </span>
              <!-- One connection's failure (a client that hung up) does not hide a working tunnel. -->
              {#if s.last_error}<span class="last-err" title={s.last_error}>{t('tunnels.lastError')}: {s.last_error}</span>{/if}
            {:else}
              <span class="muted">—</span>
            {/if}
          </td>
          <td>
            <button class="btn ghost icon" onclick={() => (dialog = { tunnel: x })} aria-label="{t('host.edit')} {x.name}"><Pencil size={15} /></button>
          </td>
        </tr>
      {:else}
        <tr><td colspan="6" class="muted">{t('tunnels.empty')}</td></tr>
      {/each}
    </tbody>
  </table>
</div>

{#if dialog}
  <TunnelDialog tunnel={dialog.tunnel} {hosts} onclose={(changed) => ((dialog = null), changed && load())} />
{/if}

<style>
  .name {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .name strong {
    font-weight: 600;
    white-space: nowrap;
  }
  .nowrap {
    white-space: nowrap;
  }
  .kind {
    font-size: var(--font-size-xs);
    margin-top: 2px;
    margin-left: 30px;
  }
  .route {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--font-size-sm);
  }
  .traffic {
    display: flex;
    gap: var(--space-3);
    font-size: var(--font-size-sm);
  }
  .traffic span {
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }
  .err {
    display: block;
    max-width: 360px;
    color: var(--danger);
    font-size: var(--font-size-sm);
    overflow-wrap: anywhere;
  }
  .last-err {
    display: block;
    max-width: 240px;
    margin-top: 2px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-3);
    font-size: var(--font-size-xs);
  }
  tr.off td {
    color: var(--text-3);
  }
</style>
