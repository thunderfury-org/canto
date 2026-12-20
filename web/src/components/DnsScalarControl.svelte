<script>
  import GitBranchPlus from 'lucide-svelte/icons/git-branch-plus';
  import Undo2 from 'lucide-svelte/icons/undo-2';

  let { overridden = false, onBegin = () => {}, onClear = () => {} } = $props();
</script>

<span
  class="text-[10px] font-medium px-1.5 py-0.5 rounded border {overridden
    ? 'bg-brand-50 border-brand-200 text-brand-700'
    : 'bg-slate-100 border-slate-200 text-slate-600'}"
>
  {overridden ? '本端覆写' : '继承'}
</span>
{#if overridden}
  <button type="button" onclick={() => onClear()} class="btn btn-secondary text-[11px] px-2 py-0.5">
    <Undo2 size={11} aria-hidden="true" />
    <span>恢复继承</span>
  </button>
{:else}
  <button type="button" onclick={() => onBegin()} class="btn btn-secondary text-[11px] px-2 py-0.5">
    <GitBranchPlus size={11} aria-hidden="true" />
    <span>覆写</span>
  </button>
{/if}
