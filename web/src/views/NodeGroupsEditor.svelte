<script>
  import { createListKeyTracker } from '../data/listUtils.js';
  import { displayPattern, matchNodeTags } from '../data/templateDocument.js';
  import NodeGroupCard from '../components/NodeGroupCard.svelte';
  import Plus from 'lucide-svelte/icons/plus';
  import Search from 'lucide-svelte/icons/search';
  import X from 'lucide-svelte/icons/x';
  import Zap from 'lucide-svelte/icons/zap';
  import MousePointerClick from 'lucide-svelte/icons/mouse-pointer-click';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';

  let {
    nodeGroups = [],
    allAvailableTags = [],
    onAdd = () => {},
    onUpdate = () => {},
    onUpdateField = null,
    validateTag = null,
    onRenameTag = null,
    onRemove = () => {},
    onMove = () => {},
    onUpdatePattern = () => {},
  } = $props();

  const nodeGroupKeyTracker = createListKeyTracker('node_group');
  let nodeGroupKeys = $derived(nodeGroupKeyTracker.sync(nodeGroups));

  let nodeGroupSearch = $state('');
  let expandedKeys = $state({});
  let allExpanded = $state(false);

  function toggleAllExpand() {
    allExpanded = !allExpanded;
    const nextMap = {};
    nodeGroupKeys.forEach((key) => {
      nextMap[key] = allExpanded;
    });
    expandedKeys = nextMap;
  }

  function toggleSingleExpand(key) {
    const current = expandedKeys[key] ?? allExpanded;
    expandedKeys = {
      ...expandedKeys,
      [key]: !current,
    };
  }

  function handleAdd() {
    const added = onAdd();
    if (added && typeof added === 'object') {
      const key = nodeGroupKeyTracker.keyForNewItem(added);
      expandedKeys = { ...expandedKeys, [key]: true };
    }
  }

  function handleMove(fromIdx, toIdx) {
    nodeGroupKeyTracker.noteMove(fromIdx, toIdx);
    onMove(fromIdx, toIdx);
  }

  function handleRemove(idx) {
    nodeGroupKeyTracker.noteRemove(idx);
    onRemove(idx);
  }

  let nodeGroupStats = $derived.by(() => {
    let urltestCount = 0;
    let selectorCount = 0;
    let zeroMatchCount = 0;
    const matchedTagSet = new Set();

    for (const g of nodeGroups) {
      if (g.type === 'urltest') urltestCount++;
      else if (g.type === 'selector') selectorCount++;

      const pattern = displayPattern(g.outbounds);
      const matched = matchNodeTags(pattern, allAvailableTags);
      if (matched.ok) {
        if (matched.tags.length === 0) zeroMatchCount++;
        matched.tags.forEach((t) => matchedTagSet.add(t));
      }
    }

    return {
      total: nodeGroups.length,
      urltestCount,
      selectorCount,
      zeroMatchCount,
      uniqueMatchedCount: matchedTagSet.size,
      totalAvailableCount: allAvailableTags.length,
    };
  });

  let filteredNodeGroupsWithIndex = $derived.by(() => {
    return nodeGroups
      .map((group, originalIndex) => ({
        group,
        originalIndex,
        key: nodeGroupKeys[originalIndex],
      }))
      .filter(({ group }) => {
        if (!nodeGroupSearch.trim()) return true;
        const q = nodeGroupSearch.trim().toLowerCase();
        const tag = (group.tag || '').toLowerCase();
        const pattern = displayPattern(group.outbounds).toLowerCase();
        return tag.includes(q) || pattern.includes(q);
      });
  });
</script>

