// What a form held when it went away without Save or Cancel: another screen, the vault locking in
// the background, a click beside it (a new host's fields were lost on Alt+Tab).
// Kept in memory only; the form opens again with it.

export interface HostDraft {
  /** The host being edited; null: a new one. */
  id: string | null
  name: string
  address: string
  port: string
  user: string
  group: string
  key: string
  identity: string
  theme: string
  tags: string
  color: number
  prod: boolean
  jump: string
  notes: string
  /** Gone when the vault locks (`forgetDraftSecrets`): no secret outlives the open vault. */
  password: string
  clearPassword: boolean
}

let host: HostDraft | null = null

/** The host form left open, if any (to open it again). */
export const hostDraft = (): HostDraft | null => host

export function keepHostDraft(d: HostDraft | null) {
  host = d
}

/** The draft of this host (null: a new one), taken: the form now holds it. */
export function takeHostDraft(id: string | null): HostDraft | null {
  if (!host || host.id !== id) return null
  const d = host
  host = null
  return d
}

/** The vault locked: a typed password does not stay in memory, the rest of the form does. */
export function forgetDraftSecrets() {
  if (host) host.password = ''
}
