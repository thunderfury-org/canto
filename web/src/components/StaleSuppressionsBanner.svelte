<script>
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Trash2 from 'lucide-svelte/icons/trash-2';

  let {
    staleSuppressions = [],
    items = null,
    titleText = '',
    clearLabel = '一键清理失效屏蔽项',
    ruleNoun = '规则',
    emptyConditionText = '全部流量',
    summarize = () => ({ conditionsText: '', resultText: '' }),
    onClear = () => {},
  } = $props();

  let displayItems = $derived(
    Array.isArray(items)
      ? items
      : staleSuppressions.map((staleRule) => {
          const summary = summarize(staleRule);
          return `${summary.conditionsText || emptyConditionText} → ${summary.resultText || '默认'}`;
        }),
  );

  let resolvedTitle = $derived(
    titleText || `失效屏蔽项：基础模板已修改或移除以下 ${displayItems.length} 条${ruleNoun}`,
  );
</script>

{#if displayItems.length > 0}
  <div
    aria-live="polite"
    class="rounded-lg border border-amber-200 bg-amber-50 p-3 flex flex-col sm:flex-row sm:items-start justify-between gap-2.5 text-xs text-amber-800"
  >
    <div class="space-y-1 min-w-0">
      <div class="font-semibold flex items-center gap-1.5">
        <AlertTriangle size={14} class="shrink-0" aria-hidden="true" />
        <span>{resolvedTitle}</span>
      </div>
      <ul class="list-disc pl-5 space-y-0.5 font-mono text-[11px] text-amber-800">
        {#each displayItems as line}
          <li>{line}</li>
        {/each}
      </ul>
    </div>
    <button type="button" onclick={() => onClear()} class="btn btn-secondary shrink-0">
      <Trash2 size={12} aria-hidden="true" />
      <span>{clearLabel}</span>
    </button>
  </div>
{/if}
