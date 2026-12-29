<!-- Create or edit a host. The password is write-only: the interface never gets it back. -->
<script lang="ts">
  import Secret from './Secret.svelte'
  import { api, errorText, type GroupView, type HostView, type IdentityView, type KeyView } from '../api'
  import { schemes } from '../design/schemes'
  import SchemePicker from './SchemePicker.svelte'
  import { hostColors } from '../design/tokens'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'
  import { onDestroy } from 'svelte'
  import { keepHostDraft, takeHostDraft, type HostDraft } from '../drafts'

  let {
    host,
    groups,
    keys,
    hosts,
    identities,
    onclose,
  }: {
    host?: HostView
    groups: GroupView[]
    keys: KeyView[]
    hosts: HostView[]
    identities: IdentityView[]
    onclose: (changed: boolean) => void
  } = $props()

  // svelte-ignore state_referenced_locally
  const h = host
  // The fields as they open: the host's own values (what it inherits from its identity and groups
  // is shown, not copied into it), or what was typed when the form went away unsaved (drafts.ts).
  const initial: HostDraft = {
    id: h?.id ?? null,
    name: h?.name ?? '',
    address: h?.address ?? '',
    port: h && h.port !== 22 ? String(h.port) : '',
    user: h?.own_user ?? '',
    group: h?.group ?? '',
    key: h?.own_key ?? '',
    identity: h?.identity ?? '',
    theme: h?.own_theme ?? '',
    tags: h?.tags.join(', ') ?? '',
    color: h?.color ?? 0,
    prod: h?.prod ?? false,
    jump: h?.jump[0] ?? '',
    notes: h?.notes ?? '',
    password: '',
    clearPassword: false,
  }
  const d = takeHostDraft(initial.id) ?? initial
  let name = $state(d.name)
  let address = $state(d.address)
  let port = $state(d.port)
  let user = $state(d.user)
  let group = $state(d.group)
  let key = $state(d.key)
  let identity = $state(d.identity)
  let theme = $state(d.theme)
  // The user the host would inherit, as the core resolves it: its identity, then its groups.
  const chain = $derived.by(() => {
    const c: GroupView[] = []
    for (let g = groups.find((x) => x.id === group); g && c.length < 8; g = groups.find((x) => x.id === g!.parent)) c.push(g)
    return c
  })
  const inheritedUser = $derived(
    identities.find((i) => i.id === (identity || chain.find((g) => g.identity)?.identity))?.user || chain.find((g) => g.user)?.user || '',
  )
  const inheritedKey = $derived(h && !h.own_key && h.key ? keys.find((k) => k.id === h.key)?.name : undefined)
  let tags = $state(d.tags)
  let color = $state(d.color)
  let prod = $state(d.prod)
  let jump = $state(d.jump)
  let password = $state(d.password)
  let clearPassword = $state(d.clearPassword)
  let notes = $state(d.notes)
  let error = $state('')
  let busy = $state(false)

  const current = (): HostDraft => ({
    id: initial.id, name, address, port, user, group, key, identity, theme, tags, color, prod, jump, notes, password, clearPassword,
  })
  const edited = $derived.by(() => {
    const now = current() as unknown as Record<string, unknown>
    return Object.entries(initial).some(([k, v]) => now[k] !== v)
  })
  // Saved or cancelled: nothing to keep. Gone any other way with edits: kept for the next opening.
  let done = false
  onDestroy(() => {
    if (!done && edited) keepHostDraft(current())
  })
  function close(changed: boolean) {
    done = true
    keepHostDraft(null)
    onclose(changed)
  }

  async function run(action: () => Promise<unknown>) {
    busy = true
    error = ''
    try {
      await action()
      password = ''
      close(true)
    } catch (err) {
      error = errorText(err)
    } finally {
      busy = false
    }
  }

  const save = () =>
    run(() =>
      api.saveHost({
        id: h?.id,
        // No name: the address is the name.
        name: name.trim() || address.trim(),
        // A phone keyboard adds a space after a word: «192.0.2.1 » would not resolve.
        address: address.trim(),
        port: port ? Number(port) : undefined,
        user: user.trim() || undefined,
        group: group || undefined,
        key: key || undefined,
        identity: identity || undefined,
        theme: theme || undefined,
        tags: tags.split(',').map((s) => s.trim()).filter(Boolean),
        color,
        prod,
        jump: jump ? [jump] : [],
        password: password || undefined,
        clear_password: clearPassword,
        notes,
      }),
    )
