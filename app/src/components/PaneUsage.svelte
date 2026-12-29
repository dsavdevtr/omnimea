<!-- Context and 5h/weekly limits of the agent in a tab's tmux pane, for its TUI view (the chat has its own).
     A silent background probe over SSH exec: nothing is typed into the pane. -->
<script module lang="ts">
  import type { UsageMetrics as Usage } from '../api'
  /** The last answer by host and pane: shown at once when the tab is opened again. */
  const last = new Map<string, Usage>()
</script>

<script lang="ts">
  import { api, type TmuxPane, type UsageMetrics } from '../api'
  import { keepLimits, withLimits } from '../agent/limits.svelte'
  import { sessions, terminalIdOf } from '../sessions.svelte'
  import UsageRings from './UsageRings.svelte'
  import { whileVisible } from '../visible'

  interface Props {
    tabKey: number
    pane: TmuxPane
  }
  let { tabKey, pane }: Props = $props()
  let usage = $state<UsageMetrics | null>(null)
  let probing = $state(false)
  const hostId = $derived(sessions.tabs.find((x) => x.key === tabKey)?.host.id ?? '')
  const shown = $derived(withLimits(usage, hostId, pane.agent, usage?.model ?? ''))

  async function probe() {
    const id = terminalIdOf(tabKey)
    if (id === undefined || probing) return
    probing = true
    try {
      const res = await api.tmuxProbeAgent(id, pane.pane_id, pane.agent, pane.cwd || '', usage?.model ?? '')
      if (res.usage) {
        usage = res.usage
        last.set(`${hostId}::${pane.pane_id}`, res.usage)
        keepLimits(hostId, pane.agent, res.usage.model ?? '', res.usage)
      }
    } catch {
      // a background probe never gets in the way
    } finally {
      probing = false
    }
  }

  $effect(() => {
    usage = last.get(`${hostId}::${pane.pane_id}`) ?? null
    const first = setTimeout(() => void probe(), 300)
    const stop = whileVisible(() => void probe(), 60_000)
    return () => {
      clearTimeout(first)
      stop()
    }
  })
</script>

<span class="pane-usage"><UsageRings usage={shown} {probing} onRefresh={() => void probe()} /></span>

<style>
  .pane-usage {
    display: inline-flex;
    align-items: center;
  }
</style>
