<script>
  import { tick } from 'svelte';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { createListKeyTracker, prefersReducedMotion } from '../data/listUtils.js';
  import MultiSelect from '../components/MultiSelect.svelte';
  import TagRenameInput from '../components/TagRenameInput.svelte';
  import ActionMenu from '../components/ActionMenu.svelte';
  import Drawer from '../components/Drawer.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Lock from 'lucide-svelte/icons/lock';
  import MousePointerClick from 'lucide-svelte/icons/mouse-pointer-click';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import Shield from 'lucide-svelte/icons/shield';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Zap from 'lucide-svelte/icons/zap';

  let {
    directOutbounds = [],
    userPolicyGroups = [],
    policyCandidateOptions = [],
    collidingTags = [],
    readonly = false,
    onAdd = () => {},
    onMove = () => {},
    onRemove = () => {},
    onRemoveDirect = null,
    onOutboundsChange = () => {},
    onUpdateField = () => {},
    validateTag = null,
    onRenameTag = null,
  } = $props();

  const directKeyTracker = createListKeyTracker('direct_outbound');
  const policyGroupKeyTracker = createListKeyTracker('policy_group');
  const reducedMotion = prefersReducedMotion();

  let directList = $derived(Array.isArray(directOutbounds) ? directOutbounds : []);
  let directKeys = $derived(directKeyTracker.sync(directList));
  let directTagSet = $derived(new Set(directList.map((item) => item?.tag).filter(Boolean)));
  let userPolicyKeys = $derived(policyGroupKeyTracker.sync(userPolicyGroups));

  let dragFrom = $state(-1);
  let dragOver = $state(-1);
  let editingKey = $state(null);

  let editingEntry = $derived.by(() => {
    if (!editingKey) return null;
    const idx = userPolicyKeys.indexOf(editingKey);
    if (idx === -1 || !userPolicyGroups[idx]) return null;
    return { pg: userPolicyGroups[idx], idx };
  });

  function patchGroup(pg, patch) {
    if (readonly) return;
    onUpdateField(pg, patch);
  }

  function openEdit(key) {
    editingKey = key;
  }

  function closeEdit() {
    editingKey = null;
  }

  async function handleAdd() {
    if (readonly) return;
    const prevLen = userPolicyGroups.length;
    onAdd();
    await tick();
    if (userPolicyGroups.length > prevLen) {
      editingKey = userPolicyKeys[userPolicyGroups.length - 1] ?? null;
    }
  }

  function onDragStart(event, index) {
    if (readonly) return;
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
    if (readonly || dragFrom === -1) return;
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
    if (readonly || from < 0 || from === index) return;
    handleMove(from, index);
  }

  function onDragEnd() {
    dragFrom = -1;
    dragOver = -1;
  }

  function handleMove(fromIndex, toIndex) {
    if (readonly) return;
    policyGroupKeyTracker.noteMove(fromIndex, toIndex);
    onMove(fromIndex, toIndex);
  }

  function handleRemove(pg, idx) {
    if (readonly) return;
    const removedKey = userPolicyKeys[idx];
    policyGroupKeyTracker.noteRemove(idx);
    if (editingKey === removedKey) {
      editingKey = null;
    }
    onRemove(pg);
  }

  function handleRemoveDirect(dItem, dIdx) {
    if (readonly || !onRemoveDirect) return;
    directKeyTracker.noteRemove(dIdx);
    onRemoveDirect(dItem);
  }
</script>