</script>

<Dialog
  title={h ? h.name : t('host.new')}
  onclose={() => close(false)}
  onsubmit={save}
  dirty={edited}
  ondelete={h && (() => run(() => api.deleteRecord(h.id)))}
  {error}
  {busy}
>
  <label class="wide">{t('field.name')}<input class="input" bind:value={name} placeholder={address.trim()} /></label>
  <label class="wide2">{t('field.address')}<input class="input mono" bind:value={address} placeholder="203.0.113.10" spellcheck="false" required /></label>
  <label>{t('field.port')}<input class="input mono" bind:value={port} inputmode="numeric" placeholder="22" /></label>
  <!-- SSH always sends a user name: without one here, the identity or a group gives it. -->
  <label>{t('field.user')}<input class="input" bind:value={user} required={!inheritedUser} placeholder={inheritedUser ? `${inheritedUser} · ${t('field.fromAbove')}` : ''} /></label>
  <label>{t('field.group')}
    <select class="input" bind:value={group}>
      <option value="">—</option>
      {#each groups as g}<option value={g.id}>{g.name}</option>{/each}
    </select>
  </label>
  <label>{t('field.key')}
    <select class="input" bind:value={key}>
      <option value="">{inheritedKey ? `— ${inheritedKey} · ${t('field.fromAbove')}` : '—'}</option>
      {#each keys as k}<option value={k.id}>{k.name}{k.local ? ` (${t('keys.local')})` : ''}</option>{/each}
    </select>
  </label>
  <label class="wide">{t('field.password')}
    <Secret
      autocomplete="new-password"
      bind:value={password}
      disabled={clearPassword}
      placeholder={h?.has_password ? t('field.passwordKept') : ''} />
  </label>
  {#if h?.has_password}
    <label class="check wide"><input type="checkbox" bind:checked={clearPassword} />{t('field.clearPassword')}</label>
  {/if}
  <label class="wide2">{t('field.identity')}
    <select class="input" bind:value={identity}>
      <option value="">—</option>
      {#each identities as i}<option value={i.id}>{i.name}{i.user ? ` (${i.user})` : ''}</option>{/each}
    </select>
  </label>
  <label>{t('field.jump')}
    <select class="input" bind:value={jump}>
      <option value="">—</option>
      {#each hosts.filter((x) => x.id !== h?.id) as x}<option value={x.id}>{x.name}</option>{/each}
    </select>
  </label>
  <div class="wide field">
    <span>{t('field.scheme')}</span>
    <SchemePicker
      compact
      bind:value={theme}
      label={t('field.scheme')}
      inherit={h?.theme && !h.own_theme ? `${schemes[h.theme]?.name ?? h.theme} · ${t('field.fromGroup')}` : t('field.schemeDefault')}
    />
  </div>
  <label class="wide">{t('field.tags')}<input class="input" bind:value={tags} placeholder="nginx, prod-eu" /></label>
  <div class="wide row">
    <span>{t('field.color')}</span>
    {#each hostColors as c, i}
      <button type="button" class="sw" class:on={color === i} style:background={c} onclick={() => (color = i)} aria-label="{t('field.color')} {i + 1}"></button>
    {/each}
  </div>
  <label class="check wide prod" title={t('field.prodHint')}>
    <input type="checkbox" bind:checked={prod} />
    <span><strong>{t('field.prod')}</strong><span class="muted">{t('field.prodHint')}</span></span>
  </label>
  <label class="wide">{t('field.notes')}<textarea class="input" bind:value={notes} rows="2" autocapitalize="sentences"></textarea></label>
</Dialog>

<style>
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
  .sw {
    width: 20px;
    height: 20px;
    border: 0;
    border-radius: 50%;
    cursor: pointer;
  }
  .sw.on {
    box-shadow:
      0 0 0 2px var(--elevated),
      0 0 0 4px var(--text);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
  /* The box beside the bold title, not centred on the two lines. */
  :global(.grid) label.check.prod {
    align-items: flex-start;
  }
  .prod input {
    margin-top: 3px;
  }
  .prod > span {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .prod strong {
    color: var(--danger);
    font-weight: 600;
  }
</style>
