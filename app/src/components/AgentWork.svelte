<!-- What the agent does on its own (ACP): the goal it keeps working towards, and the commands it left
     running in the background, each with its stop. -->
<script lang="ts">
  import { LoaderCircle, Pause, Play, Square, SquareTerminal, Target, X } from '@lucide/svelte'
  import type { AcpGoal } from '../api'
  import type { AcpTask } from '../sessions.svelte'
  import { t } from '../i18n'

  let {
    goal,
    tasks,
    pausable,
    disabled,
    onGoal,
    onStop,
  }: {
    goal: AcpGoal | null
    tasks: AcpTask[]
    /** The agent can pause its goal and go on with it (Codex). */
    pausable: boolean
    disabled: boolean
    onGoal: (action: 'pause' | 'resume' | 'clear') => Promise<void>
    onStop: (id: string) => Promise<void>
  } = $props()

  const STATES = ['active', 'paused', 'blocked', 'limited', 'complete']
  let sending = $state('')
  async function act(what: string, run: () => Promise<void>) {
    if (sending) return
    sending = what
    try {
      await run()
    } finally {
      sending = ''
    }
  }
</script>

{#if goal || tasks.length}
  <section class="work" aria-label={t('agent.ownWork')}>
    {#if goal}
      <div class="work-row goal-row">
        <Target size={14} />
        <span class="work-text"><b>{t('agent.goal')}</b> {goal.objective}</span>
        <span class="work-state">{STATES.includes(goal.status) ? t(`agent.goal.${goal.status}` as 'agent.goal.active') : goal.status}</span>
        {#if pausable && goal.status !== 'complete'}
          {@const go = goal.status === 'active' ? 'pause' : 'resume'}
          <button type="button" class="btn ghost icon small" disabled={disabled || !!sending} title={t(`agent.goal.${go}`)} aria-label={t(`agent.goal.${go}`)} onclick={() => void act(go, () => onGoal(go))}>
            {#if sending === go}<LoaderCircle size={14} class="spin" />{:else if go === 'pause'}<Pause size={14} />{:else}<Play size={14} />{/if}
          </button>
        {/if}
        <button type="button" class="btn ghost icon small" disabled={disabled || !!sending} title={t('agent.goal.clear')} aria-label={t('agent.goal.clear')} onclick={() => void act('clear', () => onGoal('clear'))}>
          {#if sending === 'clear'}<LoaderCircle size={14} class="spin" />{:else}<X size={14} />{/if}
        </button>
      </div>
    {/if}
    {#if tasks.length}
      <div class="work-list">
        {#each tasks as x (x.id)}
          <div class="work-row task-row">
            <SquareTerminal size={14} />
            <span class="work-text mono" title={x.name}>{x.name}</span>
            <span class="work-state">{t('agent.inBackground')}</span>
            <button type="button" class="btn ghost icon small" disabled={disabled || !!sending || x.state === 'stopping'} title={t('agent.stopTask')} aria-label="{t('agent.stopTask')}: {x.name}" onclick={() => void act(x.id, () => onStop(x.id))}>
              {#if sending === x.id || x.state === 'stopping'}<LoaderCircle size={14} class="spin" />{:else}<Square size={13} />{/if}
            </button>
          </div>
        {/each}
      </div>
    {/if}
  </section>
{/if}

<style>
  .work {
    max-width: 780px;
    box-sizing: border-box;
    margin: 0 auto var(--space-2);
    padding: 3px 4px 3px 10px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--surface);
  }
  .work-list {
    max-height: 132px;
    overflow-y: auto;
  }
  .work-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 34px;
    font-size: 12.5px;
  }
  .work-row > :global(svg) {
    flex: none;
    color: var(--accent);
  }
  .work-text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .work-state {
    flex: none;
    font-size: 11.5px;
    color: var(--text-2);
  }
  @media (pointer: coarse) {
    .work-row {
      min-height: 42px;
    }
  }
</style>
