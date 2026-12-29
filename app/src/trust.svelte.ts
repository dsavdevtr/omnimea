// First connection to a host: show its key fingerprint, and reconnect only with the keys the user
// confirmed, each for its host (the core accepts exactly those, so a key swapped in between, or
// shown by a jump host for the next hop, stays unknown).
import { errorCode, type ApiError, type Confirmed } from './api'

// The same question for a WebDAV server's certificate (kind 'cert'): the sync screen and opening from WebDAV.
export const trust = $state({
  ask: null as null | { kind: Kind; host: string; fingerprint: string; answer: (ok: boolean) => void },
})

// One question at a time: a second connection asking meanwhile waits its turn.
let turn = Promise.resolve()
type Kind = 'key' | 'cert' | 'certChanged'
export function ask(host: string, fingerprint: string, kind: Kind = 'key'): Promise<boolean> {
  const answer = turn.then(() => new Promise<boolean>((done) => (trust.ask = { kind, host, fingerprint, answer: done })))
  turn = answer.then(() => void (trust.ask = null))
  return answer
}

export async function trusting<T>(connect: (accept: Confirmed[]) => Promise<T>): Promise<T> {
  const accept: Confirmed[] = []
  for (;;) {
    try {
      return await connect(accept)
    } catch (e) {
      const { host = '', fingerprint = '' } = e as ApiError
      // A jump chain can meet several new hosts, one per attempt; the same key twice means it did not take.
      if (errorCode(e) !== 'host_key_unknown' || !fingerprint || accept.some(([h, f]) => h === host && f === fingerprint)) throw e
      const ok = await ask(host, fingerprint)
      if (!ok) throw e
      accept.push([host, fingerprint])
    }
  }
}
