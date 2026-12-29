<!-- Optional key file (second factor): picked in a native dialog, read by the core. -->
<script lang="ts">
  import { FileKey, X } from '@lucide/svelte'
  import { api, type Keyfile } from '../api'
  import { t } from '../i18n'

  let { value = $bindable() }: { value?: Keyfile } = $props()

  async function pick() {
    value = (await api.pickKeyfile()) ?? value
  }
</script>

{#if value}
  <span class="chosen">
    <FileKey size={15} />
    <span class="mono" title={value}>{value.split(/[\\/]/).pop()}</span>
    <button type="button" class="btn ghost icon" onclick={() => (value = undefined)} aria-label={t('unlock.keyfileClear')}><X size={14} /></button>
  </span>
{:else}
  <button type="button" class="btn ghost" onclick={pick}><FileKey size={15} />{t('unlock.keyfile')}</button>
{/if}

<style>
  .chosen {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
  }
  .chosen .btn {
    width: 28px;
    height: 28px;
  }
</style>
