<script>
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import ActionMenu from './ActionMenu.svelte';
  import { createStableKeyResolver } from '../data/listUtils.js';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Pencil from 'lucide-svelte/icons/pencil';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import Trash2 from 'lucide-svelte/icons/trash-2';

  let {
    isDerived = false,
    rows = [],
    rules = [],
    keyPrefix = 'rule',
    prependCount = 0,
    appendCount = 0,
    emptyText = '还没有规则',
    actionNoun = '规则',
    allTrafficFallback = false,
    resultArrow = '↳',
    toneClass = {},
    describeRule,
    dragFrom = -1,
    dragOver = -1,
    dragZone = '',
    reducedMotion = false,
    onDragStart = () => {},
    onDragOver = () => {},
    onDrop = () => {},
    onDragEnd = () => {},
    onEdit = () => {},
    onMove = () => {},
    onRemove = () => {},
    onSuppress = () => {},
    onUnsuppress = () => {},
  } = $props();

  let getRuleKey = $derived(createStableKeyResolver(keyPrefix));

  let displayRows = $derived(
    isDerived
      ? rows
      : rules.map((rule, index) => ({
          rowKey: getRuleKey(rule, index),
          zone: 'standalone',
          zoneIndex: index,
          execNumber: index + 1,
          rule,
          suppressed: false,
        })),
  );
</script>

