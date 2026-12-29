import type { UsageMetrics } from './api'

/** What a tab's chat puts into the session header (one toolbar row, 2026-12-13): the usage rings
 *  and the chat's own items of the ⋯ menu. AgentChat fills it while it shows a chat. */
export interface ChatBar {
  usage: UsageMetrics | null
  probing: boolean
  /** The model in use, for the menu's line under «Модель». */
  model: string
  canInteract: boolean
  /** The chat has messages to clear. */
  canClear: boolean
  refreshUsage: () => void
  openModel: () => void
  /** The agent's permission mode and other options (ACP), and what is in use. */
  options?: { summary: string; open: () => void }
  /** Go on in a copy of the chat; a new name; a goal to work towards (where the agent can). */
  fork?: () => void
  rename?: () => void
  goal?: () => void
  handoff: () => void
  gitDiff: () => void
  artifacts: () => void
  clear: () => void
  /** The agent has a usage window a daily one-word request can start (Claude, Codex, agy). */
  nudge?: () => void
  /** A message to the agent later («Wake later»: a day, a time, a text), or the one set cancelled. */
  wake?: () => void
  /** When the wake-up set is (its text), if one is. */
  wakeSet?: string
}

export const chatBars = $state<Record<number, ChatBar>>({})
