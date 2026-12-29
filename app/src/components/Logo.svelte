<!-- Omnimea mark: a snail shell whose spiral reads as "@" (user@host), its foot the prompt's "_" and
     ">" its head: a home carried along. The app icon is public/favicon.svg;
     here in the accent colours, the spiral's groove in the tile's colour, without the long shadow. -->
<script lang="ts">
  let { size = 28 }: { size?: number } = $props()
</script>

<svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true">
  <rect width="32" height="32" rx="8" fill="var(--accent)" />
  <circle cx="12" cy="15.2" r="6.6" fill="var(--on-accent)" />
  <path d="M12 15.2 a1.85 1.85 0 0 1 -3.7 0 a3.5 3.5 0 0 1 7 0 a5.15 5.15 0 0 1 -3.56 4.9" fill="none" stroke="var(--accent)" stroke-width="1.6" stroke-linecap="round" />
  <path d="M9.6 22.6H26.1M20.2 12.8 23.6 15.4 20.2 18" fill="none" stroke="var(--on-accent)" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" />
</svg>
