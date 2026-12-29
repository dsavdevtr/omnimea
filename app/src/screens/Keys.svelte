<script lang="ts">
  import { Check, Copy, Download, KeyRound, Laptop, Lock, Pencil, Plus, Send, Trash2, UserRound } from '@lucide/svelte'
  import { api, errorText, type HostView, type IdentityView, type KeyView } from '../api'
  import CopyIdDialog from '../components/CopyIdDialog.svelte'
  import IdentityDialog from '../components/IdentityDialog.svelte'
  import KeyDialog from '../components/KeyDialog.svelte'
  import { plural, t } from '../i18n'

  let keys = $state<KeyView[]>([])
  let hosts = $state<HostView[]>([])
  let dialog = $state<null | 'new' | 'import'>(null)
  let sending = $state<KeyView | null>(null)
  let identities = $state<IdentityView[]>([])
  let editingIdentity = $state<IdentityView | 'new' | null>(null)
  let copied = $state('')
  let confirming = $state('')
  let error = $state('')

  async function load() {
    try {
      ;[keys, hosts, identities] = await Promise.all([api.keys(), api.hosts(), api.identities()])
    } catch (e) {
      error = errorText(e)
    }
  }
  load()

  // "ED25519", "ECDSA P-256", "RSA": what people call these key types.
  const label = (a: string) =>
    ({ 'ssh-ed25519': 'ED25519', 'ssh-rsa': 'RSA', 'ecdsa-sha2-nistp256': 'ECDSA P-256', 'ecdsa-sha2-nistp384': 'ECDSA P-384', 'ecdsa-sha2-nistp521': 'ECDSA P-521' })[a] ?? a
  const used = (k: KeyView) => hosts.filter((h) => h.key === k.id).length

  async function copy(k: KeyView) {
    await api.writeClipboard(k.public)
    copied = k.id
    setTimeout(() => copied === k.id && (copied = ''), 1500)
  }

  // Deleting leaves a final tombstone: the first click only asks.
  async function remove(k: KeyView) {
    if (confirming !== k.id) return (confirming = k.id)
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
    <h1>{t('keys.title')}</h1>
    <span class="spacer"></span>
    <button class="btn" onclick={() => (dialog = 'import')}><Download size={16} />{t('keys.import')}</button>
    <button class="btn accent" onclick={() => (dialog = 'new')}><Plus size={16} />{t('keys.new')}</button>
  </div>
  {#if error}<p class="page-error" role="alert">{error}</p>{/if}
  <div class="grid">
    {#each keys as k (k.id)}
      <div class="key card">
        <div class="top">
          <span class="kicon"><KeyRound size={18} /></span>
          <strong>{k.name}</strong>
          <span class="badge">{label(k.algorithm)}</span>
        </div>
        <div class="fp mono muted" title={k.fingerprint}>{k.fingerprint}</div>
        <div class="flags">
          <span class="muted">{plural(used(k), ['хост', 'хоста', 'хостов'], ['host', 'hosts'])}</span>
          {#if k.has_passphrase}<span class="chip"><Lock size={11} />&nbsp;{t('keys.passphrase')}</span>{/if}
          {#if k.local}<span class="chip local" title={t('keys.local')}><Laptop size={11} />&nbsp;<span class="ell">{t('keys.local')}</span></span>{/if}
          <span class="spacer"></span>
          <button class="btn ghost icon" onclick={() => (sending = k)} disabled={!hosts.length} title={t('copyId.send')} aria-label="{t('copyId.send')}: {k.name}"><Send size={15} /></button>
          <button class="btn ghost icon" onclick={() => copy(k)} title={t('keys.copy')} aria-label={t('keys.copy')}>
            {#if copied === k.id}<Check size={15} />{:else}<Copy size={15} />{/if}
          </button>
          <button
            class="btn ghost danger"
            class:icon={confirming !== k.id}
            onclick={() => remove(k)}
            onblur={() => confirming === k.id && (confirming = '')}
            aria-label="{t('dialog.delete')} {k.name}"
          >
            <Trash2 size={15} />{confirming === k.id ? t('dialog.deleteSure') : ''}
          </button>
        </div>
      </div>
    {:else}
      <p class="muted">{t('keys.empty')}</p>
    {/each}
  </div>
  <section class="identities">
    <div class="page-head">
      <h2>{t('identity.title')}</h2>
      <span class="spacer"></span>
      <button class="btn" onclick={() => (editingIdentity = 'new')}><Plus size={16} />{t('identity.new')}</button>
    </div>
    <div class="grid">
      {#each identities as i (i.id)}
        <div class="ident card">
          <div class="top">
            <span class="kicon"><UserRound size={18} /></span>
            <strong>{i.name}</strong>
            <button class="btn ghost icon" onclick={() => (editingIdentity = i)} aria-label="{t('host.edit')} {i.name}"><Pencil size={15} /></button>
          </div>
          <div class="flags">
            {#if i.user}<span class="mono">{i.user}</span>{/if}
            {#if i.key}<span class="chip"><KeyRound size={11} />&nbsp;{keys.find((k) => k.id === i.key)?.name ?? i.key}</span>{/if}
            {#if i.has_password}<span class="chip"><Lock size={11} />&nbsp;{t('field.password')}</span>{/if}
          </div>
        </div>
      {:else}
        <p class="muted">{t('identity.empty')}</p>
      {/each}
    </div>
  </section>
</div>

{#if editingIdentity}
  <IdentityDialog identity={editingIdentity === 'new' ? undefined : editingIdentity} {keys} onclose={(changed) => ((editingIdentity = null), changed && load())} />
{/if}

{#if sending}
  <CopyIdDialog keyView={sending} {hosts} onclose={() => ((sending = null), load())} />
{/if}

{#if dialog}
  <KeyDialog mode={dialog} onclose={(changed) => ((dialog = null), changed && load())} />
{/if}

<style>
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(320px, 100%), 1fr));
    gap: var(--space-3);
  }
  .key,
  .ident {
    padding: var(--space-4);
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .top {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .top strong {
    flex: 1;
    font-weight: 600;
    font-size: var(--font-size-lg);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .kicon {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--accent) 15%, transparent);
    color: var(--accent);
  }
  .fp {
    font-size: var(--font-size-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .flags {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .flags .btn {
    height: 28px;
  }
  .spacer {
    flex: 1;
  }
  .identities {
    margin-top: var(--space-6);
  }
  .identities h2 {
    margin: 0;
    font-size: var(--font-size-lg);
    font-weight: 600;
  }
  .flags > .muted {
    white-space: nowrap;
  }
  .chip.local {
    min-width: 0;
  }
  .ell {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip.local {
    background: color-mix(in srgb, var(--info) 15%, transparent);
    color: var(--info);
  }
</style>
