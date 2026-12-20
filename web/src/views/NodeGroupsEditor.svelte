<script>
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { createListKeyTracker, prefersReducedMotion } from '../data/listUtils.js';
  import {
    displayPattern,
    matchNodeTags,
    NODE_GROUP_REGEX_PRESETS,
  } from '../data/templateDocument.js';
  import TagRenameInput from '../components/TagRenameInput.svelte';
  import ActionMenu from '../components/ActionMenu.svelte';
  import Drawer from '../components/Drawer.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import Check from 'lucide-svelte/icons/check';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Layers from 'lucide-svelte/icons/layers';
  import MousePointerClick from 'lucide-svelte/icons/mouse-pointer-click';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import Search from 'lucide-svelte/icons/search';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import X from 'lucide-svelte/icons/x';
  import Zap from 'lucide-svelte/icons/zap';

  let {
    nodeGroups = [],
    allAvailableTags = [],
    readonly = false,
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
  const reducedMotion = prefersReducedMotion();
  let nodeGroupKeys = $derived(nodeGroupKeyTracker.sync(nodeGroups));

  let nodeGroupSearch = $state('');
  let dragFrom = $state(-1);
  let dragOver = $state(-1);
  let editingKey = $state(null);
  let showAllNodes = $state(false);
  let isPresetOpen = $state(false);

  let dragDisabled = $derived(readonly || Boolean(nodeGroupSearch.trim()));

  let editingEntry = $derived.by(() => {
    if (!editingKey) return null;
    const idx = nodeGroupKeys.indexOf(editingKey);
    if (idx === -1 || !nodeGroups[idx]) return null;
    const group = nodeGroups[idx];
    const currentPattern = displayPattern(group.outbounds);
    const matched = matchNodeTags(currentPattern, allAvailableTags);
    return {
      group,
      idx,
      currentPattern,
      matched,
      matchedNodes: matched.tags,
      isValidRegex: matched.ok,
    };
  });

  function openEdit(key) {
    editingKey = key;
    showAllNodes = false;
    isPresetOpen = false;
  }

  function closeEdit() {
    editingKey = null;
    showAllNodes = false;
    isPresetOpen = false;
  }

  function patchGroup(idx, patch) {
    if (readonly) return;
    if (onUpdateField) {
      onUpdateField(idx, patch);
    } else if (nodeGroups[idx]) {
      Object.assign(nodeGroups[idx], patch);
      onUpdate();
    }
  }

  function onDragStart(event, index) {
    if (dragDisabled) return;
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', String(index));

    const row = event.currentTarget.closest('[role="listitem"]');
    if (row && event.dataTransfer.setDragImage) {
      event.dataTransfer.setDragImage(row, 24, Math.round(row.offsetHeight / 2) || 20);
    }

    setTimeout(() => {
      dragFrom = index;
    }, 0);
  }

  function onDragOver(event, index) {
    if (dragFrom === -1 || dragDisabled) return;
    event.preventDefault();
    if (event.dataTransfer) {
      event.dataTransfer.dropEffect = 'move';
    }
    dragOver = index;
  }

  function onDrop(event, index) {
    event.preventDefault();
    const from = dragFrom;
    dragFrom = -1;
    dragOver = -1;
    if (from < 0 || from === index || dragDisabled) return;
    handleMove(from, index);
  }

  function onDragEnd() {
    dragFrom = -1;
    dragOver = -1;
  }

  function handleAdd() {
    if (readonly) return;
    const added = onAdd();
    if (added && typeof added === 'object') {
      const key = nodeGroupKeyTracker.keyForNewItem(added);
      openEdit(key);
    }
  }

  function handleMove(fromIdx, toIdx) {
    if (readonly) return;
    nodeGroupKeyTracker.noteMove(fromIdx, toIdx);
    onMove(fromIdx, toIdx);
  }

  function handleRemove(idx) {
    if (readonly) return;
    const removedKey = nodeGroupKeys[idx];
    nodeGroupKeyTracker.noteRemove(idx);
    if (editingKey === removedKey) {
      closeEdit();
    }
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
      .map((group, originalIndex) => {
        const pattern = displayPattern(group.outbounds);
        const matched = matchNodeTags(pattern, allAvailableTags);
        return {
          group,
          originalIndex,
          key: nodeGroupKeys[originalIndex],
          pattern,
          matched,
        };
      })
      .filter(({ group, pattern }) => {
        if (!nodeGroupSearch.trim()) return true;
        const q = nodeGroupSearch.trim().toLowerCase();
        const tag = (group.tag || '').toLowerCase();
        return tag.includes(q) || pattern.toLowerCase().includes(q);
      });
  });