{#if displayRows.length === 0}
  <div class="py-10 text-center text-xs text-slate-500 font-sans">
    {emptyText}
  </div>
{/if}

{#each displayRows as row (row.rowKey)}
  {@const detail = describeRule(row.rule)}
  {@const summary = detail.summary}
  {@const missing = detail.missingRuleTags || []}
  {@const isBaseRow = isDerived && row.zone === 'base'}
  {@const dragZoneArg = isDerived ? row.zone : ''}
  {@const zoneLen = isDerived
    ? row.zone === 'prepend'
      ? prependCount
      : appendCount
    : displayRows.length}
  {@const isDragging = !isBaseRow && dragZone === dragZoneArg && dragFrom === row.zoneIndex}
  {@const isOver =
    !isBaseRow &&
    dragZone === dragZoneArg &&
    dragOver === row.zoneIndex &&
    dragFrom !== -1 &&
    dragFrom !== row.zoneIndex}
  <div
    role="listitem"
    data-rule-zone={isDerived ? row.zone : undefined}
    animate:flip={{ duration: reducedMotion ? 0 : 220, easing: cubicOut }}
    class="group relative flex items-center gap-2 md:gap-3 px-3 py-2.5 transition-colors {isBaseRow
      ? row.suppressed
        ? 'bg-slate-50/80'
        : 'bg-slate-50/40'
      : isDragging
        ? 'opacity-30 bg-slate-50'
        : isOver
          ? 'bg-brand-50/60 ring-1 ring-brand-500/40 z-10'
          : 'bg-white hover:bg-slate-50'}"
    ondragover={(event) => {
      if (!isBaseRow) onDragOver(event, row.zoneIndex, dragZoneArg);
    }}
    ondrop={(event) => {
      if (!isBaseRow) onDrop(event, row.zoneIndex, dragZoneArg);
    }}
  >
    {#if isOver && !isDerived}
      <div class="absolute inset-x-0 -top-px h-0.5 bg-slate-300 z-20 pointer-events-none"></div>
    {/if}

    <div
      class="w-12 md:w-14 flex items-center justify-start md:justify-center gap-1 md:gap-1.5 shrink-0 text-slate-500 font-mono text-xs select-none"
    >
      {#if !isBaseRow}
        <button
          type="button"
          draggable="true"
          title="拖动排序"
          aria-label="拖动排序"
          class="text-slate-400 group-hover:text-slate-700 hover:!text-slate-900 cursor-grab active:cursor-grabbing p-0.5 rounded transition-colors bg-transparent border-0"
          ondragstart={(event) => onDragStart(event, row.zoneIndex, dragZoneArg)}
          ondragend={() => onDragEnd()}
        >
          <GripVertical size={13} aria-hidden="true" />
        </button>
      {/if}
      <span class="tabular-nums font-semibold text-[11px] text-slate-500">
        {row.execNumber != null ? String(row.execNumber).padStart(2, '0') : '—'}
      </span>
    </div>

    {#if isBaseRow}
      <div
        class="flex-1 min-w-0 flex flex-col md:flex-row md:items-center gap-1.5 md:gap-3 py-0.5 {row.suppressed
          ? 'opacity-60'
          : ''}"
      >
        <div class="flex-1 min-w-0">
          <div class="flex flex-wrap items-center gap-1.5 mb-1">
            <span
              class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-slate-100 border-slate-200 text-slate-600"
            >
              继承
            </span>
            {#if row.suppressed}
              <span
                class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-amber-50 border-amber-200 text-amber-700"
              >
                已屏蔽
              </span>
            {/if}
          </div>
          <div
            class="font-mono text-xs text-slate-700 break-words leading-relaxed {row.suppressed
              ? 'line-through'
              : ''}"
          >
            {#if summary.conditionsText}
              <span>{summary.conditionsText}</span>
            {:else if allTrafficFallback && summary.resultText}
              <span class="text-slate-500 italic font-sans text-xs">全部流量 (无过滤特征)</span>
            {:else}
              <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
            {/if}
          </div>
        </div>
        <div class="flex md:w-48 shrink-0 items-center gap-1.5 font-mono text-xs">
          <span class="text-slate-400 shrink-0 select-none" aria-hidden="true">{resultArrow}</span>
          {#if detail.resultLabel}
            <span
              class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border {toneClass[
                detail.toneKey
              ] || toneClass.none}"
            >
              <span class="truncate max-w-[180px] md:max-w-[140px]">{detail.resultLabel}</span>
            </span>
          {:else}
            <span class="text-slate-400 text-xs">未指定</span>
          {/if}
        </div>
      </div>

      <div class="w-32 shrink-0 flex items-center justify-end">
        {#if row.suppressed}
          <button
            type="button"
            onclick={() => onUnsuppress(row.rule)}
            class="btn btn-secondary text-[11px] px-2 py-1"
          >
            <RotateCcw size={12} aria-hidden="true" />
            <span>取消屏蔽</span>
          </button>
        {:else}
          <button
            type="button"
            onclick={() => onSuppress(row.rule)}
            class="btn btn-secondary text-[11px] px-2 py-1"
          >
            <EyeOff size={12} aria-hidden="true" />
            <span>屏蔽此基础规则</span>
          </button>
        {/if}
      </div>
    {:else}
      <button
        type="button"
        class="flex-1 min-w-0 flex flex-col md:flex-row md:items-center gap-1.5 md:gap-3 cursor-pointer border-0 bg-transparent py-0.5 text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-brand-600"
        onclick={() => onEdit(row.zoneIndex, isDerived ? row.zone : null)}
      >
        <div class="flex-1 min-w-0">
          {#if isDerived}
            <div class="flex flex-wrap items-center gap-1.5 mb-1">
              <span
                class="text-[10px] font-medium px-1.5 py-0.5 rounded border {row.zone === 'prepend'
                  ? 'bg-brand-50 border-brand-200 text-brand-700'
                  : 'bg-slate-100 border-slate-300 text-slate-700'}"
              >
                {row.zone === 'prepend' ? '前置' : '后置'}
              </span>
            </div>
          {/if}
          <div
            class="font-mono text-xs text-slate-800 break-words leading-relaxed group-hover:text-brand-600 transition-colors"
          >
            {#if summary.conditionsText}
              <span>{summary.conditionsText}</span>
            {:else if allTrafficFallback && summary.resultText}
              <span class="text-slate-500 italic font-sans text-xs">全部流量 (无过滤特征)</span>
            {:else}
              <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
            {/if}
          </div>
          {#if summary.unknown || missing.length > 0}
            <div class="flex flex-wrap items-center gap-2 mt-1 text-[10px] font-sans">
              {#if summary.unknown}
                <span class="text-slate-500 bg-white border border-slate-200 px-1.5 py-0.5 rounded">
                  另含未识别字段
                </span>
              {/if}
              {#if missing.length > 0}
                <span
                  class="text-amber-700 bg-amber-50 border border-amber-200 px-1.5 py-0.5 rounded"
                >
                  未定义规则集：{missing.join('、')}
                </span>
              {/if}
            </div>
          {/if}
        </div>

        <div class="flex md:w-48 shrink-0 items-center gap-1.5 font-mono text-xs">
          <span class="text-slate-400 shrink-0 select-none" aria-hidden="true">{resultArrow}</span>
          {#if detail.resultLabel}
            <span
              class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border {toneClass[
                detail.toneKey
              ] || toneClass.none}"
            >
              <span class="truncate max-w-[180px] md:max-w-[140px]">{detail.resultLabel}</span>
            </span>
          {:else}
            <span class="text-slate-400 text-xs">未指定</span>
          {/if}
        </div>
      </button>

      <div class="{isDerived ? 'w-32' : 'w-10'} shrink-0 flex items-center justify-end">
        <ActionMenu
          ariaLabel={isDerived
            ? `操作第 ${row.zoneIndex + 1} 条${row.zone === 'prepend' ? '前置' : '追加'}${actionNoun}`
            : `操作第 ${row.zoneIndex + 1} 条${actionNoun}`}
          items={[
            {
              label: '编辑规则',
              icon: Pencil,
              onclick: () => onEdit(row.zoneIndex, isDerived ? row.zone : null),
            },
            {
              label: '上移',
              icon: ArrowUp,
              disabled: row.zoneIndex === 0,
              dividerBefore: true,
              onclick: () => onMove(row.zoneIndex, -1, isDerived ? row.zone : null),
            },
            {
              label: '下移',
              icon: ArrowDown,
              disabled: row.zoneIndex === zoneLen - 1,
              onclick: () => onMove(row.zoneIndex, 1, isDerived ? row.zone : null),
            },
            {
              label: '删除规则',
              icon: Trash2,
              danger: true,
              dividerBefore: true,
              onclick: () => onRemove(row.zoneIndex, isDerived ? row.zone : null),
            },
          ]}
        />
      </div>
    {/if}
  </div>
{/each}
