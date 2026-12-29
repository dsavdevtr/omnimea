<!-- A password field with an eye to see what is typed. Shown only while the eye is on; never
     remembered. Other attributes (autocomplete, required, placeholder…) go to the input. -->
<script lang="ts">
  import { Eye, EyeOff } from '@lucide/svelte'
  import type { HTMLInputAttributes } from 'svelte/elements'
  import { t } from '../i18n'

  let { value = $bindable(''), ...rest }: { value: string } & Omit<HTMLInputAttributes, 'type' | 'value'> = $props()
  let show = $state(false)
</script>

<span class="secret">
  <input class="input" type={show ? 'text' : 'password'} autocapitalize="off" spellcheck="false" bind:value {...rest} />
  <button type="button" class="btn ghost icon" onclick={() => (show = !show)} disabled={rest.disabled} aria-label={t('unlock.show')} aria-pressed={show} title={t('unlock.show')}>
    {#if show}<EyeOff size={16} />{:else}<Eye size={16} />{/if}
  </button>
</span>

<style>
  .secret {
    display: flex;
    gap: var(--space-2);
    min-width: 0;
  }
  .secret input {
    flex: 1;
    min-width: 0;
  }
  .secret .btn {
    flex: none;
    height: 36px;
    width: 36px;
    align-self: center;
  }
</style>
