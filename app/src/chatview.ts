// Where each chat was looked at when it was left (another tab, another screen, the CLI view): a
// chat is drawn anew when it comes back, and opened at its end it lost the place. In memory: a restart opens chats at their end, as before.

/** A place in the text, the same however wide the feed is: a message drawn, a block in it, how
 *  much of the block is above the top (or, negative, the pixels between the top and the block). */
export interface FeedPlace {
  n: number
  block: number
  part: number
}

const BLOCKS = 'p, li, pre, tr, h1, h2, h3, h4, h5, h6, .user-text, .step, .artifact-bar'
const messagesOf = (feed: HTMLElement) => [...feed.querySelectorAll<HTMLElement>('.thread > :not(.older-btn)')]

export function feedPlace(feed: HTMLElement): { place: FeedPlace; el: HTMLElement } | null {
  const top = feed.getBoundingClientRect().top
  const list = messagesOf(feed)
  const n = list.findIndex((m) => m.getBoundingClientRect().bottom > top + 1)
  if (n < 0) return null
  const blocks = [...list[n].querySelectorAll<HTMLElement>(BLOCKS)]
  const block = blocks.findIndex((b) => b.getBoundingClientRect().bottom > top + 1)
  const el = blocks[block] ?? list[n]
  const r = el.getBoundingClientRect()
  const over = top - r.top
  return { place: { n, block, part: over > 0 ? over / r.height : over }, el }
}

/** Scroll the feed to a place taken before; `el` when its block is still the one drawn. */
export function toFeedPlace(feed: HTMLElement, { n, block, part }: FeedPlace, el?: HTMLElement) {
  const msg = messagesOf(feed)[n]
  const at = el?.isConnected ? el : (msg?.querySelectorAll<HTMLElement>(BLOCKS)[block] ?? msg)
  if (!at) return
  const r = at.getBoundingClientRect()
  const f = feed.getBoundingClientRect()
  // The interface's zoom: rectangles are in the screen's pixels, the scroll in the feed's own.
  const own = f.height ? feed.offsetHeight / f.height : 1
  feed.scrollTop += (r.top - f.top + (part > 0 ? part * r.height : part)) * own
}

export interface ChatView {
  /** The first message drawn (an index of the chat's messages): the same ones are drawn again. */
  first: number
  /** The place in the text at the top of the feed. */
  at: FeedPlace | null
  /** It followed the end: it opens at the end again, with what came meanwhile. */
  stick: boolean
}

const views = new Map<string, ChatView>()

export const chatView = (key: string): ChatView | undefined => views.get(key)

export function keepChatView(key: string, v: ChatView) {
  views.delete(key)
  views.set(key, v)
  // A bounded list: the oldest go first.
  if (views.size > 200) views.delete(views.keys().next().value!)
}
