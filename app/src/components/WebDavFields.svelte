<!-- The WebDAV copy of the vault: the file's address and the login (sync screen, open screen).
     Presets build the address: Nextcloud from its server and the login, Yandex Disk from the file
     name; any other server takes the whole address. -->
<script lang="ts" module>
  export type DavPreset = 'webdav' | 'nextcloud' | 'yandex' | 's3'
</script>

<script lang="ts">
  import Secret from './Secret.svelte'
  import type { WebDavInput } from '../api'
  import { t } from '../i18n'

  let { value = $bindable(), preset = 'webdav', file = 'personal.omnimea' }: { value: WebDavInput; preset?: DavPreset; file?: string } = $props()

  // svelte-ignore state_referenced_locally
  let server = $state('')
  // svelte-ignore state_referenced_locally
  let name = $state(file)
  const clean = (s: string) => s.trim().replace(/^\/+|\/+$/g, '')
  $effect(() => {
    if (preset === 'nextcloud') {
      const host = server.trim().replace(/\/+$/, '')
      const base = /^https?:\/\//.test(host) || !host ? host : `https://${host}`
      value.url = base && value.user ? `${base}/remote.php/dav/files/${encodeURIComponent(value.user.trim())}/${clean(name)}` : ''
    } else if (preset === 'yandex') value.url = `https://webdav.yandex.ru/${clean(name)}`
  })
</script>

{#if preset === 'webdav' || preset === 's3'}
  <label class="wide">{t(preset === 's3' ? 's3.url' : 'webdav.url')}
    <input class="input mono" type="url" bind:value={value.url} onchange={() => (value.url = value.url.replace(/\s+/g, ''))} required autocomplete="url" spellcheck="false" placeholder={preset === 's3' ? 'https://s3.example.com/bucket/personal.omnimea' : 'https://cloud.example.org/remote.php/dav/files/me/personal.omnimea'} />
    <span class="hint">{t(preset === 's3' ? 's3.urlHint' : 'webdav.urlHint')}</span>
  </label>
  {#if preset === 's3'}
    <label class="wide">{t('s3.region')}
      <input class="input mono" bind:value={() => value.region ?? '', (v) => (value.region = v)} required autocapitalize="none" spellcheck="false" placeholder="us-east-1" />
    </label>
  {/if}
{:else}
  {#if preset === 'nextcloud'}
    <label class="wide">{t('webdav.server')}
      <input class="input mono" bind:value={server} required autocomplete="url" autocapitalize="none" spellcheck="false" placeholder="cloud.example.org" />
    </label>
  {/if}
  <label class="wide">{t('webdav.fileName')}
    <input class="input mono" bind:value={name} required autocapitalize="none" spellcheck="false" />
    <span class="hint">{t('webdav.fileHint')}{#if value.url}<br /><span class="mono">{value.url}</span>{/if}</span>
  </label>
{/if}
<div class="pair">
  <label>{t(preset === 's3' ? 's3.access' : 'webdav.user')}<input class="input" bind:value={value.user} required autocomplete="username" autocapitalize="none" spellcheck="false" /></label>
  <label>{t(preset === 's3' ? 's3.secret' : 'webdav.password')}<Secret bind:value={value.password} required autocomplete="current-password" /></label>
</div>
<span class="hint wide">{t(preset === 'yandex' ? 'webdav.yandexPassword' : preset === 's3' ? 's3.keyHint' : 'webdav.passwordHint')}</span>

<style>
  /* Login and password: half the width each, under the address. */
  .pair {
    grid-column: 1 / -1;
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: var(--space-3);
  }
  .hint {
    font-size: var(--font-size-xs);
    color: var(--text-3);
    overflow-wrap: anywhere;
  }
</style>