<div class="space-y-4">
  <!-- Section 1: System Built-in Base Outbounds -->
  <div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
    <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-1.5">
      <div class="flex items-center gap-1.5 text-sm text-slate-800 font-semibold">
        <Shield size={15} class="text-slate-500" aria-hidden="true" />
        <span>系统内置基础出站 (Base Outbounds)</span>
        {#if readonly}
          <span
            class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-slate-100 border-slate-200 text-slate-600"
          >
            继承
          </span>
        {/if}
      </div>
      <span class="text-xs text-slate-500"
        >至少保留 1 条 direct 基础出站；支持修改标签以对接路由规则</span
      >
    </div>

    {#if directList.length === 0}
      <div class="rounded-md border border-rose-200 bg-rose-50 px-3.5 py-2.5 text-xs text-rose-700">
        模板必须至少包含一条 <code>type: "direct"</code> 的基础出站策略。
      </div>
    {:else}
      <div class="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
        {#each directList as dItem, dIdx (directKeys[dIdx])}
          <div
            class="flex flex-wrap items-center gap-2.5 bg-slate-50 border border-slate-200 rounded-lg p-3"
          >
            <span
              class="px-2 py-0.5 rounded text-[11px] font-mono font-semibold bg-emerald-50 border border-emerald-200 text-emerald-700 shrink-0"
            >
              direct
            </span>
            <div class="flex items-start gap-1.5 flex-1 min-w-0">
              <label for="direct-outbound-tag-{dIdx}" class="text-slate-500 text-xs shrink-0 pt-1"
                >标签:</label
              >
              <TagRenameInput
                id="direct-outbound-tag-{dIdx}"
                name="directOutboundTag-{dIdx}"
                value={dItem.tag ?? ''}
                ariaLabel="直连出站标签"
                placeholder="直连…"
                title="编辑直连出站标签"
                inputClass="field w-full px-2.5 py-1 text-xs font-mono font-medium"
                disabled={readonly}
                hasExternalCollision={collidingTags.includes(dItem.tag)}
                validate={validateTag ? (nextTag) => validateTag(dItem, nextTag) : null}
                onCommit={(nextTag) =>
                  onRenameTag
                    ? onRenameTag(dItem, nextTag)
                    : (patchGroup(dItem, { tag: nextTag }), { ok: true })}
              />
            </div>
            {#if !readonly && directList.length > 1 && onRemoveDirect}
              <button
                type="button"
                onclick={() => handleRemoveDirect(dItem, dIdx)}
                class="btn btn-secondary btn-danger"
                title="删除多余直连出站"
              >
                <Trash2 size={12} aria-hidden="true" />
                <span>删除</span>
              </button>
            {:else}
              <div
                class="flex items-center gap-1 text-[11px] text-slate-500 shrink-0 font-mono"
                title="系统必须至少保留一条直连出站，不可删除"
              >
                <Lock size={12} class="text-slate-400" aria-hidden="true" />
                <span>保底直连</span>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Section 2: Policy Groups List (Unified Single-Row Summary + Right Drawer) -->
  <div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3.5">
    <!-- Title & Action -->
    <div class="flex items-center justify-between border-b border-slate-200 pb-3 gap-3">
      <div>
        <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5">
          <SlidersHorizontal size={15} class="text-slate-500" aria-hidden="true" />
          <span>出站策略组 (Policy Groups)</span>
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
            ? '只读继承自基础模板，可点击任意行在右侧抽屉中查看候选出站与参数'
            : '支持 selector 与 urltest 类型，点击任意行在右侧抽屉中编辑候选出站与参数'}</span
        >
      </div>
      <button
        type="button"
        disabled={readonly}
        onclick={handleAdd}
        class="btn btn-primary shrink-0"
      >
        <Plus size={13} aria-hidden="true" />
        <span>添加出站策略组</span>
      </button>
    </div>

    {#if userPolicyGroups.length === 0}
      <EmptyState
        compact
        icon={SlidersHorizontal}
        title="还没有出站策略组"
        description="创建 selector（手动选择）或 urltest（自动测速）策略组，将多个节点分组聚合供路由规则使用。"
        actionLabel={readonly ? '' : '添加出站策略组'}
        onAction={handleAdd}
      />
    {:else}
      <div class="border border-slate-200 rounded-lg overflow-hidden bg-slate-50">
        <!-- Header -->
        <div
          class="hidden md:flex items-center gap-3 px-3 py-2 bg-slate-50 border-b border-slate-200 text-[11px] font-mono text-slate-500 select-none"
        >
          <span class="w-14 text-center shrink-0">序号</span>
          <span class="w-48 shrink-0 font-sans">策略组与类型</span>
          <span class="flex-1 min-w-0 font-sans">候选出站</span>
          <span class="w-44 shrink-0 font-sans">默认 / 参数</span>
          <span class="w-10 text-right shrink-0 font-sans">操作</span>
        </div>

        <!-- Rows List -->
        <div class="divide-y divide-slate-200" role="list">
          {#each userPolicyGroups as pg, pgIdx (userPolicyKeys[pgIdx])}
            {@const key = userPolicyKeys[pgIdx]}
            {@const hasCollision = collidingTags.includes(pg.tag)}
            {@const candidates = Array.isArray(pg.outbounds) ? pg.outbounds : []}
            {@const hasNoCandidates = candidates.length === 0}
            {@const visibleCandidates = candidates.slice(0, 4)}
            {@const extraCount = Math.max(0, candidates.length - visibleCandidates.length)}
            {@const isDragging = dragFrom === pgIdx}
            {@const isOver = dragOver === pgIdx && dragFrom !== -1 && dragFrom !== pgIdx}
            <div
              role="listitem"
              animate:flip={{ duration: reducedMotion ? 0 : 220, easing: cubicOut }}
              ondragover={(event) => onDragOver(event, pgIdx)}
              ondrop={(event) => onDrop(event, pgIdx)}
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
                  draggable={!readonly}
                  disabled={readonly}
                  title={readonly ? '只读继承分区暂不支持调整顺序' : '拖动排序'}
                  aria-label="拖动排序"
                  class="p-0.5 rounded transition-colors bg-transparent border-0 {readonly
                    ? 'text-slate-300 cursor-not-allowed'
                    : 'text-slate-400 group-hover:text-slate-700 hover:!text-slate-900 cursor-grab active:cursor-grabbing'}"
                  ondragstart={(event) => onDragStart(event, pgIdx)}
                  ondragend={onDragEnd}
                >
                  <GripVertical size={13} aria-hidden="true" />
                </button>
                <span class="tabular-nums font-semibold text-[11px] text-slate-500"
                  >{String(pgIdx + 1).padStart(2, '0')}</span
                >
              </div>

              <!-- Col 2, 3, 4: Seamless Clickable Row Body -->
              <button
                type="button"
                onclick={() => openEdit(key)}
                class="flex-1 min-w-0 flex flex-col md:flex-row md:items-center gap-1.5 md:gap-3 cursor-pointer border-0 bg-transparent py-0.5 text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-brand-600"
              >
                <!-- Col 2: Tag & Type -->
                <div class="md:w-48 shrink-0 flex items-center gap-2 min-w-0">
                  <span
                    class="inline-flex items-center gap-1 px-1.5 py-0.5 rounded text-[11px] font-mono font-medium shrink-0 bg-slate-100 text-slate-700 border border-slate-200"
                  >
                    {#if pg.type === 'urltest'}
                      <Zap size={10} class="text-slate-600" aria-hidden="true" />
                      <span>测速</span>
                    {:else}
                      <MousePointerClick size={10} class="text-slate-600" aria-hidden="true" />
                      <span>手动</span>
                    {/if}
                  </span>
                  <span
                    class="font-mono text-xs font-semibold text-slate-900 group-hover:text-brand-600 transition-colors truncate"
                    title={pg.tag || '未命名策略组'}
                  >
                    {pg.tag || '未命名策略组'}
                  </span>
                  {#if hasCollision}
                    <span
                      class="px-1.5 py-0.5 rounded text-[10px] font-sans bg-rose-50 text-rose-700 border border-rose-200 shrink-0"
                      title="标签与已有策略/分组/端点冲突"
                    >
                      冲突
                    </span>
                  {/if}
                </div>

                <!-- Col 3: Candidate Outbounds Summary -->
                <div
                  class="flex-1 min-w-0 flex flex-wrap items-center gap-1.5"
                  title={candidates.length > 0 ? candidates.join('、') : ''}
                >
                  {#if hasNoCandidates}
                    <span
                      class="inline-flex items-center px-2 py-0.5 rounded text-[11px] font-sans bg-amber-50 text-amber-700 border border-amber-200"
                    >
                      未选择候选目标
                    </span>
                  {:else}
                    {#each visibleCandidates as cand}
                      <span
                        class="inline-flex items-center px-2 py-0.5 rounded text-[11px] font-mono border max-w-[130px] truncate {directTagSet.has(
                          cand,
                        )
                          ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
                          : 'bg-slate-50 text-slate-700 border-slate-200'}"
                      >
                        {cand}
                      </span>
                    {/each}
                    {#if extraCount > 0}
                      <span
                        class="inline-flex items-center px-1.5 py-0.5 rounded text-[11px] font-mono tabular-nums bg-slate-100 text-slate-600 border border-slate-200"
                      >
                        +{extraCount}
                      </span>
                    {/if}
                  {/if}
                </div>

                <!-- Col 4: Default / Params Summary -->
                <div class="md:w-44 shrink-0 flex flex-wrap items-center gap-1.5 text-xs">
                  {#if pg.type === 'urltest'}
                    <span class="font-mono text-[11px] text-slate-600 tabular-nums">
                      {pg.interval || '3m'} · {pg.tolerance ?? '50'}ms
                    </span>
                  {:else}
                    <span class="text-[11px] text-slate-500 font-sans">默认</span>
                    <span
                      class="font-mono text-[11px] text-slate-800 truncate max-w-[110px]"
                      title={pg.default || candidates[0] || '未指定'}
                    >
                      {pg.default || candidates[0] || '—'}
                    </span>
                  {/if}
                  {#if pg.interrupt_exist_connections}
                    <span
                      class="px-1.5 py-0.5 rounded text-[10px] font-sans bg-slate-100 text-slate-600 border border-slate-200 shrink-0"
                    >
                      断旧连
                    </span>
                  {/if}
                </div>
              </button>

              <!-- Col 5: Actions Menu -->
              <div class="w-10 flex items-center justify-end shrink-0">
                <ActionMenu
                  ariaLabel="操作策略组 {pg.tag || pgIdx + 1}"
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
                          label: '编辑策略组',
                          icon: Pencil,
                          onclick: () => openEdit(key),
                        },
                        {
                          label: '上移',
                          icon: ArrowUp,
                          disabled: pgIdx === 0,
                          onclick: () => handleMove(pgIdx, pgIdx - 1),
                        },
                        {
                          label: '下移',
                          icon: ArrowDown,
                          disabled: pgIdx === userPolicyGroups.length - 1,
                          onclick: () => handleMove(pgIdx, pgIdx + 1),
                        },
                        {
                          label: '删除策略组',
                          icon: Trash2,
                          danger: true,
                          dividerBefore: true,
                          onclick: () => handleRemove(pg, pgIdx),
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
</div>

<!-- Right Drawer Editor -->
{#if editingEntry}
  {@const pg = editingEntry.pg}
  {@const pgIdx = editingEntry.idx}
  {@const hasCollision = collidingTags.includes(pg.tag)}
  {@const hasNoCandidates = !(pg.outbounds && pg.outbounds.length > 0)}
  <Drawer
    title="{readonly ? '查看' : '编辑'}策略组 {String(pgIdx + 1).padStart(2, '0')} · {pg.tag ||
      '未命名'}"
    widthClass="w-full sm:w-[32rem] sm:max-w-[calc(100vw-1rem)]"
    onclose={closeEdit}
  >
    <!-- Section 1: Basic Info -->
    <div class="space-y-3">
      <div class="text-xs font-semibold text-slate-800">基本信息</div>
      <div class="grid grid-cols-1 sm:grid-cols-12 gap-3">
        <div class="sm:col-span-7 space-y-1">
          <label class="block text-xs font-medium text-slate-500" for="drawer-pg-tag">
            策略组标签
          </label>
          <TagRenameInput
            id="drawer-pg-tag"
            name="policyGroupTag-{pgIdx}"
            value={pg.tag ?? ''}
            ariaLabel="策略组标签"
            placeholder="策略组标签…"
            inputClass="field w-full px-2.5 py-1.5 text-xs font-semibold font-mono"
            disabled={readonly}
            hasExternalCollision={hasCollision}
            validate={validateTag ? (nextTag) => validateTag(pg, nextTag) : null}
            onCommit={(nextTag) =>
              onRenameTag
                ? onRenameTag(pg, nextTag)
                : (patchGroup(pg, { tag: nextTag }), { ok: true })}
          />
          {#if hasCollision}
            <p class="text-[11px] text-rose-700">标签与已有策略/分组/端点冲突</p>
          {/if}
        </div>

        <div class="sm:col-span-5 space-y-1">
          <label class="block text-xs font-medium text-slate-500" for="drawer-pg-type">
            策略类型
          </label>
          <select
            id="drawer-pg-type"
            name="policyGroupType-{pgIdx}"
            disabled={readonly}
            value={pg.type || 'selector'}
            onchange={(e) => patchGroup(pg, { type: e.currentTarget.value })}
            aria-label="策略组类型"
            class="field w-full px-2.5 py-1.5 text-xs font-mono disabled:opacity-60 disabled:cursor-not-allowed"
          >
            <option value="selector">selector（手动选择）</option>
            <option value="urltest">urltest（自动测速）</option>
          </select>
        </div>
      </div>
    </div>

    <!-- Section 2: Candidate Outbounds -->
    <div class="space-y-2">
      <div class="flex items-center justify-between">
        <div class="text-xs font-semibold text-slate-800">候选出站</div>
        <span class="text-[11px] font-mono tabular-nums text-slate-500">
          已选 {(pg.outbounds || []).length} 项
        </span>
      </div>
      <MultiSelect
        options={policyCandidateOptions}
        selected={pg.outbounds || []}
        disabled={readonly}
        placeholder="选择包含的节点分组或出站…"
        ariaLabel="{pg.tag || '策略组'} 候选出站"
        onChange={(nextSelected) => {
          if (!readonly) onOutboundsChange(pg, nextSelected);
        }}
      />
      {#if hasNoCandidates}
        <p class="text-[11px] text-amber-700">至少需要选择 1 个候选目标</p>
      {/if}
    </div>

    <!-- Section 3: Strategy Parameters -->
    <div class="rounded-lg border border-slate-200 bg-slate-50/70 p-3.5 space-y-3">
      <div class="text-xs font-semibold text-slate-800">策略参数</div>

      {#if pg.type === 'urltest'}
        <div class="space-y-2.5">
          <label class="block">
            <span class="mb-1 block text-xs font-medium text-slate-500">测速 URL</span>
            <input
              type="url"
              name="policyGroupUrl-{pgIdx}"
              autocomplete="off"
              spellcheck="false"
              disabled={readonly}
              value={pg.url ?? ''}
              oninput={(e) => patchGroup(pg, { url: e.currentTarget.value })}
              aria-label="测速 URL"
              placeholder="https://www.gstatic.com/generate_204（可选）…"
              class="field w-full px-2.5 py-1.5 text-xs font-mono"
            />
          </label>
          <div class="grid grid-cols-2 gap-2.5">
            <label class="block">
              <span class="mb-1 block text-xs font-medium text-slate-500">测速间隔</span>
              <input
                type="text"
                name="policyGroupInterval-{pgIdx}"
                autocomplete="off"
                spellcheck="false"
                disabled={readonly}
                value={pg.interval ?? ''}
                oninput={(e) => patchGroup(pg, { interval: e.currentTarget.value })}
                aria-label="测速间隔"
                placeholder="3m…"
                class="field w-full px-2.5 py-1.5 text-xs font-mono"
              />
            </label>
            <label class="block">
              <span class="mb-1 block text-xs font-medium text-slate-500">测速容差 (ms)</span>
              <input
                type="number"
                name="policyGroupTolerance-{pgIdx}"
                inputmode="numeric"
                autocomplete="off"
                disabled={readonly}
                value={pg.tolerance ?? ''}
                oninput={(e) => patchGroup(pg, { tolerance: e.currentTarget.value })}
                aria-label="测速容差"
                placeholder="50…"
                class="field w-full px-2.5 py-1.5 text-xs font-mono tabular-nums"
              />
            </label>
          </div>
        </div>
      {:else}
        <label class="block">
          <span class="mb-1 block text-xs font-medium text-slate-500">默认选中出站</span>
          <select
            name="policyGroupDefault-{pgIdx}"
            disabled={readonly}
            value={pg.default ?? ''}
            onchange={(e) => patchGroup(pg, { default: e.currentTarget.value })}
            aria-label="默认选中出站"
            class="field w-full px-2.5 py-1.5 text-xs font-mono disabled:opacity-60 disabled:cursor-not-allowed"
          >
            <option value="">(首项: {pg.outbounds?.[0] || '空'})</option>
            {#each pg.outbounds || [] as cand}
              <option value={cand}>{cand}</option>
            {/each}
          </select>
        </label>
      {/if}

      <label class="inline-flex items-center gap-2 text-xs text-slate-700 cursor-pointer pt-1">
        <input
          type="checkbox"
          name="policyGroupInterrupt-{pgIdx}"
          disabled={readonly}
          checked={Boolean(pg.interrupt_exist_connections)}
          onchange={(e) => patchGroup(pg, { interrupt_exist_connections: e.currentTarget.checked })}
          class="rounded border-slate-300 bg-white accent-brand-600"
        />
        <span>切换时中断已有连接 (interrupt_exist_connections)</span>
      </label>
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
