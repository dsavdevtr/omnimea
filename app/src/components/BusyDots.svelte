<!-- Three dots, one lit in turn, while an agent works. Two small redraws a second: an endless CSS
     animation drew every frame of the screen (60 to 144 a second) for as long as the agent worked. -->
<script lang="ts">
  import { away } from '../pace.svelte'
  import { whileVisible } from '../visible'

  let at = $state(0)
  $effect(() => {
    if (!away.now) return whileVisible(() => (at = (at + 1) % 3), 450)
  })
</script>

<span class="busy-dots" aria-hidden="true">
  {#each [0, 1, 2] as i}<span class:on={i === at}></span>{/each}
</span>

<style>
  .busy-dots {
    display: inline-flex;
    gap: 4px;
    margin-left: auto;
    padding-left: 6px;
  }
  .busy-dots span {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
    opacity: 0.3;
  }
  .busy-dots .on {
    opacity: 1;
  }
</style>
