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
  import { STRATEGIES } from '../data/dns.js';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { createStableKeyResolver, prefersReducedMotion } from '../data/listUtils.js';
  import RuleConditionsEditor from '../components/RuleConditionsEditor.svelte';
  import { store } from '../data/store.svelte.js';
  import Drawer from '../components/Drawer.svelte';
  import Layers from 'lucide-svelte/icons/layers';
  import Globe from 'lucide-svelte/icons/globe';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Pencil from 'lucide-svelte/icons/pencil';

  let {
    route = null,
    policyTags = [],
    nodeGroupTags = [],
    endpointTags = [],
    ruleTags = [],
    dnsServerTags = [],
    onCommit = () => {},
  } = $props();

  let drawer = $state(null);
  let dragFrom = $state(-1);
  let dragOver = $state(-1);
  let initialDraftJson = $state('');

  const TONE_CLASS = {
    direct: 'text-emerald-300 font-medium bg-emerald-950/40 border-emerald-800/50',
    outbound: 'text-slate-200 font-medium bg-slate-800 border-slate-600',
    reject: 'text-rose-400 font-medium bg-rose-950/40 border-rose-800/50',
    action: 'text-amber-300 font-medium bg-amber-950/40 border-amber-800/50',
    missing: 'text-rose-400 bg-rose-950/40 border-rose-800/50',
    other: 'text-slate-300 bg-slate-900/80 border-slate-800',
    none: 'text-slate-500 bg-slate-900/80 border-slate-800',
  };

  const routeMatchFields = matchFieldsFor('route');
  const getRuleKey = createStableKeyResolver('route_rule');
  const reducedMotion = prefersReducedMotion();

  let rules = $derived(Array.isArray(route?.rules) ? route.rules : []);
  let resolver = $derived(readDomainResolver(route));
  let drawerTitle = $derived.by(() => {
    if (!drawer) return '';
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

  function openEdit(index) {
    const source = rules[index];
    drawer = {
      mode: 'edit',
      index,
      draft: createDraft(source ? cloneData(source) : {}),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openCreate() {
    const preferred = route && typeof route.final === 'string' ? route.final : '';
    drawer = {
      mode: 'create',
      index: -1,
      draft: createNewDraft(preferred),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openLogicalCreate() {
    const preferred = route && typeof route.final === 'string' ? route.final : '';
    drawer = {
      mode: 'create',
      index: -1,
      draft: createNewLogicalRouteDraft(preferred),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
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

  function move(index, direction) {
    commitRules(moveRule([...rules], index, direction));
  }

  async function removeAt(index) {
    const ok = await store.confirm({
      title: '删除路由分流规则',
      message: `确定删除第 ${index + 1} 条路由分流规则吗？`,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    commitRules(removeRule([...rules], index));
    if (drawer?.mode === 'edit') forceCancelDrawer();
  }

  function onDragStart(event, index) {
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
    if (from < 0 || from === index) return;
    commitRules(reorderRule([...rules], from, index));
  }

  function onDragEnd() {
    dragFrom = -1;
    dragOver = -1;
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

<div class="bg-slate-900/80 border border-slate-800 rounded-lg p-4 space-y-3.5">
  <!-- Title & Action -->
  <div class="flex items-center justify-between border-b border-slate-800 pb-3 gap-3">
    <div>
      <h3 class="text-sm font-semibold text-slate-200 flex items-center gap-1.5">
        <Layers size={15} class="text-slate-400" aria-hidden="true" />
        <span>分流路由规则 (Route Rules)</span>
      </h3>
      <span class="text-xs text-slate-400"
        >从上到下逐条评估流量条件，首条匹配即按对应出站动作流转</span
      >
    </div>
    <div class="flex flex-wrap items-center gap-2 shrink-0">
      <button type="button" onclick={openLogicalCreate} class="btn btn-secondary">
        <Plus size={13} aria-hidden="true" />
        <span>新建逻辑规则</span>
      </button>
      <button type="button" onclick={openCreate} class="btn btn-secondary">
        <Plus size={13} aria-hidden="true" />
        <span>添加分流规则</span>
      </button>
    </div>
  </div>

  <!-- Global Route Context Bar -->
  <div
    class="bg-slate-950/60 border border-slate-800/80 rounded-lg px-3.5 py-2 flex flex-wrap items-center justify-between gap-3 text-xs"
  >
    <div class="flex flex-wrap items-center gap-x-4 gap-y-2 text-slate-400">
      <span class="text-slate-400 font-medium flex items-center gap-1.5 text-xs">
        <Globe size={13} class="text-slate-400" aria-hidden="true" />
        <span>全局解析环境:</span>
      </span>
      <label class="flex items-center gap-2">
        <span class="text-slate-500">解析服务器</span>
        <select
          name="routeResolverServer"
          class="field px-2 py-0.5 text-xs font-mono"
          value={resolver.server || ''}
          onchange={(event) =>
            onCommit(withDomainResolver(baseRoute(), { server: event.currentTarget.value }))}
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
          class="field px-2 py-0.5 text-xs font-mono"
          value={resolver.strategy || ''}
          onchange={(event) =>
            onCommit(withDomainResolver(baseRoute(), { strategy: event.currentTarget.value }))}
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
          autocomplete="off"
          spellcheck="false"
          placeholder="如 114.114.114.114…"
          class="field w-36 px-2 py-0.5 text-xs font-mono"
          value={resolver.clientSubnet || ''}
          onchange={(event) =>
            onCommit(
              withDomainResolver(baseRoute(), { clientSubnet: event.currentTarget.value.trim() }),
            )}
        />
      </label>
    </div>
    <label class="flex items-center gap-2 text-slate-300 cursor-pointer select-none">
      <input
        type="checkbox"
        name="routeAutoDetectInterface"
        class="rounded border-slate-700 bg-slate-900 text-slate-300 focus:ring-0 focus:ring-offset-0 cursor-pointer"
        checked={route?.auto_detect_interface === true}
        onchange={(event) => onCommit(withAutoDetect(baseRoute(), event.currentTarget.checked))}
      />
      <span class="text-xs">自动探测出站接口</span>
    </label>
  </div>

  <!-- Route Rules Pipeline Table / List -->
  <div class="border border-slate-800/80 rounded-lg overflow-hidden bg-slate-950/40">
    <!-- Header -->
    <div
      class="hidden md:flex items-center gap-3 px-3 py-2 bg-slate-950/80 border-b border-slate-800 text-[11px] font-mono text-slate-400 select-none"
    >
      <span class="w-14 text-center shrink-0">序号</span>
      <span class="flex-1 min-w-0 font-sans">匹配规则特征 (从上到下评估)</span>
      <span class="w-48 shrink-0 font-sans pl-5">流向出站 / 动作</span>
      <span class="w-56 text-right shrink-0 font-sans pr-1">操作</span>
    </div>

    <!-- Rows List -->
    <div class="divide-y divide-slate-800/50" role="list">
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
          class="group relative flex flex-col md:flex-row md:items-center gap-2 md:gap-3 px-3 py-2.5 md:py-2 transition-colors {isDragging
            ? 'opacity-25 bg-slate-900/90'
            : isOver
              ? 'bg-slate-800 ring-1 ring-slate-400/70 z-10 '
              : 'hover:bg-slate-800/40'}"
          ondragover={(event) => onDragOver(event, rIdx)}
          ondrop={(event) => onDrop(event, rIdx)}
        >
          {#if isOver}
            <div
              class="absolute inset-x-0 -top-px h-0.5 bg-slate-300 z-20 pointer-events-none"
            ></div>
          {/if}

          <!-- Upper container: Index + Conditions (md:contents merges into 4-col table on desktop) -->
          <div class="flex items-start md:items-center gap-2 md:gap-3 min-w-0 w-full md:contents">
            <!-- Col 1: Index + Drag Handle -->
            <div
              class="w-12 md:w-14 flex items-center justify-start md:justify-center gap-1 md:gap-1.5 shrink-0 text-slate-500 font-mono text-xs select-none pt-0.5 md:pt-0"
            >
              <button
                type="button"
                draggable="true"
                title="拖动排序"
                aria-label="拖动排序"
                class="text-slate-600 group-hover:text-slate-300 hover:!text-slate-200 cursor-grab active:cursor-grabbing p-0.5 rounded transition-colors bg-transparent border-0"
                ondragstart={(event) => onDragStart(event, rIdx)}
                ondragend={onDragEnd}
              >
                <GripVertical size={13} aria-hidden="true" />
              </button>
              <span class="tabular-nums font-semibold text-[11px] text-slate-400"
                >{String(rIdx + 1).padStart(2, '0')}</span
              >
            </div>

            <!-- Col 2: Match Conditions (Clickable) -->
            <button
              type="button"
              class="flex-1 min-w-0 cursor-pointer border-0 bg-transparent py-0.5 text-left focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#e08a2c]"
              onclick={() => openEdit(rIdx)}
            >
              <div
                class="font-mono text-xs text-slate-200 break-words leading-relaxed group-hover:text-slate-100 transition-colors"
              >
                {#if summary.conditionsText}
                  <span>{summary.conditionsText}</span>
                {:else if summary.resultText}
                  <span class="text-slate-400 italic font-sans text-xs">全部流量 (无过滤特征)</span>
                {:else}
                  <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
                {/if}
              </div>
              {#if summary.unknown || missing.length > 0}
                <div class="flex flex-wrap items-center gap-2 mt-1 text-[10px] font-sans">
                  {#if summary.unknown}
                    <span
                      class="text-slate-400 bg-slate-900 border border-slate-800 px-1.5 py-0.5 rounded"
                      >另含未识别字段</span
                    >
                  {/if}
                  {#if missing.length > 0}
                    <span
                      class="text-amber-300 bg-amber-950/60 border border-amber-800/60 px-1.5 py-0.5 rounded"
                    >
                      未定义规则集：{missing.join('、')}
                    </span>
                  {/if}
                </div>
              {/if}
            </button>
          </div>

          <!-- Lower container: Egress Target + Action Buttons (md:contents merges into 4-col table on desktop) -->
          <div
            class="flex items-center justify-between pl-7 md:pl-0 w-full md:contents gap-2 min-w-0"
          >
            <!-- Col 3: Egress Target / Action (Clickable) -->
            <button
              type="button"
              class="flex md:w-48 shrink-0 cursor-pointer items-center gap-1.5 border-0 bg-transparent text-left font-mono text-xs focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#e08a2c]"
              onclick={() => openEdit(rIdx)}
            >
              <span class="text-slate-600 shrink-0 select-none" aria-hidden="true">↳</span>
              {#if summary.resultText}
                <span
                  class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border {TONE_CLASS[
                    resultTone(summary)
                  ] || TONE_CLASS.none}"
                >
                  <span class="truncate max-w-[180px] md:max-w-[140px]">{summary.resultText}</span>
                </span>
              {:else}
                <span class="text-slate-600 text-xs">未指定</span>
              {/if}
            </button>

            <!-- Col 4: Action Buttons (Always visible across desktop and touch) -->
            <div class="flex md:w-56 shrink-0 flex-wrap items-center justify-end gap-1">
              <button
                type="button"
                title="编辑规则"
                aria-label="编辑规则"
                onclick={() => openEdit(rIdx)}
                class="btn btn-secondary text-xs px-2 py-1"
              >
                <Pencil size={12} aria-hidden="true" />
                <span>编辑</span>
              </button>
              <button
                type="button"
                title="上移"
                aria-label="上移"
                disabled={rIdx === 0}
                onclick={() => move(rIdx, -1)}
                class="btn btn-secondary text-xs px-2 py-1 disabled:opacity-30"
              >
                <ArrowUp size={12} aria-hidden="true" />
                <span>上移</span>
              </button>
              <button
                type="button"
                title="下移"
                aria-label="下移"
                disabled={rIdx === rules.length - 1}
                onclick={() => move(rIdx, 1)}
                class="btn btn-secondary text-xs px-2 py-1 disabled:opacity-30"
              >
                <ArrowDown size={12} aria-hidden="true" />
                <span>下移</span>
              </button>
              <button
                type="button"
                title="删除此规则"
                aria-label="删除此规则"
                onclick={() => removeAt(rIdx)}
                class="btn btn-secondary btn-danger text-xs px-2 py-1"
              >
                <Trash2 size={12} aria-hidden="true" />
                <span>删除</span>
              </button>
            </div>
          </div>
        </div>
      {/each}
    </div>

    <!-- Final / Fallback Row -->
    <div
      class="flex flex-col md:flex-row md:items-center gap-2 md:gap-3 px-3 py-2.5 bg-slate-950/70 border-t border-dashed border-slate-800/90 text-xs font-mono"
    >
      <div class="flex items-center gap-2 flex-1 min-w-0">
        <div
          class="w-14 flex items-center justify-start md:justify-center shrink-0 text-slate-500"
          aria-hidden="true"
        >
          <span class="text-slate-600 font-bold text-sm select-none">↳</span>
        </div>
        <div class="flex-1 min-w-0">
          <span class="text-slate-300 font-sans font-medium text-xs">兜底策略 (Final)</span>
          <span class="text-slate-500 font-sans text-[11px] ml-2 hidden sm:inline"
            >未命中上方任何规则时的默认出站分流目标</span
          >
        </div>
      </div>
      <div class="w-full md:w-48 shrink-0 flex items-center gap-2 pl-7 md:pl-0">
        <span class="text-slate-600 shrink-0 select-none" aria-hidden="true">→</span>
        <select
          name="routeFinal"
          aria-label="兜底策略"
          class="field cursor-pointer px-2.5 py-1 text-xs font-mono font-medium w-full md:w-auto {route?.final ===
            '直连' || route?.final === 'direct'
            ? 'text-emerald-300'
            : 'text-slate-200'}"
          value={route?.final || ''}
          onchange={(event) => onCommit(withFinal(baseRoute(), event.currentTarget.value))}
        >
          <option value="">(未设置)</option>
          {#each optionsFor(route?.final || '') as opt}
            <option value={opt.value}>{opt.defined ? opt.value : `${opt.value}（未定义）`}</option>
          {/each}
        </select>
      </div>
      <div class="hidden md:block w-56 shrink-0"></div>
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
    {#if drawer.draft.logical}
      <textarea
        name="routeLogicalRuleJson"
        aria-label="逻辑规则 JSON"
        bind:value={drawer.draft.rawText}
        spellcheck="false"
        class="w-full h-[28rem] bg-slate-950 border border-slate-800 rounded px-3 py-2 text-xs font-mono text-slate-200"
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
        <h5 class="text-xs font-medium text-slate-300">结果</h5>
        {#if drawer.draft.resultMode === 'other'}
          <p class="text-[11px] text-amber-300">当前是自定义动作，选择下面的结果会替换它。</p>
        {/if}
        <div class="flex flex-wrap rounded border border-slate-800 overflow-hidden">
          {#each RESULT_MODES as mode}
            <button
              type="button"
              aria-pressed={drawer.draft.resultMode === mode.id}
              onclick={() => chooseResult(mode.id)}
              class="px-3 py-1.5 text-xs font-mono cursor-pointer {drawer.draft.resultMode ===
              mode.id
                ? 'bg-slate-700 text-slate-100'
                : 'text-slate-400 hover:bg-slate-800'}"
            >
              {mode.label}
            </button>
          {/each}
        </div>
        {#if drawer.draft.resultMode === 'outbound'}
          <select
            name="routeRuleOutbound"
            aria-label="流向出站"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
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
            <span class="text-xs text-slate-400">拒绝方式 (method，可选)</span>
            <select
              name="routeRuleRejectMethod"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
              bind:value={drawer.draft.method}
            >
              {#each REJECT_METHODS as rm}
                <option value={rm.id}>{rm.label}</option>
              {/each}
            </select>
          </label>
        {:else if drawer.draft.resultMode === 'resolve'}
          <label class="block space-y-1">
            <span class="text-xs text-slate-400">指定 DNS 服务器 (server，可选)</span>
            <select
              name="routeRuleResolveServer"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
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
          class="text-xs text-slate-400 hover:text-slate-200 cursor-pointer"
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