</script>

<div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3.5">
  <!-- Title & Action -->
  <div class="flex items-center justify-between border-b border-slate-200 pb-3 gap-3">
    <div>
      <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5">
        <Layers size={15} class="text-slate-500" aria-hidden="true" />
        <span>节点分组 (Node Groups)</span>
        {#if readonly}
          <span
            class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-slate-100 border-slate-200 text-slate-600"
          >
            继承
          </span>
        {/if}
      </h3>
      <span class="text-xs text-slate-500"
        >{readonly
          ? '只读继承自基础模板，可搜索或点击任意行在右侧抽屉中查看配置与命中节点预览'
          : '通过正则表达式从节点源筛选并聚合代理节点，点击任意行在右侧抽屉中编辑规则与预览命中'}</span
      >
    </div>
    <button type="button" disabled={readonly} onclick={handleAdd} class="btn btn-primary shrink-0">
      <Plus size={13} aria-hidden="true" />
      <span>添加节点分组</span>
    </button>
  </div>

  <!-- Stats & Search Context Bar -->
  <div
    class="bg-slate-50 border border-slate-200 rounded-lg px-3.5 py-2 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 text-xs"
  >
    <div class="flex flex-wrap items-center gap-1.5 font-mono tabular-nums text-[11px]">
      <span class="px-2 py-0.5 rounded bg-white border border-slate-200 text-slate-700 font-medium">
        全部 {nodeGroupStats.total}
      </span>
      <span
        class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-white border border-slate-200 text-slate-700"
      >
        <Zap size={11} class="text-slate-500" aria-hidden="true" />
        <span>测速 {nodeGroupStats.urltestCount}</span>
      </span>
      <span
        class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-white border border-slate-200 text-slate-700"
      >
        <MousePointerClick size={11} class="text-slate-500" aria-hidden="true" />
        <span>手动 {nodeGroupStats.selectorCount}</span>
      </span>
      <span class="px-2 py-0.5 rounded bg-white border border-slate-200 text-slate-700">
        覆盖 {nodeGroupStats.uniqueMatchedCount} / {nodeGroupStats.totalAvailableCount} 节点
      </span>
      {#if nodeGroupStats.zeroMatchCount > 0}
        <span
          class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-amber-50 text-amber-700 border border-amber-200"
        >
          <AlertTriangle size={11} aria-hidden="true" />
          <span>{nodeGroupStats.zeroMatchCount} 个空命中</span>
        </span>
      {/if}
    </div>

    <div class="relative sm:w-56">
      <Search
        size={12}
        aria-hidden="true"
        class="absolute left-2.5 top-1/2 -translate-y-1/2 text-slate-400"
      />
      <input
        type="text"
        name="nodeGroupSearch"
        autocomplete="off"
        spellcheck="false"
        bind:value={nodeGroupSearch}
        aria-label="搜索节点分组或正则"
        placeholder="搜索分组或正则…"
        class="field w-full pl-7 pr-6 py-1 text-xs bg-white"
      />
      {#if nodeGroupSearch}
        <button
          type="button"
          onclick={() => (nodeGroupSearch = '')}
          class="absolute right-2 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-700"
          aria-label="清空搜索"
        >
          <X size={11} aria-hidden="true" />
        </button>
      {/if}
    </div>
  </div>

  <!-- Node Groups Unified Table / List -->
  {#if filteredNodeGroupsWithIndex.length === 0}
    {#if nodeGroupSearch}
      <EmptyState
        compact
        icon={Search}
        title="未找到符合条件的分组"
        description="没有名称或正则包含「{nodeGroupSearch}」的节点分组。"
        actionLabel="清空搜索"
        actionVariant="secondary"
        onAction={() => (nodeGroupSearch = '')}
      />
    {:else}
      <EmptyState
        compact
        icon={Layers}
        title="还没有节点分组"
        description="通过正则表达式从节点源筛选并聚合节点，支持自动测速优选与手动选择。"
        actionLabel={readonly ? '' : '添加节点分组'}
        onAction={handleAdd}
      />
    {/if}
  {:else}
    <div class="border border-slate-200 rounded-lg overflow-hidden bg-slate-50">
      <!-- Header -->
      <div
        class="hidden md:flex items-center gap-3 px-3 py-2 bg-slate-50 border-b border-slate-200 text-[11px] font-mono text-slate-500 select-none"
      >
        <span class="w-14 text-center shrink-0">序号</span>
        <span class="w-52 shrink-0 font-sans">分组名称与类型</span>
        <span class="flex-1 min-w-0 font-sans">筛选正则与参数</span>
        <span class="w-24 text-right shrink-0 font-sans">命中节点</span>
        <span class="w-10 text-right shrink-0 font-sans">操作</span>
      </div>

      <!-- Rows List -->
      <div class="divide-y divide-slate-200" role="list">
        {#each filteredNodeGroupsWithIndex as { group, originalIndex, key, pattern, matched } (key)}
          {@const isDragging = dragFrom === originalIndex}
          {@const isOver =
            dragOver === originalIndex && dragFrom !== -1 && dragFrom !== originalIndex}
          {@const matchedCount = matched.tags.length}
          <div
            role="listitem"
            animate:flip={{ duration: reducedMotion ? 0 : 220, easing: cubicOut }}
            ondragover={(event) => onDragOver(event, originalIndex)}
            ondrop={(event) => onDrop(event, originalIndex)}
            class="group relative flex items-center gap-2 md:gap-3 px-3 py-2.5 bg-white transition-colors {isDragging
              ? 'opacity-30 bg-slate-50'
              : isOver
                ? 'bg-brand-50/60 ring-1 ring-brand-500/40 z-10'
                : 'hover:bg-slate-50'}"
          >
            {#if isOver}
              <div
                class="absolute inset-x-0 -top-px h-0.5 bg-brand-500 z-20 pointer-events-none"
              ></div>
            {/if}

            <!-- Col 1: Index + Drag Handle -->
            <div
              class="w-12 md:w-14 flex items-center justify-start md:justify-center gap-1 md:gap-1.5 shrink-0 text-slate-500 font-mono text-xs select-none"
            >
              <button
                type="button"
                draggable={!dragDisabled}
                disabled={dragDisabled}
                title={dragDisabled ? '搜索筛选时暂不支持拖动排序' : '拖动排序'}
                aria-label="拖动排序"
                class="p-0.5 rounded transition-colors bg-transparent border-0 {dragDisabled
                  ? 'text-slate-300 cursor-not-allowed'
                  : 'text-slate-400 group-hover:text-slate-700 hover:!text-slate-900 cursor-grab active:cursor-grabbing'}"
                ondragstart={(event) => onDragStart(event, originalIndex)}
                ondragend={onDragEnd}
              >
                <GripVertical size={13} aria-hidden="true" />
              </button>
              <span class="tabular-nums font-semibold text-[11px] text-slate-500"
                >{String(originalIndex + 1).padStart(2, '0')}</span
              >
            </div>

            <!-- Col 2, 3, 4: Seamless Clickable Row Body -->
            <button
              type="button"
              onclick={() => openEdit(key)}
              class="flex-1 min-w-0 flex flex-col md:flex-row md:items-center gap-1.5 md:gap-3 cursor-pointer border-0 bg-transparent py-0.5 text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-brand-600"
            >
              <!-- Col 2: Type & Name -->
              <div class="md:w-52 shrink-0 flex items-center gap-2 min-w-0">
                <span
                  class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[11px] font-mono font-medium shrink-0 bg-slate-100 text-slate-700 border border-slate-200"
                >
                  {#if group.type === 'urltest'}
                    <Zap size={10} class="text-slate-600" aria-hidden="true" />
                    <span>测速</span>
                  {:else}
                    <MousePointerClick size={10} class="text-slate-600" aria-hidden="true" />
                    <span>手动</span>
                  {/if}
                </span>
                <span
                  class="font-mono text-xs font-semibold text-slate-900 group-hover:text-brand-600 transition-colors truncate"
                  title={group.tag || '未命名分组'}
                >
                  {group.tag || '未命名分组'}
                </span>
              </div>

              <!-- Col 3: Regex Pattern & Params -->
              <div class="flex-1 min-w-0 flex items-center gap-2">
                <span
                  class="px-2 py-0.5 rounded text-[11px] font-mono border truncate max-w-[260px] md:max-w-[340px] {matched.ok
                    ? 'text-slate-600 bg-slate-50 border-slate-200'
                    : 'text-rose-700 bg-rose-50 border-rose-200'}"
                  title={pattern || '.*'}
                >
                  {pattern || '.*'}
                </span>
                {#if group.type === 'urltest'}
                  <span
                    class="hidden lg:inline text-[11px] font-mono tabular-nums text-slate-500 shrink-0"
                  >
                    {group.tolerance ?? '50'}ms · {group.interval || '3m'}
                  </span>
                {:else if group.default}
                  <span
                    class="hidden lg:inline text-[11px] font-mono text-slate-500 truncate max-w-[140px]"
                  >
                    默认: {group.default}
                  </span>
                {/if}
              </div>

              <!-- Col 4: Matched Count Badge -->
              <div class="md:w-24 shrink-0 flex md:justify-end">
                <span
                  class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded text-[11px] font-mono tabular-nums font-medium border {!matched.ok
                    ? 'bg-rose-50 text-rose-700 border-rose-200'
                    : matchedCount > 0
                      ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
                      : 'bg-amber-50 text-amber-700 border-amber-200'}"
                >
                  <span
                    class="w-1.5 h-1.5 rounded-full {!matched.ok
                      ? 'bg-rose-500'
                      : matchedCount > 0
                        ? 'bg-emerald-500'
                        : 'bg-amber-500'}"
                  ></span>
                  {#if !matched.ok}
                    <span>正则错误</span>
                  {:else if matchedCount === 0}
                    <span>0 命中</span>
                  {:else}
                    <span>{matchedCount} 节点</span>
                  {/if}
                </span>
              </div>
            </button>

            <!-- Col 5: Actions Menu -->
            <div class="w-10 flex items-center justify-end shrink-0">
              <ActionMenu
                ariaLabel="操作节点分组 {group.tag || originalIndex + 1}"
                items={readonly
                  ? [
                      {
                        label: '查看详情',
                        icon: Pencil,
                        onclick: () => openEdit(key),
                      },
                    ]
                  : [
                      {
                        label: '编辑分组',
                        icon: Pencil,
                        onclick: () => openEdit(key),
                      },
                      {
                        label: '上移',
                        icon: ArrowUp,
                        disabled: originalIndex === 0,
                        onclick: () => handleMove(originalIndex, originalIndex - 1),
                      },
                      {
                        label: '下移',
                        icon: ArrowDown,
                        disabled: originalIndex === nodeGroups.length - 1,
                        onclick: () => handleMove(originalIndex, originalIndex + 1),
                      },
                      {
                        label: '删除分组',
                        icon: Trash2,
                        danger: true,
                        dividerBefore: true,
                        onclick: () => handleRemove(originalIndex),
                      },
                    ]}
              />
            </div>
          </div>
        {/each}
      </div>
    </div>
  {/if}
</div>

<!-- Right Drawer Editor -->
{#if editingEntry}
  {@const group = editingEntry.group}
  {@const index = editingEntry.idx}
  {@const currentPattern = editingEntry.currentPattern}
  {@const matched = editingEntry.matched}
  {@const matchedNodes = editingEntry.matchedNodes}
  {@const isValidRegex = editingEntry.isValidRegex}
  <Drawer
    title="{readonly ? '查看' : '编辑'}节点分组 {String(index + 1).padStart(2, '0')} · {group.tag ||
      '未命名'}"
    widthClass="w-full sm:w-[32rem] sm:max-w-[calc(100vw-1rem)]"
    onclose={closeEdit}
  >
    <!-- Section 1: Basic Info -->
    <div class="space-y-3">
      <div class="text-xs font-semibold text-slate-800">基本信息</div>
      <div class="grid grid-cols-1 sm:grid-cols-12 gap-3">
        <div class="sm:col-span-7 space-y-1">
          <label class="block text-xs font-medium text-slate-500" for="drawer-ng-tag">
            分组名称
          </label>
          <TagRenameInput
            id="drawer-ng-tag"
            name="nodeGroupTag-{index}"
            value={group.tag ?? ''}
            ariaLabel="分组名称"
            placeholder="分组名称，如：香港节点…"
            inputClass="field w-full px-2.5 py-1.5 text-xs font-mono font-semibold"
            disabled={readonly}
            validate={validateTag ? (nextTag) => validateTag(index, nextTag) : null}
            onCommit={(nextTag) =>
              onRenameTag
                ? onRenameTag(index, nextTag)
                : (patchGroup(index, { tag: nextTag }), { ok: true })}
          />
        </div>

        <div class="sm:col-span-5 space-y-1">
          <label class="block text-xs font-medium text-slate-500" for="drawer-ng-type">
            分组类型
          </label>
          <select
            id="drawer-ng-type"
            name="nodeGroupType-{index}"
            disabled={readonly}
            value={group.type ?? 'urltest'}
            onchange={(e) => patchGroup(index, { type: e.currentTarget.value })}
            class="field w-full px-2.5 py-1.5 text-xs font-mono font-semibold cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed"
          >
            <option value="urltest">urltest（自动测速）</option>
            <option value="selector">selector（手动选择）</option>
          </select>
        </div>
      </div>
    </div>

    <!-- Section 2: Strategy Parameters -->
    <div class="rounded-lg border border-slate-200 bg-slate-50/70 p-3.5 text-xs space-y-3">
      <div class="text-xs font-semibold text-slate-800">策略参数</div>

      {#if group.type === 'urltest'}
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
          <label class="block">
            <span class="mb-1 block text-slate-500 font-medium">容差 (ms)</span>
            <input
              type="number"
              name="nodeGroupTolerance-{index}"
              inputmode="numeric"
              autocomplete="off"
              disabled={readonly}
              value={group.tolerance ?? ''}
              oninput={(e) => patchGroup(index, { tolerance: e.currentTarget.value })}
              placeholder="50…"
              class="field w-full px-2.5 py-1.5 font-mono text-xs tabular-nums"
            />
          </label>
          <label class="block">
            <span class="mb-1 block text-slate-500 font-medium">测速间隔</span>
            <input
              type="text"
              name="nodeGroupInterval-{index}"
              autocomplete="off"
              spellcheck="false"
              disabled={readonly}
              value={group.interval ?? ''}
              oninput={(e) => patchGroup(index, { interval: e.currentTarget.value })}
              placeholder="3m…"
              class="field w-full px-2.5 py-1.5 font-mono text-xs"
            />
          </label>
          <label class="block">
            <span class="mb-1 block text-slate-500 font-medium">空闲超时</span>
            <input
              type="text"
              name="nodeGroupIdleTimeout-{index}"
              autocomplete="off"
              spellcheck="false"
              disabled={readonly}
              value={group.idle_timeout ?? ''}
              oninput={(e) => patchGroup(index, { idle_timeout: e.currentTarget.value })}
              placeholder="30m（可选）…"
              class="field w-full px-2.5 py-1.5 font-mono text-xs"
            />
          </label>
        </div>
        <label class="block">
          <span class="mb-1 block text-slate-500 font-medium">测速 URL</span>
          <input
            type="url"
            name="nodeGroupUrl-{index}"
            autocomplete="off"
            spellcheck="false"
            disabled={readonly}
            value={group.url ?? ''}
            oninput={(e) => patchGroup(index, { url: e.currentTarget.value })}
            placeholder="https://www.gstatic.com/generate_204（可选）…"
            class="field w-full px-2.5 py-1.5 font-mono text-xs"
          />
        </label>
      {:else}
        <label class="block">
          <span class="mb-1 block text-slate-500 font-medium">默认选中节点 (default)</span>
          <input
            type="text"
            name="nodeGroupDefault-{index}"
            autocomplete="off"
            spellcheck="false"
            disabled={readonly}
            value={group.default ?? ''}
            oninput={(e) => patchGroup(index, { default: e.currentTarget.value })}
            placeholder="留空则取首个命中节点…"
            class="field w-full px-2.5 py-1.5 font-mono text-xs"
          />
        </label>
      {/if}

      <label class="inline-flex items-center gap-2 text-xs text-slate-700 cursor-pointer pt-0.5">
        <input
          type="checkbox"
          name="nodeGroupInterrupt-{index}"
          disabled={readonly}
          checked={Boolean(group.interrupt_exist_connections)}
          onchange={(e) =>
            patchGroup(index, { interrupt_exist_connections: e.currentTarget.checked })}
          class="rounded border-slate-300 bg-white accent-brand-600"
        />
        <span>切换时中断已有连接 (interrupt_exist_connections)</span>
      </label>
    </div>

    <!-- Section 3: Regex Pattern & Presets -->
    <div class="space-y-2">
      <div class="flex items-center justify-between">
        <label class="block text-xs font-semibold text-slate-800" for="drawer-ng-pattern">
          节点筛选正则 (不区分大小写)
        </label>

        <div class="relative">
          <button
            type="button"
            disabled={readonly}
            onclick={() => (isPresetOpen = !isPresetOpen)}
            aria-expanded={isPresetOpen}
            aria-haspopup="menu"
            class="flex items-center gap-1 text-[11px] text-slate-700 hover:text-slate-900 font-medium px-2 py-0.5 rounded hover:bg-slate-100 transition-colors cursor-pointer disabled:opacity-50 disabled:cursor-not-allowed"
          >
            <Sparkles size={11} aria-hidden="true" />
            <span>常用预设</span>
            <ChevronDown size={11} aria-hidden="true" />
          </button>

          {#if isPresetOpen}
            <button
              type="button"
              class="fixed inset-0 z-20 cursor-default bg-transparent"
              onclick={() => (isPresetOpen = false)}
              aria-label="关闭预设菜单"
            ></button>

            <div
              role="menu"
              tabindex="-1"
              onkeydown={(e) => {
                if (e.key === 'Escape') {
                  e.preventDefault();
                  isPresetOpen = false;
                }
              }}
              class="absolute right-0 top-full mt-1 z-30 w-60 rounded-lg border border-slate-200 bg-white py-1 text-xs shadow-sm"
            >
              <div
                class="px-2.5 py-1 text-[11px] font-semibold text-slate-500 border-b border-slate-200"
              >
                快捷填充地域与规则
              </div>
              {#each NODE_GROUP_REGEX_PRESETS as preset}
                <button
                  type="button"
                  role="menuitem"
                  onclick={() => {
                    onUpdatePattern(index, preset.pattern);
                    isPresetOpen = false;
                  }}
                  class="w-full text-left px-2.5 py-1.5 hover:bg-slate-100 text-slate-800 flex items-center justify-between transition-colors cursor-pointer"
                >
                  <div>
                    <div class="font-medium">{preset.label}</div>
                    <div class="text-[10px] text-slate-500 font-mono truncate max-w-[170px]">
                      {preset.pattern}
                    </div>
                  </div>
                  {#if currentPattern === preset.pattern}
                    <Check size={12} class="text-brand-600 shrink-0" aria-hidden="true" />
                  {/if}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      </div>

      <input
        id="drawer-ng-pattern"
        name="nodeGroupPattern-{index}"
        type="text"
        autocomplete="off"
        spellcheck="false"
        disabled={readonly}
        value={currentPattern}
        oninput={(e) => {
          if (!readonly) onUpdatePattern(index, e.currentTarget.value);
        }}
        placeholder="例如：港|hk 或 .*…"
        class="field w-full px-3 py-1.5 text-xs font-mono {isValidRegex
          ? 'border-slate-200 text-slate-800'
          : 'border-rose-300 text-rose-700 bg-rose-50'}"
      />
    </div>

    <!-- Section 4: Live Node Match Preview -->
    <div class="rounded-lg border border-slate-200 bg-white p-3 space-y-2">
      <div class="flex items-center justify-between text-xs">
        <span class="font-medium text-slate-700" aria-live="polite">
          {#if !isValidRegex}
            <span class="text-rose-700">{matched.error || '正则表达式语法错误，无法解析'}</span>
          {:else if matchedNodes.length === 0}
            <span class="text-amber-700">当前节点源中未命中任何节点</span>
          {:else}
            <span class="text-emerald-700 tabular-nums">命中 {matchedNodes.length} 个节点</span>
          {/if}
        </span>
        <span class="text-[11px] text-slate-500 font-mono tabular-nums">
          可用源节点: {allAvailableTags.length}
        </span>
      </div>

      {#if isValidRegex && matchedNodes.length > 0}
        <div class="flex flex-wrap gap-1.5 max-h-56 overflow-y-auto pt-1">
          {#each showAllNodes ? matchedNodes : matchedNodes.slice(0, 24) as nodeTag}
            <span
              class="inline-block px-2 py-0.5 rounded text-[11px] font-mono bg-slate-50 border border-slate-200 text-slate-700 break-all"
            >
              {nodeTag}
            </span>
          {/each}
        </div>

        {#if matchedNodes.length > 24}
          <div class="flex justify-end pt-1">
            <button
              type="button"
              onclick={() => (showAllNodes = !showAllNodes)}
              class="text-[11px] text-brand-600 hover:text-brand-700 font-medium transition-colors cursor-pointer"
            >
              {showAllNodes ? '收起部分节点' : `查看全部 (${matchedNodes.length} 个节点)`}
            </button>
          </div>
        {/if}
      {/if}
    </div>

    {#snippet footer()}
      <div
        class="px-6 py-4 border-t border-slate-200 bg-slate-50/70 flex items-center justify-between gap-3 shrink-0"
      >
        <span class="text-[11px] {readonly ? 'text-slate-500' : 'text-amber-700'}">
          {readonly
            ? '只读继承自基础模板；如需修改请点击「查看基础模板」或先脱离继承'
            : '修改已实时写入当前模板草稿，请点击页头「保存」持久化'}
        </span>
        <button type="button" onclick={closeEdit} class="btn btn-primary shrink-0">
          {readonly ? '关闭' : '完成'}
        </button>
      </div>
    {/snippet}
  </Drawer>
{/if}