<div class="space-y-3.5">
  <!-- Header bar with description & Add button -->
  <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 px-0.5">
    <div class="text-xs text-slate-400">
      通过正则表达式从节点源动态筛选并聚合节点，支持自动测速优选与手动切换（基于当前全部可用节点源汇总预览）。
    </div>
    <button
      type="button"
      onclick={handleAdd}
      class="btn btn-secondary btn-cta shrink-0 self-start sm:self-auto"
    >
      <Plus size={13} aria-hidden="true" />
      <span>添加节点分组</span>
    </button>
  </div>

  <!-- Stats & Search Toolbar -->
  <div
    class="surface-card flex flex-col sm:flex-row items-stretch sm:items-center justify-between gap-2.5 p-2.5 text-xs"
  >
    <!-- Metrics Badges -->
    <div class="flex flex-wrap items-center gap-1.5 font-mono tabular-nums text-[11px]">
      <span class="surface-chip px-2 py-0.5 text-slate-200 font-medium">
        全部 {nodeGroupStats.total}
      </span>
      <span class="surface-well inline-flex items-center gap-1 px-2 py-0.5 text-slate-300">
        <Zap size={11} class="text-slate-400" aria-hidden="true" />
        <span>测速 {nodeGroupStats.urltestCount}</span>
      </span>
      <span class="surface-well inline-flex items-center gap-1 px-2 py-0.5 text-slate-300">
        <MousePointerClick size={11} class="text-slate-400" aria-hidden="true" />
        <span>手动 {nodeGroupStats.selectorCount}</span>
      </span>
      <span class="surface-well px-2 py-0.5 text-slate-300">
        覆盖 {nodeGroupStats.uniqueMatchedCount} / {nodeGroupStats.totalAvailableCount} 节点
      </span>
      {#if nodeGroupStats.zeroMatchCount > 0}
        <span
          class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-amber-950/60 text-amber-300 border border-amber-800/50"
        >
          <AlertCircle size={11} aria-hidden="true" />
          <span>{nodeGroupStats.zeroMatchCount} 个空命中</span>
        </span>
      {/if}
    </div>

    <!-- Filter Search & Accordion Toggle -->
    <div class="flex items-center gap-2">
      <div class="relative flex-1 sm:w-52">
        <Search
          size={12}
          aria-hidden="true"
          class="absolute left-2.5 top-1/2 -translate-y-1/2 text-slate-500"
        />
        <input
          type="text"
          name="nodeGroupSearch"
          autocomplete="off"
          spellcheck="false"
          bind:value={nodeGroupSearch}
          aria-label="搜索节点分组或正则"
          placeholder="搜索分组或正则…"
          class="field w-full pl-7 pr-6 py-1 text-xs"
        />
        {#if nodeGroupSearch}
          <button
            type="button"
            onclick={() => (nodeGroupSearch = '')}
            class="absolute right-2 top-1/2 -translate-y-1/2 text-slate-500 hover:text-slate-300"
            aria-label="清空搜索"
          >
            <X size={11} aria-hidden="true" />
          </button>
        {/if}
      </div>

      <button
        type="button"
        aria-pressed={allExpanded}
        onclick={toggleAllExpand}
        class="btn btn-secondary btn-row shrink-0"
      >
        <span>{allExpanded ? '全部折叠' : '全部展开'}</span>
      </button>
    </div>
  </div>

  <!-- Cards List -->
  {#if filteredNodeGroupsWithIndex.length === 0}
    <div
      class="rounded-lg border border-dashed border-slate-800 p-8 text-center text-xs text-slate-500"
    >
      {nodeGroupSearch ? '未找到符合条件的分组' : '暂无节点分组，点击上方按钮添加'}
    </div>
  {:else}
    <div class="space-y-2">
      {#each filteredNodeGroupsWithIndex as { group, originalIndex, key } (key)}
        <NodeGroupCard
          {group}
          index={originalIndex}
          total={nodeGroups.length}
          {allAvailableTags}
          isExpanded={expandedKeys[key] ?? allExpanded}
          onToggleExpand={() => toggleSingleExpand(key)}
          onUpdateField={onUpdateField ? (patch) => onUpdateField(originalIndex, patch) : null}
          validateTag={validateTag ? (nextTag) => validateTag(originalIndex, nextTag) : null}
          onRenameTag={onRenameTag ? (nextTag) => onRenameTag(originalIndex, nextTag) : null}
          onRemove={() => handleRemove(originalIndex)}
          onMoveUp={() => handleMove(originalIndex, originalIndex - 1)}
          onMoveDown={() => handleMove(originalIndex, originalIndex + 1)}
          onUpdatePattern={(pattern) => onUpdatePattern(originalIndex, pattern)}
        />
      {/each}
    </div>
  {/if}
</div>
