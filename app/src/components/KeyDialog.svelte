<!-- Generate a key, or import a private key the user pastes or picks. The private key and its
     passphrase go to the core once and are dropped from the form. -->
<script lang="ts">
  import Secret from './Secret.svelte'
  import { FileUp } from '@lucide/svelte'
  import { api, errorText, type KeyKind } from '../api'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let { mode, onclose }: { mode: 'new' | 'import'; onclose: (changed: boolean) => void } = $props()

  let name = $state('')
  let kind = $state<KeyKind>('ed25519')
  let bits = $state('')
  let text = $state('')
  let passphrase = $state('')
  let local = $state(false)
  let error = $state('')
  let busy = $state(false)
  let fileInput = $state<HTMLInputElement>()

  const sizes: Record<KeyKind, string[]> = { ed25519: [], ecdsa: ['256', '384', '521'], rsa: ['3072', '4096'] }

  function decodeKeyBytes(buf: ArrayBuffer): string {
    const bytes = new Uint8Array(buf)
    if (bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xfe) {
      return new TextDecoder('utf-16le').decode(bytes.subarray(2))
    }
    if (bytes.length >= 2 && bytes[0] === 0xfe && bytes[1] === 0xff) {
      return new TextDecoder('utf-16be').decode(bytes.subarray(2))
    }
    // Heuristic: UTF-16LE without BOM has NUL in most odd byte positions.
    let oddNuls = 0
    const sample = Math.min(bytes.length, 64)
    for (let i = 1; i < sample; i += 2) if (bytes[i] === 0) oddNuls++
    if (sample >= 16 && oddNuls > sample / 4) {
      return new TextDecoder('utf-16le').decode(bytes)
    }
    return new TextDecoder('utf-8').decode(bytes)
  }

  function looksPublic(raw: string): boolean {
    const s = raw.replace(/[\uFEFF\0]/g, '').trimStart()
    return /^(?:ssh-(?:ed25519|rsa|dss)|ecdsa-sha2-nistp(?:256|384|521)|sk-(?:ssh|ecdsa)-|-----BEGIN (?:RSA |EC )?PUBLIC KEY-----|---- BEGIN SSH2 PUBLIC KEY ----)/.test(s)
  }

  async function pick(e: Event) {
    const file = (e.currentTarget as HTMLInputElement).files?.[0]
    if (!file) return
    text = decodeKeyBytes(await file.arrayBuffer())
    if (!name) name = file.name.replace(/\.(ppk|pem|key|txt)$/, '')
    error = ''
  }

  async function save() {
    busy = true
    error = ''
    try {
      if (mode === 'new') {
        await api.generateKey(name, kind, bits ? Number(bits) : undefined, local)
      } else {
        if (looksPublic(text)) {
          error = t('keys.publicKeyErr')
          return
        }
        await api.importKey(name, text, passphrase || undefined, local)
      }
      text = passphrase = ''
      onclose(true)
    } catch (err) {
      const msg = errorText(err)
      error = /public key \(\.pub\)/i.test(msg) ? t('keys.publicKeyErr') : msg
    } finally {
      busy = false
    }
  }
</script>

<Dialog title={mode === 'new' ? t('keys.new') : t('keys.importTitle')} onclose={() => onclose(false)} onsubmit={save} {error} {busy} width={560}>
  <label class="wide">{t('field.name')}<input class="input" bind:value={name} required /></label>
  {#if mode === 'new'}
    <label class="wide2">{t('field.keyType')}
      <select class="input" bind:value={kind} onchange={() => (bits = '')}>
        <option value="ed25519">Ed25519</option>
        <option value="ecdsa">ECDSA</option>
        <option value="rsa">RSA</option>
      </select>
    </label>
    <label>{t('field.bits')}
      <select class="input" bind:value={bits} disabled={!sizes[kind].length}>
        <option value="">{kind === 'ed25519' ? '256' : sizes[kind][0]}</option>
        {#each sizes[kind].slice(1) as b}<option value={b}>{b}</option>{/each}
      </select>
    </label>
  {:else}
    <label class="wide">{t('field.privateKey')}
      <textarea class="input mono key" bind:value={text} rows="6" spellcheck="false" autocomplete="off" placeholder="-----BEGIN OPENSSH PRIVATE KEY-----"></textarea>
      <span class="muted hint">{t('keys.privateHint')}</span>
    </label>
    <div class="wide">
      <button type="button" class="btn" onclick={() => fileInput?.click()}><FileUp size={16} />{t('field.fromFile')}</button>
      <input type="file" hidden bind:this={fileInput} onchange={pick} />
    </div>
    <label class="wide">{t('field.passphrase')}<Secret autocomplete="off" bind:value={passphrase} /></label>
  {/if}
  <label class="check wide"><input type="checkbox" bind:checked={local} />{t('field.localOnly')}</label>
</Dialog>

<style>
  .key {
    font-size: var(--font-size-xs);
  }
</style>
