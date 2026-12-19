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
    onToggleOverride = () => {},
    onRestoreInherit = () => {},
  } = $props();

  let badgeLabel = $derived(
    (overridden ? '本端覆写' : '继承') + (qualifier ? ` (${qualifier})` : ''),
  );
  let iconSize = $derived(compact ? 12 : 13);
  let buttonClass = $derived(
    compact ? 'btn btn-secondary text-xs px-2.5 py-1' : 'btn btn-secondary shrink-0',
  );
</script>

{#if isDerived}
  {#if part === 'badge'}
    <span
      class="text-[10px] font-medium px-1.5 py-0.5 rounded border {overridden
        ? 'bg-brand-50 border-brand-200 text-brand-700'
        : 'bg-slate-100 border-slate-200 text-slate-600'}"
    >
      {badgeLabel}
    </span>
  {:else if overridden}
    <button type="button" onclick={() => onRestoreInherit(moduleKey)} class={buttonClass}>
      <Undo2 size={iconSize} aria-hidden="true" />
      <span>恢复继承</span>
    </button>
  {:else}
    <button type="button" onclick={() => onToggleOverride(moduleKey)} class={buttonClass}>
      <GitBranchPlus size={iconSize} aria-hidden="true" />
      <span>覆写本模块</span>
    </button>
  {/if}
{/if}
