<script>
  import GitBranchPlus from 'lucide-svelte/icons/git-branch-plus';
  import Undo2 from 'lucide-svelte/icons/undo-2';

  let {
    part = 'badge',
    isDerived = false,
    overridden = false,
    moduleKey = '',
    qualifier = '',
    compact = false,
    scalar = false,
    onToggleOverride = () => {},
    onRestoreInherit = () => {},
  } = $props();

  let badgeLabel = $derived(
    (overridden ? '本端覆写' : '继承') + (qualifier ? ` (${qualifier})` : ''),
  );
  let iconSize = $derived(scalar ? 11 : compact ? 12 : 13);
  let buttonClass = $derived(
    scalar
      ? 'btn btn-secondary text-[11px] px-2 py-0.5'
      : compact
        ? 'btn btn-secondary text-xs px-2.5 py-1'
        : 'btn btn-secondary shrink-0',
  );
  let overrideLabel = $derived(scalar ? '覆写' : '覆写本模块');
</script>

{#if isDerived}
  {#if part === 'badge' || part === 'both'}
    <span
      class="font-sans text-[10px] font-medium px-1.5 py-0.5 rounded border {overridden
        ? 'bg-brand-50 border-brand-200 text-brand-700'
        : 'bg-slate-100 border-slate-200 text-slate-600'}"
    >
      {badgeLabel}
    </span>
  {/if}
  {#if part === 'button' || part === 'both'}
    {#if overridden}
      <button type="button" onclick={() => onRestoreInherit(moduleKey)} class={buttonClass}>
        <Undo2 size={iconSize} aria-hidden="true" />
        <span>恢复继承</span>
      </button>
    {:else}
      <button type="button" onclick={() => onToggleOverride(moduleKey)} class={buttonClass}>
        <GitBranchPlus size={iconSize} aria-hidden="true" />
        <span>{overrideLabel}</span>
      </button>
    {/if}
  {/if}
{/if}
