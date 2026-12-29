<!-- OS mark for host cards: own lettering on the host colour, no vendor logos. -->
<script lang="ts">
  import { hostColors } from '../design/tokens'
  import type { Os } from '../mock'

  let { os, color, size = 36 }: { os: Os; color: number; size?: number } = $props()
  const label: Record<Os, string> = {
    ubuntu: 'Ub',
    debian: 'Db',
    alpine: 'Al',
    centos: 'Rh',
    freebsd: 'Bs',
    mikrotik: 'Mt',
    windows: 'Wn',
    macos: 'Mc',
  }
  const c = $derived(hostColors[color % hostColors.length])
</script>

<span class="os" style:--c={c} style:width="{size}px" style:height="{size}px" title={os}>{label[os]}</span>

<style>
  .os {
    display: inline-grid;
    place-items: center;
    flex: none;
    border-radius: var(--radius-sm);
    background: color-mix(in srgb, var(--c) 18%, var(--surface));
    /* Mixed with the text colour, so it reads on light and dark backgrounds alike. */
    color: color-mix(in srgb, var(--c) 70%, var(--text));
    font: 700 12px / 1 var(--font-mono);
    letter-spacing: -0.02em;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--c) 30%, transparent);
  }
</style>
