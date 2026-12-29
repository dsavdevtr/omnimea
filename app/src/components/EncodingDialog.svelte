<!-- The file is not UTF-8 (or is to be reopened): which encoding is it in? -->
<script lang="ts">
  import { askEncoding, openEditor } from '../files.svelte'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let { file }: { file: NonNullable<typeof askEncoding.file> } = $props()

  // WHATWG names; what Russian-speaking admins meet most first.
  const encodings = ['windows-1251', 'KOI8-R', 'IBM866', 'UTF-8', 'windows-1252', 'ISO-8859-5', 'GB18030', 'Shift_JIS', 'EUC-KR', 'Big5']
  // svelte-ignore state_referenced_locally
  let encoding = $state(encodings.find((e) => e !== file.current) ?? 'windows-1251')
  const close = () => (askEncoding.file = null)
  function open() {
    // The prop reads askEncoding.file, which closing clears: take what is needed first.
    const { key, path } = file
    close()
    openEditor(key, path, encoding)
  }
</script>

<Dialog title={t('encoding.title')} onclose={close} onsubmit={open} submit={t('encoding.open')} width={460}>
  <p class="hint wide">{file.current ? t('encoding.notThis', { path: file.path, enc: file.current }) : t('encoding.notUtf8', { path: file.path })}</p>
  <label class="wide">{t('encoding.label')}
    <select class="input" bind:value={encoding}>
      {#each encodings as e}<option value={e}>{e}</option>{/each}
    </select>
  </label>
</Dialog>
