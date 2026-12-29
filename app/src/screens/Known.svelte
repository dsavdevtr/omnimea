<!-- Accepted server keys. Deleting one (a reinstalled server) makes the next connection ask again. -->
<script lang="ts">
  import { ShieldAlert, ShieldCheck, Trash2 } from '@lucide/svelte'
  import { api, errorText, type HostView, type KnownHostView } from '../api'
  import { confirm } from '../confirm.svelte'
  import { t } from '../i18n'

  let known = $state<KnownHostView[]>([])
  let hosts = $state<HostView[]>([])
  let error = $state('')

  async function load() {
    try {
      ;[known, hosts] = await Promise.all([api.knownHosts(), api.hosts()])
    } catch (e) {
      error = errorText(e)
    }
  }
  load()

  // Which saved hosts connect under this name (`address` or `[address]:port`).
  const users = (k: KnownHostView) =>
    hosts.filter((h) => (h.port === 22 ? h.address : `[${h.address}]:${h.port}`).toLowerCase() === k.host.toLowerCase()).map((h) => h.name)

  async function remove(k: KnownHostView) {
    if (!(await confirm(t('known.deleteTitle'), t('known.delete', { host: k.host }), t('dialog.delete')))) return
    try {
      await api.deleteRecord(k.id)
      await load()
    } catch (e) {
      error = errorText(e)
    }
  }
</script>

<div class="page">
  <div class="page-head">
    <h1>{t('nav.known')}</h1>
  </div>
  <p class="muted lead">{t('known.lead')}</p>
  {#if error}<p class="page-error" role="alert">{error}</p>{/if}
  <table class="table">
    <thead>
      <tr><th>{t('known.host')}</th><th>{t('known.fingerprint')}</th><th>{t('known.used')}</th><th style="width:44px"></th></tr>
    </thead>
    <tbody>
      {#each known as k (k.id)}
        <tr class:bad={!k.fingerprint}>
          <td>
            <span class="host">
              {#if k.fingerprint}<ShieldCheck size={15} class="ok" />{:else}<ShieldAlert size={15} />{/if}
              <span class="mono">{k.host}</span>
            </span>
          </td>
          <td>
            {#if k.fingerprint}
              <span class="mono fp">{k.fingerprint}</span>
              <span class="muted type">{k.key_type}</span>
            {:else}
              <span class="damaged">{t('known.damaged')}</span>
            {/if}
          </td>
          <td class="muted">{users(k).join(', ')}</td>
          <td>
            <button class="btn ghost icon danger" onclick={() => remove(k)} aria-label="{t('dialog.delete')} {k.host}"><Trash2 size={15} /></button>
          </td>
        </tr>
      {:else}
        <tr><td colspan="4" class="muted">{t('known.empty')}</td></tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .lead {
    margin: calc(-1 * var(--space-2)) 0 var(--space-4);
    max-width: 760px;
  }
  .host {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .host :global(.ok) {
    color: var(--success);
  }
  .fp {
    font-size: var(--font-size-sm);
  }
  .type {
    margin-left: var(--space-2);
    font-size: var(--font-size-xs);
  }
  tr.bad td,
  .damaged {
    color: var(--danger);
  }
</style>
