// Files attached to an agent chat's next message, by the chat's draft key: they outlast the chat
// view being rebuilt (a reconnect, a tab switch), as the draft text does. Memory only.
// Image previews (object URLs) stay with the remote path once sent, so the sent message shows them.

import type { AcpImage } from '../api'

export interface PendingAttachment {
  id: string
  name: string
  size: number
  bytesUploaded?: number
  remotePath?: string
  previewUrl?: string
  uploading: boolean
  error?: string
  /** A picture made ready to go inside the message (`messageImage`). */
  image?: Promise<AcpImage | null>
}

const pending = $state<Record<string, PendingAttachment[]>>({})
const sentPreviews = new Map<string, string>()

export const attachmentsOf = (key: string): PendingAttachment[] => pending[key] ?? []

export function addAttachments(key: string, list: PendingAttachment[]) {
  pending[key] = [...(pending[key] ?? []), ...list]
}

/** Change one attachment wherever it is (an upload goes on while the view changes). */
export function updateAttachment(id: string, patch: Partial<PendingAttachment>) {
  for (const list of Object.values(pending)) {
    const i = list.findIndex((a) => a.id === id)
    if (i >= 0) return void (list[i] = { ...list[i], ...patch })
  }
}

export function removeAttachment(key: string, id: string) {
  const list = pending[key] ?? []
  const found = list.find((a) => a.id === id)
  if (found?.previewUrl) URL.revokeObjectURL(found.previewUrl)
  const rest = list.filter((a) => a.id !== id)
  if (rest.length) pending[key] = rest
  else delete pending[key]
}

/** The message went: its attachments leave the composer, their previews go with the paths. */
export function takeAttachments(key: string): PendingAttachment[] {
  const list = pending[key] ?? []
  delete pending[key]
  for (const a of list) {
    if (a.previewUrl && a.remotePath) keepPreview(a.remotePath, a.previewUrl)
    else if (a.previewUrl) URL.revokeObjectURL(a.previewUrl)
  }
  return list
}

/** Previews of sent images by remote path; the oldest go (their memory) past this many. */
const SENT_KEPT = 60
function keepPreview(path: string, url: string) {
  sentPreviews.set(path, url)
  while (sentPreviews.size > SENT_KEPT) {
    const [oldest, old] = sentPreviews.entries().next().value as [string, string]
    URL.revokeObjectURL(old)
    sentPreviews.delete(oldest)
  }
}

export const sentPreview = (path: string): string | undefined => sentPreviews.get(path)

/** Lock: every attachment and preview goes. */
export function dropAllAttachments() {
  for (const key of Object.keys(pending)) {
    for (const a of pending[key]) if (a.previewUrl) URL.revokeObjectURL(a.previewUrl)
    delete pending[key]
  }
  for (const url of sentPreviews.values()) URL.revokeObjectURL(url)
  sentPreviews.clear()
}

export const isImageName = (name: string, type = '') =>
  type.startsWith('image/') || /\.(?:png|jpe?g|gif|webp|bmp|avif)$/i.test(name)
