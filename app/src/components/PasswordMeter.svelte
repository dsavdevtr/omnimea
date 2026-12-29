<!-- Under a new master password: how hard it is to guess, a ready passphrase, and (where offered) the
     dearer key derivation. The estimate is the core's (password.rs), which also refuses weak ones. -->
<script lang="ts">
  import { WandSparkles } from '@lucide/svelte'
  import { api, type PasswordStrength } from '../api'
  import { t } from '../i18n'
  import { holdSecureScreen } from '../secure'

  type Key = Parameters<typeof t>[0]

  let { password = $bindable(), repeat = $bindable(), strong = $bindable() }: { password: string; repeat: string; strong?: boolean } = $props()

  let result = $state<PasswordStrength | null>(null)
  let suggested = $state('')
  $effect(() => {
    const [p, s] = [password, !!strong]
    if (!p) return void (result = null)
    let gone = false
    const timer = setTimeout(() => {
      api.passwordStrength(p, s).then((r) => gone || (result = r), () => gone || (result = null))
    }, 150)
    return () => ((gone = true), clearTimeout(timer))
  })
  const filled = $derived(result ? { weak: 1, fair: 2, strong: 3 }[result.level] : 0)
  const steps: [number, Key][] = [
    [60, 'pass.sec'], [3600, 'pass.min'], [86400, 'pass.hours'], [60 * 86400, 'pass.days'], [365 * 86400, 'pass.months'], [100 * 365 * 86400, 'pass.years'],
  ]
  const time = (s: number) => t(steps.find(([to]) => s < to)?.[1] ?? 'pass.ages')

  // The phrase on screen is kept off screenshots, like the recovery words.
  $effect(() => (suggested && suggested === password ? holdSecureScreen() : undefined))

  async function suggest() {
    suggested = password = repeat = await api.suggestPassword()
  }
</script>

<div class="meter wide">
  <div class="line">
    <span class="bars {result?.level ?? ''}" aria-hidden="true">{#each [1, 2, 3] as i}<span class:on={i <= filled}></span>{/each}</span>
    <button type="button" class="btn ghost small" onclick={suggest}><WandSparkles size={14} />{t('pass.suggest')}</button>
  </div>
  {#if result}
    <div class="say" role="status"><strong class={result.level}>{t(`pass.${result.level}`)}</strong> <span class="muted">— {t('pass.time', { time: time(result.seconds) })}</span></div>
  {/if}
  {#if suggested && suggested === password}
    <div class="mono phrase">{suggested}</div>
    <div class="muted say">{t('pass.suggested')}</div>
  {/if}
  {#if strong !== undefined}
    <label class="kdf"><input type="checkbox" bind:checked={strong} /><span>{t('pass.strongKdf')}<small class="muted">{t('pass.strongKdfHint')}</small></span></label>
  {/if}
</div>

<style>
  .meter {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
    font-weight: 400;
  }
  .line {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .bars {
    flex: 1;
    display: flex;
    gap: 4px;
  }
  .bars span {
    flex: 1;
    height: 4px;
    border-radius: 2px;
    background: var(--border-strong);
  }
  .bars.weak .on {
    background: var(--danger);
  }
  .bars.fair .on {
    background: var(--warning);
  }
  .bars.strong .on {
    background: var(--success);
  }
  strong.weak {
    color: var(--danger);
  }
  .phrase {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
  }
  .meter .kdf {
    display: flex;
    flex-direction: row;
    align-items: flex-start;
    gap: var(--space-2);
    cursor: pointer;
  }
  .meter .kdf input {
    flex: none;
    width: 16px;
    height: 16px;
    margin: 2px 0 0;
    accent-color: var(--accent);
  }
  .meter .kdf small {
    display: block;
    font-size: inherit;
  }
</style>
