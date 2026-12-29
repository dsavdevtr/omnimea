<!-- Create or edit a group: hosts in it inherit its user and key (and a nested group its parent's). -->
<script lang="ts">
  import { api, errorText, type GroupView, type IdentityView, type KeyView } from '../api'
  import SchemePicker from './SchemePicker.svelte'
  import { t } from '../i18n'
  import Dialog from './Dialog.svelte'

  let {
    group,
    groups,
    keys,
    identities,
    onclose,
  }: { group?: GroupView; groups: GroupView[]; keys: KeyView[]; identities: IdentityView[]; onclose: (changed: boolean) => void } =
    $props()

  // svelte-ignore state_referenced_locally
  const g = group
  let name = $state(g?.name ?? '')
  let parent = $state(g?.parent ?? '')
  let user = $state(g?.user ?? '')
  let key = $state(g?.key ?? '')
  let identity = $state(g?.identity ?? '')
  let theme = $state(g?.theme ?? '')
  let error = $state('')
  let busy = $state(false)

  // A group cannot sit inside itself or inside one of its own subgroups.
  // Depth-limited: synced edits can form a cycle.
  const inside = (id: string): boolean => {
    let p: string | null = id
    for (let depth = 0; p && depth < 32; depth++, p = groups.find((x) => x.id === p)?.parent ?? null) if (p === g?.id) return true
    return false
  }
  // svelte-ignore state_referenced_locally
  const parents = groups.filter((x) => !inside(x.id))

  async function run(action: () => Promise<unknown>) {
    busy = true
    error = ''
    try {
      await action()
      onclose(true)
    } catch (e) {
      error = errorText(e)
    } finally {
      busy = false
    }
  }
</script>

<Dialog
  title={g ? g.name : t('group.new')}
  onclose={() => onclose(false)}
  onsubmit={() => run(() => api.saveGroup({ id: g?.id, name, parent: parent || undefined, user: user || undefined, key: key || undefined, identity: identity || undefined, theme: theme || undefined }))}
  ondelete={g && (() => run(() => api.deleteRecord(g.id)))}
  {error}
  {busy}
  width={520}
>
  <label class="wide">{t('field.name')}<input class="input" bind:value={name} required /></label>
  <label class="wide">{t('group.parent')}
    <select class="input" bind:value={parent}>
      <option value="">—</option>
      {#each parents as p}<option value={p.id}>{p.name}</option>{/each}
    </select>
  </label>
  <label class="wide2">{t('field.user')}<input class="input" bind:value={user} /></label>
  <label>{t('field.key')}
    <select class="input" bind:value={key}>
      <option value="">—</option>
      {#each keys as k}<option value={k.id}>{k.name}</option>{/each}
    </select>
  </label>
  <label class="wide">{t('field.identity')}
    <select class="input" bind:value={identity}>
      <option value="">—</option>
      {#each identities as i}<option value={i.id}>{i.name}{i.user ? ` (${i.user})` : ''}</option>{/each}
    </select>
  </label>
  <div class="wide field">
    <span>{t('field.scheme')}</span>
    <SchemePicker
      compact bind:value={theme} label={t('field.scheme')} inherit={t('field.schemeDefault')} />
  </div>
  <p class="hint wide">{g ? t('group.deleteHint') : t('group.hint')}</p>
</Dialog>

<style>
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: var(--font-size-sm);
    color: var(--text-2);
  }
</style>
