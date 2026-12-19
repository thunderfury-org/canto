<script>
  import {
    REJECT_METHODS,
    RESULT_MODES,
    addCondition,
    appendRule,
    applyDraft,
    createDraft,
    createNewDraft,
    createNewLogicalRouteDraft,
    draftError,
    draftWarning,
    findUndefinedRuleTags,
    matchFieldsFor,
    moveRule,
    outboundOptions,
    readDomainResolver,
    removeCondition,
    removeRule,
    reorderRule,
    replaceRule,
    resultTone,
    selectResultMode,
    summarizeRouteRule,
    withAutoDetect,
    withDomainResolver,
    withFinal,
    withRules,
  } from '../data/routeRules.js';
  import {
    addOverlayRule,
    beginRouteScalarOverride,
    buildDerivedRuleRows,
    clearRouteScalarOverride,
    clearStaleSuppressions,
    findStaleSuppressions,
    isRouteScalarOverridden,
    moveOverlayRule,
    readRouteOverlay,
    removeOverlayRule,
    reorderOverlayRule,
    replaceOverlayRule,
    resolveEffectiveRoute,
    setRouteScalarOverride,
    suppressBaseRule,
    unsuppressBaseRule,
  } from '../data/templateOverlay.js';
  import { STRATEGIES } from '../data/dns.js';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { createStableKeyResolver, prefersReducedMotion } from '../data/listUtils.js';
  import RuleConditionsEditor from '../components/RuleConditionsEditor.svelte';
  import { store } from '../data/store.svelte.js';
  import Drawer from '../components/Drawer.svelte';
  import ActionMenu from '../components/ActionMenu.svelte';
  import Layers from 'lucide-svelte/icons/layers';
  import Globe from 'lucide-svelte/icons/globe';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Pencil from 'lucide-svelte/icons/pencil';
  import GitBranchPlus from 'lucide-svelte/icons/git-branch-plus';
  import Undo2 from 'lucide-svelte/icons/undo-2';
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';

  let {
    route = null,
    isDerived = false,
    baseContent = null,
    overlay = null,
    policyTags = [],
    nodeGroupTags = [],
    endpointTags = [],
    ruleTags = [],
    dnsServerTags = [],
    onCommit = () => {},
    onCommitOverlay = () => {},
  } = $props();

  let drawer = $state(null);
  let dragFrom = $state(-1);
  let dragOver = $state(-1);
  let dragZone = $state('');
  let initialDraftJson = $state('');

  const TONE_CLASS = {
    direct: 'text-emerald-700 font-medium bg-emerald-50 border-emerald-200',
    outbound: 'text-slate-800 font-medium bg-slate-100 border-slate-300',
    reject: 'text-rose-700 font-medium bg-rose-50 border-rose-200',
    action: 'text-amber-700 font-medium bg-amber-50 border-amber-200',
    missing: 'text-rose-700 bg-rose-50 border-rose-200',
    other: 'text-slate-700 bg-white border-slate-200',
    none: 'text-slate-500 bg-white border-slate-200',
  };

  const routeMatchFields = matchFieldsFor('route');
  const getRuleKey = createStableKeyResolver('route_rule');
  const reducedMotion = prefersReducedMotion();

  let routeOverlay = $derived(readRouteOverlay(overlay));
  let prependRules = $derived(routeOverlay.rules.prepend);
  let appendRules = $derived(routeOverlay.rules.append);
  let staleSuppressions = $derived(
    isDerived ? findStaleSuppressions(overlay, 'route', baseContent) : [],
  );
  let resolverOverridden = $derived(
    isDerived && isRouteScalarOverridden(overlay, 'default_domain_resolver'),
  );
  let autoDetectOverridden = $derived(
    isDerived && isRouteScalarOverridden(overlay, 'auto_detect_interface'),
  );
  let finalOverridden = $derived(isDerived && isRouteScalarOverridden(overlay, 'final'));

  let effectiveRoute = $derived(
    isDerived ? resolveEffectiveRoute(overlay, baseContent, route) : route,
  );

  let rules = $derived(Array.isArray(route?.rules) ? route.rules : []);
  let resolver = $derived(readDomainResolver(effectiveRoute));

  let derivedRows = $derived(isDerived ? buildDerivedRuleRows(overlay, baseContent, 'route') : []);

  let drawerTitle = $derived.by(() => {
    if (!drawer) return '';
    if (isDerived && drawer.zone) {
      const zoneLabel = drawer.zone === 'prepend' ? '前置' : '追加';
      if (drawer.mode === 'create') {
        return drawer.draft.logical ? `新建${zoneLabel}逻辑规则` : `新建${zoneLabel}分流规则`;
      }
      return `编辑${zoneLabel}规则 ${String(drawer.index + 1).padStart(2, '0')}`;
    }
    if (drawer.draft.logical) return '逻辑规则';
    if (drawer.mode === 'create') return '新建分流规则';
    return `编辑规则 ${String(drawer.index + 1).padStart(2, '0')}`;
  });
  let drawerProblem = $derived(drawer ? draftError(drawer.draft) : '');
  let drawerHint = $derived(drawer && !drawerProblem ? draftWarning(drawer.draft) : '');

  function cloneData(value) {
    return $state.snapshot(value);
  }

  function baseRoute() {
    if (!route || typeof route !== 'object') return {};
    return cloneData(route);
  }

  function optionsFor(current) {
    return outboundOptions({
      policyTags,
      nodeGroupTags,
      endpointTags,
      current,
    });
  }

  function openEdit(index, zone = null) {
    const source =
      isDerived && zone ? (zone === 'prepend' ? prependRules : appendRules)[index] : rules[index];
    drawer = {
      mode: 'edit',
      index,
      zone,
      draft: createDraft(source ? cloneData(source) : {}),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openCreate(zone = null) {
    const preferred =
      effectiveRoute && typeof effectiveRoute.final === 'string' ? effectiveRoute.final : '';
    drawer = {
      mode: 'create',
      index: -1,
      zone,
      draft: createNewDraft(preferred),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openLogicalCreate(zone = null) {
    const preferred =
      effectiveRoute && typeof effectiveRoute.final === 'string' ? effectiveRoute.final : '';
    drawer = {
      mode: 'create',
      index: -1,
      zone,
      draft: createNewLogicalRouteDraft(preferred),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function switchCreateRuleKind(logical) {
    if (!drawer || drawer.mode !== 'create') return;
    const preferred =
      effectiveRoute && typeof effectiveRoute.final === 'string' ? effectiveRoute.final : '';
    drawer.draft = logical ? createNewLogicalRouteDraft(preferred) : createNewDraft(preferred);
  }

  function forceCancelDrawer() {
    drawer = null;
  }

  function cancelDrawer() {
    forceCancelDrawer();
  }

  function finishDrawer() {
    if (!drawer) return;
    const plain = cloneData(drawer.draft);
    if (draftError(plain)) return;
    let rule;
    try {
      rule = applyDraft(plain);
    } catch {
      return;
    }
    if (isDerived && drawer.zone) {
      const nextOverlay =
        drawer.mode === 'create'
          ? addOverlayRule(overlay, 'route', drawer.zone, rule)
          : replaceOverlayRule(overlay, 'route', drawer.zone, drawer.index, rule);
      drawer = null;
      onCommitOverlay(nextOverlay);
      return;
    }
    const current = baseRoute();
    const existing = Array.isArray(current.rules) ? current.rules : [];
    const nextRules =
      drawer.mode === 'create'
        ? appendRule(existing, rule)
        : replaceRule(existing, drawer.index, rule);
    drawer = null;
    onCommit(withRules(current, nextRules));
  }

  function commitRules(nextRules) {
    onCommit(withRules(baseRoute(), nextRules));
  }

  function commitResolverPatch(patch) {
    if (isDerived) {
      const current =
        effectiveRoute && typeof effectiveRoute === 'object' ? cloneData(effectiveRoute) : {};
      const nextRoute = withDomainResolver(current, patch);
      onCommitOverlay(
        setRouteScalarOverride(
          overlay,
          'default_domain_resolver',
          nextRoute.default_domain_resolver ?? null,
        ),
      );
      return;
    }
    onCommit(withDomainResolver(baseRoute(), patch));
  }

  function commitAutoDetect(enabled) {
    if (isDerived) {
      onCommitOverlay(setRouteScalarOverride(overlay, 'auto_detect_interface', Boolean(enabled)));
      return;
    }
    onCommit(withAutoDetect(baseRoute(), enabled));
  }

  function commitFinal(finalValue) {
    if (isDerived) {
      onCommitOverlay(setRouteScalarOverride(overlay, 'final', finalValue || null));
      return;
    }
    onCommit(withFinal(baseRoute(), finalValue));
  }

  function move(index, direction, zone = null) {
    if (isDerived && zone) {
      onCommitOverlay(moveOverlayRule(overlay, 'route', zone, index, direction));
      return;
    }
    commitRules(moveRule([...rules], index, direction));
  }

  async function removeAt(index, zone = null) {
    const label =
      isDerived && zone ? (zone === 'prepend' ? '前置分流规则' : '追加分流规则') : '路由分流规则';
    const ok = await store.confirm({
      title: `删除${label}`,
      message: `确定删除第 ${index + 1} 条${label}吗？`,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    if (isDerived && zone) {
      onCommitOverlay(removeOverlayRule(overlay, 'route', zone, index));
    } else {
      commitRules(removeRule([...rules], index));
    }
    if (drawer?.mode === 'edit') forceCancelDrawer();
  }

  function onDragStart(event, index, zone = '') {
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', String(index));

    const row = event.currentTarget.closest('[role="listitem"]');
    if (row && event.dataTransfer.setDragImage) {
      event.dataTransfer.setDragImage(row, 24, Math.round(row.offsetHeight / 2) || 20);
    }

    setTimeout(() => {
      dragFrom = index;
      dragZone = zone;
    }, 0);
  }

  function onDragOver(event, index, zone = '') {
    if (isDerived && dragZone !== zone) return;
    event.preventDefault();
    if (event.dataTransfer) {
      event.dataTransfer.dropEffect = 'move';
    }
    dragOver = index;
  }

  function onDrop(event, index, zone = '') {
    if (isDerived && dragZone !== zone) return;
    event.preventDefault();
    const from = dragFrom;
    dragFrom = -1;
    dragOver = -1;
    dragZone = '';
    if (from < 0 || from === index) return;
    if (isDerived && zone) {
      onCommitOverlay(reorderOverlayRule(overlay, 'route', zone, from, index));
      return;
    }
    commitRules(reorderRule([...rules], from, index));
  }

  function onDragEnd() {
    dragFrom = -1;
    dragOver = -1;
    dragZone = '';
  }

  function chooseResult(mode) {
    drawer.draft = selectResultMode(cloneData(drawer.draft), mode);
  }

  function onAddCondition(field) {
    if (!field) return;
    drawer.draft = addCondition(cloneData(drawer.draft), field);
  }

  function onRemoveCondition(field) {
    drawer.draft = removeCondition(cloneData(drawer.draft), field);
  }

  function missingTags(rule) {
    return findUndefinedRuleTags(rule, ruleTags);
  }
</script>

{#snippet scalarStatusBadge(overridden)}
  <span
    class="font-sans text-[10px] font-medium px-1.5 py-0.5 rounded border {overridden
      ? 'bg-brand-50 border-brand-200 text-brand-700'
      : 'bg-slate-100 border-slate-200 text-slate-600'}"
  >
    {overridden ? '本端覆写' : '继承'}
  </span>
{/snippet}

{#snippet scalarToggleButton(scalarKey, overridden)}
  {#if overridden}
    <button
      type="button"
      onclick={() => onCommitOverlay(clearRouteScalarOverride(overlay, scalarKey))}
      class="btn btn-secondary text-[11px] px-2 py-0.5"
    >
      <Undo2 size={11} aria-hidden="true" />
      <span>恢复继承</span>
    </button>
  {:else}
    <button
      type="button"
      onclick={() => onCommitOverlay(beginRouteScalarOverride(overlay, baseContent, scalarKey))}
      class="btn btn-secondary text-[11px] px-2 py-0.5"
    >
      <GitBranchPlus size={11} aria-hidden="true" />
      <span>覆写</span>
    </button>
  {/if}
{/snippet}

<div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3.5">
  <!-- Title & Action -->
  <div class="flex items-center justify-between border-b border-slate-200 pb-3 gap-3">
    <div>
      <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5">
        <Layers size={15} class="text-slate-500" aria-hidden="true" />
        <span>分流路由规则 (Route Rules)</span>
      </h3>
      <span class="text-xs text-slate-500"
        >从上到下逐条评估流量条件，首条匹配即按对应出站动作流转</span
      >
    </div>
    <div class="flex flex-wrap items-center gap-2 shrink-0">
      {#if isDerived}
        <button type="button" onclick={() => openCreate('prepend')} class="btn btn-secondary">
          <Plus size={13} aria-hidden="true" />
          <span>前置规则</span>
        </button>
        <button type="button" onclick={() => openCreate('append')} class="btn btn-secondary">
          <Plus size={13} aria-hidden="true" />
          <span>追加规则</span>
        </button>
      {:else}
        <button type="button" onclick={() => openLogicalCreate(null)} class="btn btn-secondary">
          <Plus size={13} aria-hidden="true" />
          <span>新建逻辑规则</span>
        </button>
        <button type="button" onclick={() => openCreate(null)} class="btn btn-secondary">
          <Plus size={13} aria-hidden="true" />
          <span>添加分流规则</span>
        </button>
      {/if}
    </div>
  </div>

  {#if isDerived && staleSuppressions.length > 0}
    <div
      aria-live="polite"
      class="rounded-lg border border-amber-200 bg-amber-50 p-3 flex flex-col sm:flex-row sm:items-start justify-between gap-2.5 text-xs text-amber-800"
    >
      <div class="space-y-1 min-w-0">
        <div class="font-semibold flex items-center gap-1.5">
          <AlertTriangle size={14} class="shrink-0" aria-hidden="true" />
          <span>失效屏蔽项：基础模板已修改或移除以下 {staleSuppressions.length} 条规则</span>
        </div>
        <ul class="list-disc pl-5 space-y-0.5 font-mono text-[11px] text-amber-800">
          {#each staleSuppressions as staleRule}
            {@const staleSummary = summarizeRouteRule(staleRule)}
            <li>
              {staleSummary.conditionsText || '全部流量'} → {staleSummary.resultText || '默认'}
            </li>
          {/each}
        </ul>
      </div>
      <button
        type="button"
        onclick={() => onCommitOverlay(clearStaleSuppressions(overlay, 'route', baseContent))}
        class="btn btn-secondary shrink-0"
      >
        <Trash2 size={12} aria-hidden="true" />
        <span>一键清理失效屏蔽项</span>
      </button>
    </div>
  {/if}

  <!-- Global Route Context Bar -->
  <div
    class="bg-slate-50 border border-slate-200 rounded-lg px-3.5 py-2.5 flex flex-wrap items-center justify-between gap-3 text-xs"
  >
    <div class="flex flex-wrap items-center gap-x-4 gap-y-2 text-slate-500">
      <div class="flex items-center gap-1.5">
        <span class="text-slate-500 font-medium flex items-center gap-1.5 text-xs">
          <Globe size={13} class="text-slate-500" aria-hidden="true" />
          <span>全局解析环境:</span>
        </span>
        {#if isDerived}
          {@render scalarStatusBadge(resolverOverridden)}
          {@render scalarToggleButton('default_domain_resolver', resolverOverridden)}
        {/if}
      </div>
      <label class="flex items-center gap-2">
        <span class="text-slate-500">解析服务器</span>
        <select
          name="routeResolverServer"
          disabled={isDerived && !resolverOverridden}
          class="field px-2 py-0.5 text-xs font-mono"
          value={resolver.server || ''}
          onchange={(event) => commitResolverPatch({ server: event.currentTarget.value })}
        >
          <option value="">(未设置)</option>
          {#each dnsServerTags as tag}
            <option value={tag}>{tag}</option>
          {/each}
          {#if resolver.server && !dnsServerTags.includes(resolver.server)}
            <option value={resolver.server}>{resolver.server}（未定义）</option>
          {/if}
        </select>
      </label>
      <label class="flex items-center gap-2">
        <span class="text-slate-500">策略</span>
        <select
          name="routeResolverStrategy"
          disabled={isDerived && !resolverOverridden}
          class="field px-2 py-0.5 text-xs font-mono"
          value={resolver.strategy || ''}
          onchange={(event) => commitResolverPatch({ strategy: event.currentTarget.value })}
        >
          <option value="">(继承 DNS)</option>
          {#each STRATEGIES as st}
            <option value={st.id}>{st.label}</option>
          {/each}
        </select>
      </label>
      <label class="flex items-center gap-2">
        <span class="text-slate-500">客户端子网</span>
        <input
          type="text"
          name="routeClientSubnet"
          disabled={isDerived && !resolverOverridden}
          autocomplete="off"
          spellcheck="false"
          placeholder="如 114.114.114.114…"
          class="field w-36 px-2 py-0.5 text-xs font-mono"
          value={resolver.clientSubnet || ''}
          onchange={(event) =>
            commitResolverPatch({ clientSubnet: event.currentTarget.value.trim() })}
        />
      </label>
    </div>
    <div class="flex flex-wrap items-center gap-2">
      <label class="flex items-center gap-2 text-slate-700 cursor-pointer select-none">
        <input
          type="checkbox"
          name="routeAutoDetectInterface"
          disabled={isDerived && !autoDetectOverridden}
          class="rounded border-slate-300 bg-white text-slate-700 focus:ring-0 focus:ring-offset-0 cursor-pointer"
          checked={effectiveRoute?.auto_detect_interface === true}
          onchange={(event) => commitAutoDetect(event.currentTarget.checked)}
        />
        <span class="text-xs">自动探测出站接口</span>
      </label>
      {#if isDerived}
        {@render scalarStatusBadge(autoDetectOverridden)}
        {@render scalarToggleButton('auto_detect_interface', autoDetectOverridden)}
      {/if}
    </div>
  </div>

  <!-- Route Rules Pipeline Table / List -->
  <div class="border border-slate-200 rounded-lg overflow-hidden bg-slate-50">
    <!-- Header -->
    <div
      class="hidden md:flex items-center gap-3 px-3 py-2 bg-slate-50 border-b border-slate-200 text-[11px] font-mono text-slate-500 select-none"
    >
      <span class="w-14 text-center shrink-0">序号</span>
      <span class="flex-1 min-w-0 font-sans">匹配规则特征 (从上到下评估)</span>
      <span class="w-48 shrink-0 font-sans pl-5">流向出站 / 动作</span>
      <span class="{isDerived ? 'w-32' : 'w-10'} text-right shrink-0 font-sans">操作</span>
    </div>

    <!-- Rows List -->
    <div class="divide-y divide-slate-200" role="list">
      {#if isDerived}
        {#if derivedRows.length === 0}
          <div class="py-10 text-center text-xs text-slate-500 font-sans">
            当前既无继承规则也无增量规则，可点击上方「+ 前置规则」或「+ 追加规则」添加
          </div>
        {/if}
        {#each derivedRows as row (row.rowKey)}
          {@const summary = summarizeRouteRule(row.rule)}
          {@const missing = missingTags(row.rule)}
          {@const isBaseRow = row.zone === 'base'}
          {@const zoneLen = row.zone === 'prepend' ? prependRules.length : appendRules.length}
          {@const isDragging = !isBaseRow && dragZone === row.zone && dragFrom === row.zoneIndex}
          {@const isOver =
            !isBaseRow &&
            dragZone === row.zone &&
            dragOver === row.zoneIndex &&
            dragFrom !== -1 &&
            dragFrom !== row.zoneIndex}
          <div
            role="listitem"
            data-rule-zone={row.zone}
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
              if (!isBaseRow) onDragOver(event, row.zoneIndex, row.zone);
            }}
            ondrop={(event) => {
              if (!isBaseRow) onDrop(event, row.zoneIndex, row.zone);
            }}
          >
            <!-- Col 1: Execution Order + Drag Handle -->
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
                  ondragstart={(event) => onDragStart(event, row.zoneIndex, row.zone)}
                  ondragend={onDragEnd}
                >
                  <GripVertical size={13} aria-hidden="true" />
                </button>
              {/if}
              <span class="tabular-nums font-semibold text-[11px] text-slate-500">
                {row.execNumber != null ? String(row.execNumber).padStart(2, '0') : '—'}
              </span>
            </div>

            <!-- Col 2 & 3: Body -->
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
                    {:else if summary.resultText}
                      <span class="text-slate-500 italic font-sans text-xs"
                        >全部流量 (无过滤特征)</span
                      >
                    {:else}
                      <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
                    {/if}
                  </div>
                </div>
                <div class="flex md:w-48 shrink-0 items-center gap-1.5 font-mono text-xs">
                  <span class="text-slate-400 shrink-0 select-none" aria-hidden="true">↳</span>
                  {#if summary.resultText}
                    <span
                      class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border {TONE_CLASS[
                        resultTone(summary)
                      ] || TONE_CLASS.none}"
                    >
                      <span class="truncate max-w-[180px] md:max-w-[140px]"
                        >{summary.resultText}</span
                      >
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
                    onclick={() => onCommitOverlay(unsuppressBaseRule(overlay, 'route', row.rule))}
                    class="btn btn-secondary text-[11px] px-2 py-1"
                  >
                    <RotateCcw size={12} aria-hidden="true" />
                    <span>取消屏蔽</span>
                  </button>
                {:else}
                  <button
                    type="button"
                    onclick={() => onCommitOverlay(suppressBaseRule(overlay, 'route', row.rule))}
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
                onclick={() => openEdit(row.zoneIndex, row.zone)}
              >
                <div class="flex-1 min-w-0">
                  <div class="flex flex-wrap items-center gap-1.5 mb-1">
                    <span
                      class="text-[10px] font-medium px-1.5 py-0.5 rounded border {row.zone ===
                      'prepend'
                        ? 'bg-brand-50 border-brand-200 text-brand-700'
                        : 'bg-slate-100 border-slate-300 text-slate-700'}"
                    >
                      {row.zone === 'prepend' ? '前置' : '后置'}
                    </span>
                  </div>
                  <div
                    class="font-mono text-xs text-slate-800 break-words leading-relaxed group-hover:text-brand-600 transition-colors"
                  >
                    {#if summary.conditionsText}
                      <span>{summary.conditionsText}</span>
                    {:else if summary.resultText}
                      <span class="text-slate-500 italic font-sans text-xs"
                        >全部流量 (无过滤特征)</span
                      >
                    {:else}
                      <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
                    {/if}
                  </div>
                  {#if summary.unknown || missing.length > 0}
                    <div class="flex flex-wrap items-center gap-2 mt-1 text-[10px] font-sans">
                      {#if summary.unknown}
                        <span
                          class="text-slate-500 bg-white border border-slate-200 px-1.5 py-0.5 rounded"
                          >另含未识别字段</span
                        >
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
                  <span class="text-slate-400 shrink-0 select-none" aria-hidden="true">↳</span>
                  {#if summary.resultText}
                    <span
                      class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border {TONE_CLASS[
                        resultTone(summary)
                      ] || TONE_CLASS.none}"
                    >
                      <span class="truncate max-w-[180px] md:max-w-[140px]"
                        >{summary.resultText}</span
                      >
                    </span>
                  {:else}
                    <span class="text-slate-400 text-xs">未指定</span>
                  {/if}
                </div>
              </button>

              <div class="w-32 shrink-0 flex items-center justify-end">
                <ActionMenu
                  ariaLabel="操作第 {row.zoneIndex + 1} 条{row.zone === 'prepend'
                    ? '前置'
                    : '追加'}分流规则"
                  items={[
                    {
                      label: '编辑规则',
                      icon: Pencil,
                      onclick: () => openEdit(row.zoneIndex, row.zone),
                    },
                    {
                      label: '上移',
                      icon: ArrowUp,
                      disabled: row.zoneIndex === 0,
                      dividerBefore: true,
                      onclick: () => move(row.zoneIndex, -1, row.zone),
                    },
                    {
                      label: '下移',
                      icon: ArrowDown,
                      disabled: row.zoneIndex === zoneLen - 1,
                      onclick: () => move(row.zoneIndex, 1, row.zone),
                    },
                    {
                      label: '删除规则',
                      icon: Trash2,
                      danger: true,
                      dividerBefore: true,
                      onclick: () => removeAt(row.zoneIndex, row.zone),
                    },
                  ]}
                />
              </div>
            {/if}
          </div>
        {/each}
      {:else}
        {#if rules.length === 0}
          <div class="py-10 text-center text-xs text-slate-500 font-sans">
            还没有分流规则，点击上方「添加分流规则」创建
          </div>
        {/if}
        {#each rules as rule, rIdx (getRuleKey(rule, rIdx))}
          {@const summary = summarizeRouteRule(rule)}
          {@const missing = missingTags(rule)}
          {@const isDragging = dragFrom === rIdx}
          {@const isOver = dragOver === rIdx && dragFrom !== -1 && dragFrom !== rIdx}
          <div
            role="listitem"
            animate:flip={{ duration: reducedMotion ? 0 : 220, easing: cubicOut }}
            class="group relative flex items-center gap-2 md:gap-3 px-3 py-2.5 bg-white transition-colors {isDragging
              ? 'opacity-30 bg-slate-50'
              : isOver
                ? 'bg-brand-50/60 ring-1 ring-brand-500/40 z-10'
                : 'hover:bg-slate-50'}"
            ondragover={(event) => onDragOver(event, rIdx)}
            ondrop={(event) => onDrop(event, rIdx)}
          >
            {#if isOver}
              <div
                class="absolute inset-x-0 -top-px h-0.5 bg-slate-300 z-20 pointer-events-none"
              ></div>
            {/if}

            <!-- Col 1: Index + Drag Handle -->
            <div
              class="w-12 md:w-14 flex items-center justify-start md:justify-center gap-1 md:gap-1.5 shrink-0 text-slate-500 font-mono text-xs select-none"
            >
              <button
                type="button"
                draggable="true"
                title="拖动排序"
                aria-label="拖动排序"
                class="text-slate-400 group-hover:text-slate-700 hover:!text-slate-900 cursor-grab active:cursor-grabbing p-0.5 rounded transition-colors bg-transparent border-0"
                ondragstart={(event) => onDragStart(event, rIdx)}
                ondragend={onDragEnd}
              >
                <GripVertical size={13} aria-hidden="true" />
              </button>
              <span class="tabular-nums font-semibold text-[11px] text-slate-500"
                >{String(rIdx + 1).padStart(2, '0')}</span
              >
            </div>

            <!-- Col 2 & 3: Seamless Clickable Row Body -->
            <button
              type="button"
              class="flex-1 min-w-0 flex flex-col md:flex-row md:items-center gap-1.5 md:gap-3 cursor-pointer border-0 bg-transparent py-0.5 text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-brand-600"
              onclick={() => openEdit(rIdx)}
            >
              <div class="flex-1 min-w-0">
                <div
                  class="font-mono text-xs text-slate-800 break-words leading-relaxed group-hover:text-brand-600 transition-colors"
                >
                  {#if summary.conditionsText}
                    <span>{summary.conditionsText}</span>
                  {:else if summary.resultText}
                    <span class="text-slate-500 italic font-sans text-xs"
                      >全部流量 (无过滤特征)</span
                    >
                  {:else}
                    <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
                  {/if}
                </div>
                {#if summary.unknown || missing.length > 0}
                  <div class="flex flex-wrap items-center gap-2 mt-1 text-[10px] font-sans">
                    {#if summary.unknown}
                      <span
                        class="text-slate-500 bg-white border border-slate-200 px-1.5 py-0.5 rounded"
                        >另含未识别字段</span
                      >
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
                <span class="text-slate-400 shrink-0 select-none" aria-hidden="true">↳</span>
                {#if summary.resultText}
                  <span
                    class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border {TONE_CLASS[
                      resultTone(summary)
                    ] || TONE_CLASS.none}"
                  >
                    <span class="truncate max-w-[180px] md:max-w-[140px]">{summary.resultText}</span
                    >
                  </span>
                {:else}
                  <span class="text-slate-400 text-xs">未指定</span>
                {/if}
              </div>
            </button>

            <!-- Col 4: Overflow Menu -->
            <div class="w-10 shrink-0 flex items-center justify-end">
              <ActionMenu
                ariaLabel="操作第 {rIdx + 1} 条分流规则"
                items={[
                  {
                    label: '编辑规则',
                    icon: Pencil,
                    onclick: () => openEdit(rIdx),
                  },
                  {
                    label: '上移',
                    icon: ArrowUp,
                    disabled: rIdx === 0,
                    dividerBefore: true,
                    onclick: () => move(rIdx, -1),
                  },
                  {
                    label: '下移',
                    icon: ArrowDown,
                    disabled: rIdx === rules.length - 1,
                    onclick: () => move(rIdx, 1),
                  },
                  {
                    label: '删除规则',
                    icon: Trash2,
                    danger: true,
                    dividerBefore: true,
                    onclick: () => removeAt(rIdx),
                  },
                ]}
              />
            </div>
          </div>
        {/each}
      {/if}
    </div>

    <!-- Final / Fallback Row -->
    <div
      class="flex flex-col md:flex-row md:items-center gap-2 md:gap-3 px-3 py-2.5 bg-slate-50 border-t border-dashed border-slate-200 text-xs font-mono"
    >
      <div class="flex items-center gap-2 flex-1 min-w-0">
        <div
          class="w-14 flex items-center justify-start md:justify-center shrink-0 text-slate-500"
          aria-hidden="true"
        >
          <span class="text-slate-400 font-bold text-sm select-none">↳</span>
        </div>
        <div class="flex-1 min-w-0 flex flex-wrap items-center gap-2">
          <span class="text-slate-700 font-sans font-medium text-xs">兜底策略 (Final)</span>
          {#if isDerived}
            {@render scalarStatusBadge(finalOverridden)}
          {/if}
          <span class="text-slate-500 font-sans text-[11px] hidden sm:inline"
            >未命中上方任何规则时的默认出站分流目标</span
          >
        </div>
      </div>
      <div class="w-full md:w-48 shrink-0 flex items-center gap-2 pl-7 md:pl-0">
        <span class="text-slate-400 shrink-0 select-none" aria-hidden="true">→</span>
        <select
          name="routeFinal"
          aria-label="兜底策略"
          disabled={isDerived && !finalOverridden}
          class="field cursor-pointer px-2.5 py-1 text-xs font-mono font-medium w-full md:w-auto {effectiveRoute?.final ===
            '直连' || effectiveRoute?.final === 'direct'
            ? 'text-emerald-700'
            : 'text-slate-800'}"
          value={effectiveRoute?.final || ''}
          onchange={(event) => commitFinal(event.currentTarget.value)}
        >
          <option value="">(未设置)</option>
          {#each optionsFor(effectiveRoute?.final || '') as opt}
            <option value={opt.value}>{opt.defined ? opt.value : `${opt.value}（未定义）`}</option>
          {/each}
        </select>
      </div>
      <div
        class="{isDerived
          ? 'w-32 flex items-center justify-end'
          : 'hidden md:block w-56'} shrink-0 font-sans"
      >
        {#if isDerived}
          {@render scalarToggleButton('final', finalOverridden)}
        {/if}
      </div>
    </div>
  </div>
</div>
{#if drawer}
  <Drawer
    title={drawerTitle}
    problem={drawerProblem}
    hint={drawerHint || '确定后将写入当前模板草稿，请点击页头「保存」持久化'}
    dirty={drawer ? initialDraftJson !== JSON.stringify(drawer.draft) : false}
    onclose={cancelDrawer}
    onconfirm={finishDrawer}
  >
    {#if isDerived && drawer.mode === 'create'}
      <div class="flex items-center justify-between gap-2 pb-2 border-b border-slate-200 text-xs">
        <span class="text-slate-500">规则模式</span>
        <div class="flex rounded border border-slate-200 overflow-hidden">
          <button
            type="button"
            aria-pressed={!drawer.draft.logical}
            onclick={() => switchCreateRuleKind(false)}
            class="px-2.5 py-1 text-xs cursor-pointer {!drawer.draft.logical
              ? 'bg-slate-200 text-slate-900 font-medium'
              : 'text-slate-500 hover:bg-slate-100'}"
          >
            标准条件规则
          </button>
          <button
            type="button"
            aria-pressed={!!drawer.draft.logical}
            onclick={() => switchCreateRuleKind(true)}
            class="px-2.5 py-1 text-xs cursor-pointer {drawer.draft.logical
              ? 'bg-slate-200 text-slate-900 font-medium'
              : 'text-slate-500 hover:bg-slate-100'}"
          >
            逻辑规则 (JSON)
          </button>
        </div>
      </div>
    {/if}
    {#if drawer.draft.logical}
      <textarea
        name="routeLogicalRuleJson"
        aria-label="逻辑规则 JSON"
        bind:value={drawer.draft.rawText}
        spellcheck="false"
        class="w-full h-[28rem] bg-slate-50 border border-slate-200 rounded px-3 py-2 text-xs font-mono text-slate-800"
      ></textarea>
    {:else}
      <RuleConditionsEditor
        bind:conditions={drawer.draft.conditions}
        availableFields={routeMatchFields}
        {ruleTags}
        {onAddCondition}
        {onRemoveCondition}
      />

      <section class="space-y-2">
        <h5 class="text-xs font-medium text-slate-700">结果</h5>
        {#if drawer.draft.resultMode === 'other'}
          <p class="text-[11px] text-amber-700">当前是自定义动作，选择下面的结果会替换它。</p>
        {/if}
        <div class="flex flex-wrap rounded border border-slate-200 overflow-hidden">
          {#each RESULT_MODES as mode}
            <button
              type="button"
              aria-pressed={drawer.draft.resultMode === mode.id}
              onclick={() => chooseResult(mode.id)}
              class="px-3 py-1.5 text-xs font-mono cursor-pointer {drawer.draft.resultMode ===
              mode.id
                ? 'bg-slate-200 text-slate-900'
                : 'text-slate-500 hover:bg-slate-100'}"
            >
              {mode.label}
            </button>
          {/each}
        </div>
        {#if drawer.draft.resultMode === 'outbound'}
          <select
            name="routeRuleOutbound"
            aria-label="流向出站"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            value={drawer.draft.outbound}
            onchange={(event) => {
              drawer.draft.outbound = event.currentTarget.value;
            }}
          >
            <option value="">未指定</option>
            {#each optionsFor(drawer.draft.outbound) as opt}
              <option value={opt.value}>{opt.defined ? opt.value : `${opt.value}（未定义）`}</option
              >
            {/each}
          </select>
        {:else if drawer.draft.resultMode === 'reject'}
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">拒绝方式 (method，可选)</span>
            <select
              name="routeRuleRejectMethod"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              bind:value={drawer.draft.method}
            >
              {#each REJECT_METHODS as rm}
                <option value={rm.id}>{rm.label}</option>
              {/each}
            </select>
          </label>
        {:else if drawer.draft.resultMode === 'resolve'}
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">指定 DNS 服务器 (server，可选)</span>
            <select
              name="routeRuleResolveServer"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              bind:value={drawer.draft.server}
            >
              <option value="">(使用默认 DNS)</option>
              {#each dnsServerTags as tag}
                <option value={tag}>{tag}</option>
              {/each}
              {#if drawer.draft.server && !dnsServerTags.includes(drawer.draft.server)}
                <option value={drawer.draft.server}>{drawer.draft.server}（未定义）</option>
              {/if}
            </select>
          </label>
        {/if}
      </section>

      <section class="space-y-2">
        <button
          type="button"
          aria-expanded={drawer.draft.otherExpanded}
          class="text-xs text-slate-500 hover:text-slate-800 cursor-pointer"
          onclick={() => {
            drawer.draft.otherExpanded = !drawer.draft.otherExpanded;
          }}
        >
          其他字段
        </button>
        {#if drawer.draft.otherExpanded}
          <textarea
            name="routeOtherJson"
            aria-label="其他字段 JSON"
            bind:value={drawer.draft.otherText}
            spellcheck="false"
            class="field w-full h-36 px-3 py-2 text-xs font-mono"
          ></textarea>
        {/if}
      </section>
    {/if}
  </Drawer>
{/if}
