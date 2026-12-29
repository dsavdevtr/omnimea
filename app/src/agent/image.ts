// A picture made ready to go inside a message: models look at about 1568 px at most, and the message
// goes through the host's shell and stays in the agent's output, so a photo is made smaller first.
import type { AcpImage } from '../api'

const MAX_SIDE = 1568
/** Sent as it is up to this size (a screenshot stays sharp). */
const AS_IS = 400_000
export const MAX_IMAGES = 8

async function base64(b: Blob): Promise<string> {
  const bytes = new Uint8Array(await b.arrayBuffer())
  let bin = ''
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(bin)
}

/** Null: not a picture this system can read (it still goes as a file). */
export async function messageImage(file: Blob): Promise<AcpImage | null> {
  try {
    const bmp = await createImageBitmap(file)
    const scale = Math.min(1, MAX_SIDE / Math.max(bmp.width, bmp.height))
    if (scale === 1 && file.size <= AS_IS && /^image\/(png|jpeg|webp)$/.test(file.type)) {
      bmp.close()
      return { mime: file.type, data: await base64(file) }
    }
    const c = document.createElement('canvas')
    c.width = Math.max(1, Math.round(bmp.width * scale))
    c.height = Math.max(1, Math.round(bmp.height * scale))
    const ctx = c.getContext('2d')
    if (!ctx) return null
    // JPEG has no transparency: it would turn black.
    ctx.fillStyle = '#fff'
    ctx.fillRect(0, 0, c.width, c.height)
    ctx.drawImage(bmp, 0, 0, c.width, c.height)
    bmp.close()
    const out = await new Promise<Blob | null>((done) => c.toBlob(done, 'image/jpeg', 0.88))
    return out && { mime: 'image/jpeg', data: await base64(out) }
  } catch {
    return null
  }
}
