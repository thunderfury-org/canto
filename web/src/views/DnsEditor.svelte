<script>
  import {
    DNS_RESULT_MODES,
    STRATEGIES,
    applyDnsRuleDraft,
    applyServerDraft,
    createDnsRuleDraft,
    createNewDnsRuleDraft,
    createNewLogicalDnsRuleDraft,
    createNewServerDraft,
    createServerDraft,
    dnsResultTone,
    dnsRuleDraftError,
    dnsRuleDraftWarning,
    duplicateServerTags,
    missingTag,
    preferredDnsServer,
    rcodeOptions,
    selectDnsResultMode,
    serverDraftError,
    strategyOptions,
    summarizeDnsRule,
    tagOptions,
    validateDnsCacheCapacityInput,
    withDnsCacheCapacity,
    withDnsClientSubnet,
    withDnsFinal,
    withDnsFlag,
    withDnsRules,
    withDnsServers,
    withDnsStrategy,
  } from '../data/dns.js';
  import {
    REJECT_METHODS,
    addCondition,
    appendRule,
    findUndefinedRuleTags,
    matchFieldsFor,
    moveRule,
    removeCondition,
    removeRule,
    reorderRule,
    replaceRule,
  } from '../data/routeRules.js';
  import {
    TAG_NAMESPACES,
    findRulesUsingDnsServer,
    validateTagValue,
  } from '../data/templateDocument.js';
  import {
    DNS_OVERRIDE_SCALARS,
    addOverlayDnsServer,
    addOverlayRule,
    beginDnsScalarOverride,
    buildDerivedDnsServerRows,
    buildDerivedRuleRows,
    clearDnsScalarOverride,
    clearDnsServerPatch,
    clearStaleDnsServerOverlays,
    clearStaleSuppressions,
    computeDnsServerPatch,
    findStaleDnsServerOverlays,
    findStaleSuppressions,
    isDnsScalarOverridden,
    moveOverlayRule,
    readDnsOverlay,
    removeOverlayDnsServer,
    removeOverlayRule,
    reorderOverlayRule,
    replaceOverlayDnsServer,
    replaceOverlayRule,
    resolveEffectiveDns,
    setDnsScalarOverride,
    setDnsServerPatch,
    suppressBaseDnsServer,
    suppressBaseRule,
    unsuppressBaseDnsServer,
    unsuppressBaseRule,
    validateDerivedDnsServerTag,
  } from '../data/templateOverlay.js';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { createStableKeyResolver, prefersReducedMotion } from '../data/listUtils.js';
  import RuleConditionsEditor from '../components/RuleConditionsEditor.svelte';
  import { store } from '../data/store.svelte.js';
  import Drawer from '../components/Drawer.svelte';
  import ActionMenu from '../components/ActionMenu.svelte';
  import DerivedDnsServers from '../components/DerivedDnsServers.svelte';
  import DerivedRuleRows from '../components/DerivedRuleRows.svelte';
  import DnsScalarControl from '../components/DnsScalarControl.svelte';
  import DnsScalarsBar from '../components/DnsScalarsBar.svelte';
  import DnsServerDrawerFields from '../components/DnsServerDrawerFields.svelte';
  import DnsServersTable from '../components/DnsServersTable.svelte';
  import StaleSuppressionsBanner from '../components/StaleSuppressionsBanner.svelte';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Pencil from 'lucide-svelte/icons/pencil';

  let {
    dns = null,
    isDerived = false,
    baseContent = null,
    overlay = null,
    outboundTags = [],
    ruleTags = [],
    templateContent = null,
    onCommit = () => {},
    onCommitOverlay = () => {},
  } = $props();

  let drawer = $state(null);
  let dragFrom = $state(-1);
  let dragOver = $state(-1);
  let dragZone = $state('');
  let initialDraftJson = $state('');
  let cacheCapacityError = $state('');

  $effect(() => {
    effectiveDns?.cache_capacity;
    cacheCapacityError = '';
  });

  function commitDnsScalar(key, rawValue) {
    if (key === 'cache_capacity') {
      const check = validateDnsCacheCapacityInput(rawValue);
      if (!check.ok) {
        cacheCapacityError = check.error;
        return;
      }
      cacheCapacityError = '';
      if (isDerived) {
        onCommitOverlay(setDnsScalarOverride(overlay, 'cache_capacity', check.value));
      } else {
        onCommit(withDnsCacheCapacity(baseDns(), rawValue));
      }
      return;
    }
    if (key === 'strategy' || key === 'final') {
      if (isDerived) {
        onCommitOverlay(setDnsScalarOverride(overlay, key, rawValue || null));
      } else {
        onCommit(
          key === 'strategy'
            ? withDnsStrategy(baseDns(), rawValue)
            : withDnsFinal(baseDns(), rawValue),
        );
      }
      return;
    }
    if (key === 'client_subnet') {
      const text = String(rawValue ?? '').trim();
      if (isDerived) {
        onCommitOverlay(setDnsScalarOverride(overlay, 'client_subnet', text || null));
      } else {
        onCommit(withDnsClientSubnet(baseDns(), text));
      }
      return;
    }
    if (isDerived) {
      onCommitOverlay(setDnsScalarOverride(overlay, key, Boolean(rawValue)));
    } else {
      onCommit(withDnsFlag(baseDns(), key, Boolean(rawValue)));
    }
  }

  const TONE_CLASS = {
    server: 'text-slate-800 font-medium bg-slate-100 border-slate-300',
    reject: 'text-rose-700 font-medium bg-rose-50 border-rose-200',
    predefined: 'text-amber-700 font-medium bg-amber-50 border-amber-200',
    missing: 'text-rose-700 bg-rose-50 border-rose-200',
    other: 'text-slate-700 bg-white border-slate-200',
    none: 'text-slate-500 bg-white border-slate-200',
  };

  const dnsMatchFields = matchFieldsFor('dns');

  const getRuleKey = createStableKeyResolver('dns_rule');
  const reducedMotion = prefersReducedMotion();

  let effectiveDns = $derived(isDerived ? resolveEffectiveDns(overlay, baseContent, dns) : dns);
  let servers = $derived(Array.isArray(effectiveDns?.servers) ? effectiveDns.servers : []);
  let rules = $derived(Array.isArray(dns?.rules) ? dns.rules : []);
  let dnsOverlay = $derived(readDnsOverlay(overlay));
  let prependRules = $derived(dnsOverlay.rules.prepend);
  let appendRules = $derived(dnsOverlay.rules.append);
  let staleSuppressions = $derived(
    isDerived ? findStaleSuppressions(overlay, 'dns', baseContent) : [],
  );
  let staleServerOverlays = $derived(
    isDerived ? findStaleDnsServerOverlays(overlay, baseContent) : { suppress: [], patch: [] },
  );
  let scalarOverriddenMap = $derived.by(() => {
    const map = {};
    for (const key of DNS_OVERRIDE_SCALARS) {
      map[key] = isDerived ? isDnsScalarOverridden(overlay, key) : false;
    }
    return map;
  });

  let derivedServerRows = $derived(
    isDerived ? buildDerivedDnsServerRows(overlay, baseContent) : [],
  );
  let derivedRows = $derived(isDerived ? buildDerivedRuleRows(overlay, baseContent, 'dns') : []);

  function describeDerivedDnsRule(rule) {
    const summary = summarizeDnsRule(rule);
    const missingServer =
      summary.resultKind === 'server' ? missingTag(summary.server, namedServerTags) : '';
    return {
      summary,
      toneKey: missingServer ? 'missing' : dnsResultTone(summary),
      resultLabel: missingServer ? `${summary.resultText}（未定义）` : summary.resultText,
      missingRuleTags: findUndefinedRuleTags(rule, ruleTags),
    };
  }

  let serverTags = $derived(servers.map((server) => (server?.tag ? String(server.tag) : '')));
  let namedServerTags = $derived(serverTags.filter(Boolean));
  let duplicatedTags = $derived(new Set(duplicateServerTags(servers)));
  let strategies = $derived(strategyOptions(effectiveDns?.strategy || ''));
  let drawerTitle = $derived.by(() => {
    if (!drawer) return '';
    if (drawer.kind === 'server') {
      if (drawer.mode === 'patch') return `局部覆写 DNS 服务器「${drawer.baseTag}」`;
      if (drawer.mode === 'add-create') return '新增派生 DNS 服务器';
      if (drawer.mode === 'add-edit') return '编辑新增 DNS 服务器';
      return drawer.mode === 'create' ? '新建 DNS 服务器' : '编辑 DNS 服务器';
    }
    if (isDerived && drawer.zone) {
      const zoneLabel = drawer.zone === 'prepend' ? '前置' : '追加';
      if (drawer.mode === 'create') {
        return drawer.draft.logical ? `新建${zoneLabel}逻辑规则` : `新建${zoneLabel} DNS 规则`;
      }
      return `编辑${zoneLabel}规则 ${String(drawer.index + 1).padStart(2, '0')}`;
    }
    if (drawer.draft.logical) return '逻辑规则';
    if (drawer.mode === 'create') return '新建 DNS 规则';
    return `编辑规则 ${String(drawer.index + 1).padStart(2, '0')}`;
  });
  let drawerProblem = $derived.by(() => {
    if (!drawer) return '';
    if (drawer.kind === 'server') {
      const baseErr = serverDraftError(drawer.draft);
      if (baseErr) return baseErr;
      if (drawer.mode === 'patch') return '';
      if (drawer.mode === 'add-create' || drawer.mode === 'add-edit') {
        const check = validateDerivedDnsServerTag(
          overlay,
          baseContent,
          drawer.draft.tag,
          drawer.mode === 'add-edit' ? drawer.addIndex : -1,
        );
        return check.ok ? '' : check.error;
      }
      const check = validateTagValue(templateContent || { dns: { servers } }, {
        namespace: TAG_NAMESPACES.DNS_SERVER,
        section: 'dns.servers',
        index: drawer.mode === 'edit' ? drawer.index : -1,
        nextTag: drawer.draft.tag,
      });
      return check.ok ? '' : check.error;
    }
    return dnsRuleDraftError(drawer.draft);
  });
  let drawerHint = $derived.by(() => {
    if (!drawer || drawerProblem) return '';
    if (drawer.kind === 'server') {
      const tag = String(drawer.draft.tag || '').trim();
      if (drawer.draft.domainResolver && drawer.draft.domainResolver === tag)
        return '域名解析指向自身';
      if (missingTag(drawer.draft.detour, outboundTags))
        return `未定义出站：${drawer.draft.detour}`;
      const resolverTags = namedServerTags.filter((item) => item !== tag);
      if (missingTag(drawer.draft.domainResolver, resolverTags)) {
        return `未定义服务器：${drawer.draft.domainResolver}`;
      }
      return '';
    }
    const warning = dnsRuleDraftWarning(drawer.draft);
    if (warning) return warning;
    if (drawer.draft.resultMode === 'server' && missingTag(drawer.draft.server, namedServerTags)) {
      return `未定义服务器：${drawer.draft.server}`;
    }
    return '';
  });

  function cloneData(value) {
    return $state.snapshot(value);
  }

  function baseDns() {
    if (!dns || typeof dns !== 'object') return {};
    return cloneData(dns);
  }

  function openServerEdit(index) {
    const source = servers[index];
    drawer = {
      kind: 'server',
      mode: 'edit',
      index,
      draft: createServerDraft(source ? cloneData(source) : {}),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openServerCreate() {
    drawer = {
      kind: 'server',
      mode: isDerived ? 'add-create' : 'create',
      index: -1,
      addIndex: -1,
      draft: createNewServerDraft(namedServerTags),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openDerivedServerPatch(row) {
    if (!row || row.suppressed) return;
    drawer = {
      kind: 'server',
      mode: 'patch',
      baseTag: String(row.baseServer?.tag || row.server?.tag || '').trim(),
      baseServer: cloneData(row.baseServer),
      draft: createServerDraft(cloneData(row.server)),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openDerivedAddedServerEdit(addIndex) {
    const source = dnsOverlay.servers.add[addIndex];
    if (!source) return;
    drawer = {
      kind: 'server',
      mode: 'add-edit',
      addIndex,
      draft: createServerDraft(cloneData(source)),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openRuleEdit(index, zone = null) {
    const source =
      isDerived && zone ? (zone === 'prepend' ? prependRules : appendRules)[index] : rules[index];
    drawer = {
      kind: 'rule',
      mode: 'edit',
      index,
      zone,
      draft: createDnsRuleDraft(source ? cloneData(source) : {}),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openRuleCreate(zone = null) {
    drawer = {
      kind: 'rule',
      mode: 'create',
      index: -1,
      zone,
      draft: createNewDnsRuleDraft(preferredDnsServer(effectiveDns || baseDns())),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openLogicalRuleCreate(zone = null) {
    drawer = {
      kind: 'rule',
      mode: 'create',
      index: -1,
      zone,
      draft: createNewLogicalDnsRuleDraft(preferredDnsServer(effectiveDns || baseDns())),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function switchCreateRuleKind(logical) {
    if (!drawer || drawer.kind !== 'rule' || drawer.mode !== 'create') return;
    const preferred = preferredDnsServer(effectiveDns || baseDns());
    drawer.draft = logical
      ? createNewLogicalDnsRuleDraft(preferred)
      : createNewDnsRuleDraft(preferred);
  }

  function forceCancelDrawer() {
    drawer = null;
  }

  function cancelDrawer() {
    forceCancelDrawer();
  }

  function finishDrawer() {
    if (!drawer || drawerProblem) return;
    const plain = cloneData(drawer.draft);
    if (drawer.kind === 'server') {
      let server;
      try {
        server = applyServerDraft(plain);
      } catch {
        return;
      }
      if (drawer.mode === 'patch') {
        const patch = computeDnsServerPatch(drawer.baseServer, server);
        const nextOverlay =
          Object.keys(patch).length > 0
            ? setDnsServerPatch(overlay, drawer.baseTag, patch)
            : clearDnsServerPatch(overlay, drawer.baseTag);
        drawer = null;
        onCommitOverlay(nextOverlay);
        return;
      }
      if (drawer.mode === 'add-create') {
        drawer = null;
        onCommitOverlay(addOverlayDnsServer(overlay, server));
        return;
      }
      if (drawer.mode === 'add-edit') {
        const nextOverlay = replaceOverlayDnsServer(overlay, drawer.addIndex, server);
        drawer = null;
        onCommitOverlay(nextOverlay);
        return;
      }
      const rename =
        drawer.mode === 'edit'
          ? {
              oldTag: String(servers[drawer.index]?.tag || '').trim(),
              nextTag: String(server.tag || '').trim(),
            }
          : null;
      const next =
        drawer.mode === 'create'
          ? appendRule(servers, server)
          : replaceRule(servers, drawer.index, server);
      drawer = null;
      onCommit(withDnsServers(baseDns(), next), rename);
      return;
    }

    let rule;
    try {
      rule = applyDnsRuleDraft(plain);
    } catch {
      return;
    }
    if (isDerived && drawer.zone) {
      const nextOverlay =
        drawer.mode === 'create'
          ? addOverlayRule(overlay, 'dns', drawer.zone, rule)
          : replaceOverlayRule(overlay, 'dns', drawer.zone, drawer.index, rule);
      drawer = null;
      onCommitOverlay(nextOverlay);
      return;
    }
    const next =
      drawer.mode === 'create' ? appendRule(rules, rule) : replaceRule(rules, drawer.index, rule);
    drawer = null;
    onCommit(withDnsRules(baseDns(), next));
  }

  async function confirmDnsServerRemoval(serverTag, { title, message, fallbackDns }) {
    const refs = findRulesUsingDnsServer(
      serverTag,
      templateContent || store.selectedTemplate?.content || { dns: fallbackDns },
    );
    const impacts =
      refs.length > 0
        ? {
            title: '受影响的 DNS 项',
            items: refs,
            warning: '删除后可能导致 DNS 查询失败！',
          }
        : null;
    return store.confirm({
      title,
      message,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
  }

  async function removeServer(index) {
    const serverTag = servers[index]?.tag || '';
    const ok = await confirmDnsServerRemoval(serverTag, {
      title: '删除 DNS 服务器',
      message: `确定删除 DNS 服务器「${serverTag || '此服务器'}」吗？`,
      fallbackDns: baseDns(),
    });
    if (!ok) return;
    onCommit(withDnsServers(baseDns(), removeRule(servers, index)));
    if (drawer?.kind === 'server' && drawer.mode === 'edit') forceCancelDrawer();
  }

  async function removeAddedDerivedServer(addIndex) {
    const serverTag = dnsOverlay.servers.add[addIndex]?.tag || '';
    const ok = await confirmDnsServerRemoval(serverTag, {
      title: '删除新增 DNS 服务器',
      message: `确定删除本端新增 DNS 服务器「${serverTag || '此服务器'}」吗？`,
      fallbackDns: effectiveDns || {},
    });
    if (!ok) return;
    onCommitOverlay(removeOverlayDnsServer(overlay, addIndex));
    if (drawer?.kind === 'server' && drawer.mode === 'add-edit') forceCancelDrawer();
  }

  function commitRules(nextRules) {
    onCommit(withDnsRules(baseDns(), nextRules));
  }

  function move(index, direction, zone = null) {
    if (isDerived && zone) {
      onCommitOverlay(moveOverlayRule(overlay, 'dns', zone, index, direction));
      return;
    }
    commitRules(moveRule([...rules], index, direction));
  }

  async function removeAt(index, zone = null) {
    const label =
      isDerived && zone ? (zone === 'prepend' ? '前置 DNS 规则' : '追加 DNS 规则') : 'DNS 分流规则';
    const ok = await store.confirm({
      title: `删除${label}`,
      message: `确定删除第 ${index + 1} 条${label}吗？`,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    if (isDerived && zone) {
      onCommitOverlay(removeOverlayRule(overlay, 'dns', zone, index));
    } else {
      commitRules(removeRule([...rules], index));
    }
    if (drawer?.kind === 'rule' && drawer.mode === 'edit') forceCancelDrawer();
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
    if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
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
      onCommitOverlay(reorderOverlayRule(overlay, 'dns', zone, from, index));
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
    drawer.draft = selectDnsResultMode(cloneData(drawer.draft), mode);
  }

  function onAddCondition(field) {
    if (!field) return;
    drawer.draft = addCondition(cloneData(drawer.draft), field);
  }

  function onRemoveCondition(field) {
    drawer.draft = removeCondition(cloneData(drawer.draft), field);
  }
</script>

<div class="space-y-4">
  {#if isDerived}
    <DerivedDnsServers
      rows={derivedServerRows}
      {namedServerTags}
      {duplicatedTags}
      {outboundTags}
      {staleServerOverlays}
      onCreate={openServerCreate}
      onPatch={openDerivedServerPatch}
      onClearPatch={(tag) => onCommitOverlay(clearDnsServerPatch(overlay, tag))}
      onSuppress={(tag) => onCommitOverlay(suppressBaseDnsServer(overlay, tag))}
      onUnsuppress={(tag) => onCommitOverlay(unsuppressBaseDnsServer(overlay, tag))}
      onEditAdded={openDerivedAddedServerEdit}
      onRemoveAdded={removeAddedDerivedServer}
      onClearStaleServers={() => onCommitOverlay(clearStaleDnsServerOverlays(overlay, baseContent))}
    />
  {:else}
    <DnsServersTable
      {servers}
      {namedServerTags}
      {duplicatedTags}
      {outboundTags}
      onCreate={openServerCreate}
      onEdit={openServerEdit}
      onRemove={removeServer}
    />
  {/if}

  <div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3.5">
    <div class="flex items-center justify-between border-b border-slate-200 pb-3 gap-3">
      <div>
        <h3 class="text-sm font-semibold text-slate-800">DNS 分流规则</h3>
        <span class="text-xs text-slate-500"
          >从上到下逐条评估 DNS 查询，首条匹配即使用对应解析结果</span
        >
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        {#if isDerived}
          <button type="button" onclick={() => openRuleCreate('prepend')} class="btn btn-secondary">
            <Plus size={13} aria-hidden="true" />
            <span>前置规则</span>
          </button>
          <button type="button" onclick={() => openRuleCreate('append')} class="btn btn-secondary">
            <Plus size={13} aria-hidden="true" />
            <span>追加规则</span>
          </button>
        {:else}
          <button
            type="button"
            onclick={() => openLogicalRuleCreate(null)}
            class="btn btn-secondary"
          >
            <Plus size={13} aria-hidden="true" />
            <span>新建逻辑规则</span>
          </button>
          <button type="button" onclick={() => openRuleCreate(null)} class="btn btn-secondary">
            <Plus size={13} aria-hidden="true" />
            <span>添加 DNS 规则</span>
          </button>
        {/if}
      </div>
    </div>

    {#if isDerived}
      <StaleSuppressionsBanner
        {staleSuppressions}
        ruleNoun=" DNS 规则"
        emptyConditionText="无匹配条件"
        summarize={summarizeDnsRule}
        onClear={() => onCommitOverlay(clearStaleSuppressions(overlay, 'dns', baseContent))}
      />
    {/if}

    <DnsScalarsBar
      {isDerived}
      {effectiveDns}
      {strategies}
      {cacheCapacityError}
      overriddenMap={scalarOverriddenMap}
      onBeginScalar={(key) => onCommitOverlay(beginDnsScalarOverride(overlay, baseContent, key))}
      onClearScalar={(key) => onCommitOverlay(clearDnsScalarOverride(overlay, key))}
      onCommitScalar={commitDnsScalar}
    />

    <div class="border border-slate-200 rounded-lg overflow-hidden bg-slate-50">
      <div
        class="flex items-center gap-3 px-3 py-2 bg-slate-50 border-b border-slate-200 text-[11px] text-slate-500"
      >
        <span class="w-14 text-center shrink-0">序号</span>
        <span class="flex-1 min-w-0">匹配规则</span>
        <span class="w-48 shrink-0 pl-5">解析结果</span>
        <span class="{isDerived ? 'w-32' : 'w-10'} text-right shrink-0">操作</span>
      </div>
      <div class="divide-y divide-slate-200" role="list">
        {#if isDerived}
          <DerivedRuleRows
            rows={derivedRows}
            prependCount={prependRules.length}
            appendCount={appendRules.length}
            emptyText="当前既无继承 DNS 规则也无增量规则，可点击上方「+ 前置规则」或「+ 追加规则」添加"
            actionNoun=" DNS 规则"
            allTrafficFallback={false}
            resultArrow="→"
            toneClass={TONE_CLASS}
            describeRule={describeDerivedDnsRule}
            {dragFrom}
            {dragOver}
            {dragZone}
            {reducedMotion}
            {onDragStart}
            {onDragOver}
            {onDrop}
            {onDragEnd}
            onEdit={openRuleEdit}
            onMove={move}
            onRemove={removeAt}
            onSuppress={(rule) => onCommitOverlay(suppressBaseRule(overlay, 'dns', rule))}
            onUnsuppress={(rule) => onCommitOverlay(unsuppressBaseRule(overlay, 'dns', rule))}
          />
        {:else}
          {#if rules.length === 0}
            <div class="py-10 text-center text-xs text-slate-500">还没有 DNS 规则</div>
          {/if}
          {#each rules as rule, rIdx (getRuleKey(rule, rIdx))}
            {@const summary = summarizeDnsRule(rule)}
            {@const missing = findUndefinedRuleTags(rule, ruleTags)}
            {@const missingServer =
              summary.resultKind === 'server' ? missingTag(summary.server, namedServerTags) : ''}
            {@const isDragging = dragFrom === rIdx}
            {@const isOver = dragOver === rIdx && dragFrom !== -1 && dragFrom !== rIdx}
            <div
              role="listitem"
              animate:flip={{ duration: reducedMotion ? 0 : 220, easing: cubicOut }}
              class="group relative flex items-center gap-3 px-3 py-2.5 bg-white transition-colors {isDragging
                ? 'opacity-30 bg-slate-50'
                : isOver
                  ? 'bg-brand-50/60 ring-1 ring-brand-500/40 z-10'
                  : 'hover:bg-slate-50'}"
              ondragover={(event) => onDragOver(event, rIdx)}
              ondrop={(event) => onDrop(event, rIdx)}
            >
              <div class="w-14 flex items-center justify-center gap-1.5 shrink-0 text-slate-500">
                <button
                  type="button"
                  draggable="true"
                  title="拖动排序"
                  aria-label="拖动排序"
                  class="text-slate-400 group-hover:text-slate-700 hover:!text-slate-800 cursor-grab active:cursor-grabbing p-0.5 bg-transparent border-0"
                  ondragstart={(event) => onDragStart(event, rIdx)}
                  ondragend={onDragEnd}
                >
                  <GripVertical size={13} aria-hidden="true" />
                </button>
                <span class="font-mono tabular-nums text-[11px] text-slate-500"
                  >{String(rIdx + 1).padStart(2, '0')}</span
                >
              </div>
              <button
                type="button"
                class="flex-1 min-w-0 flex items-center gap-3 py-0.5 text-left cursor-pointer bg-transparent border-0"
                onclick={() => openRuleEdit(rIdx)}
              >
                <div class="flex-1 min-w-0">
                  <div
                    class="font-mono text-xs text-slate-800 group-hover:text-brand-600 transition-colors break-words"
                  >
                    {#if summary.conditionsText}
                      <span>{summary.conditionsText}</span>
                    {:else}
                      <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
                    {/if}
                  </div>
                  {#if summary.unknown || missing.length > 0}
                    <div class="flex flex-wrap items-center gap-2 mt-1 text-[10px]">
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
                <div class="w-48 shrink-0 flex items-center gap-2">
                  <span class="text-slate-400 shrink-0">→</span>
                  {#if summary.resultText}
                    <span
                      class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border font-mono {TONE_CLASS[
                        missingServer ? 'missing' : dnsResultTone(summary)
                      ] || TONE_CLASS.none}"
                    >
                      <span class="truncate max-w-[140px]"
                        >{missingServer
                          ? `${summary.resultText}（未定义）`
                          : summary.resultText}</span
                      >
                    </span>
                  {:else}
                    <span class="text-slate-400 text-xs">未指定</span>
                  {/if}
                </div>
              </button>
              <div class="w-10 shrink-0 flex items-center justify-end">
                <ActionMenu
                  ariaLabel="操作第 {rIdx + 1} 条 DNS 规则"
                  items={[
                    {
                      label: '编辑规则',
                      icon: Pencil,
                      onclick: () => openRuleEdit(rIdx),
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
      <div
        class="flex items-center gap-3 px-3 py-2.5 bg-slate-50 border-t border-dashed border-slate-200 text-xs"
      >
        <div
          class="w-14 flex items-center justify-center shrink-0 text-slate-400"
          aria-hidden="true"
        >
          ↳
        </div>
        <div class="flex-1 min-w-0 flex flex-wrap items-center gap-2">
          <span class="text-slate-700 font-medium">兜底服务器</span>
          <span class="text-slate-500 text-[11px] hidden sm:inline"
            >未命中上方任何规则时使用的 DNS 服务器</span
          >
        </div>
        <div class="md:w-48 shrink-0 flex items-center gap-2">
          <span class="text-slate-400 shrink-0" aria-hidden="true">→</span>
          <select
            name="dnsFinal"
            aria-label="兜底 DNS 服务器"
            disabled={isDerived && !scalarOverriddenMap.final}
            class="bg-white border border-slate-200 rounded px-2.5 py-1 text-xs font-mono cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed {missingTag(
              effectiveDns?.final,
              namedServerTags,
            )
              ? 'text-rose-700'
              : 'text-slate-800'}"
            value={effectiveDns?.final || ''}
            onchange={(event) => commitDnsScalar('final', event.currentTarget.value)}
          >
            <option value="">(未设置)</option>
            {#each tagOptions(namedServerTags, effectiveDns?.final || '') as option}
              <option value={option.value}
                >{option.defined ? option.value : `${option.value}（未定义）`}</option
              >
            {/each}
          </select>
        </div>
        <div
          class="{isDerived
            ? 'md:w-44 flex items-center justify-end gap-1.5'
            : 'hidden md:block md:w-56'} shrink-0"
        >
          {#if isDerived}
            <DnsScalarControl
              overridden={Boolean(scalarOverriddenMap.final)}
              onBegin={() => onCommitOverlay(beginDnsScalarOverride(overlay, baseContent, 'final'))}
              onClear={() => onCommitOverlay(clearDnsScalarOverride(overlay, 'final'))}
            />
          {/if}
        </div>
      </div>
    </div>
  </div>
</div>

{#if drawer}
  <Drawer
    title={drawerTitle}
    problem={drawerProblem}
    hint={drawerHint || '完成后将写入当前模板草稿，请点击页头「保存」持久化'}
    confirmText="完成"
    dirty={drawer ? initialDraftJson !== JSON.stringify(drawer.draft) : false}
    onclose={cancelDrawer}
    onconfirm={finishDrawer}
  >
    {#if drawer.kind === 'server'}
      <DnsServerDrawerFields
        bind:draft={drawer.draft}
        lockTag={drawer.mode === 'patch'}
        {outboundTags}
        {namedServerTags}
      />
    {:else}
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
          name="dnsLogicalRuleJson"
          aria-label="逻辑规则 JSON"
          bind:value={drawer.draft.rawText}
          spellcheck="false"
          class="w-full h-[28rem] bg-slate-50 border border-slate-200 rounded px-3 py-2 text-xs font-mono text-slate-800"
        ></textarea>
      {:else}
        <RuleConditionsEditor
          bind:conditions={drawer.draft.conditions}
          availableFields={dnsMatchFields}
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
            {#each DNS_RESULT_MODES as mode}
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
          {#if drawer.draft.resultMode === 'server'}
            <select
              name="dnsRuleServer"
              aria-label="解析 DNS 服务器"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={drawer.draft.server}
              onchange={(event) => {
                drawer.draft.server = event.currentTarget.value;
              }}
            >
              <option value="">未指定</option>
              {#each tagOptions(namedServerTags, drawer.draft.server) as option}
                <option value={option.value}
                  >{option.defined ? option.value : `${option.value}（未定义）`}</option
                >
              {/each}
            </select>
          {:else if drawer.draft.resultMode === 'reject'}
            <label class="block space-y-1">
              <span class="text-xs text-slate-500">拒绝方式 (method，可选)</span>
              <select
                name="dnsRuleRejectMethod"
                class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
                bind:value={drawer.draft.method}
              >
                {#each REJECT_METHODS as rm}
                  <option value={rm.id}>{rm.label}</option>
                {/each}
              </select>
            </label>
          {:else if drawer.draft.resultMode === 'predefined'}
            <select
              name="dnsRuleRcode"
              aria-label="预定义 Rcode"
              class="field w-full px-2 py-1.5 text-xs font-mono text-amber-700"
              value={drawer.draft.rcode}
              onchange={(event) => {
                drawer.draft.rcode = event.currentTarget.value;
              }}
            >
              <option value="">选择 rcode</option>
              {#each rcodeOptions(drawer.draft.rcode) as option}
                <option value={option.value}
                  >{option.known ? option.value : `${option.value}（未识别）`}</option
                >
              {/each}
            </select>
          {/if}
        </section>

        <section class="rounded border border-slate-200 bg-slate-50 p-3 space-y-2.5">
          <h5 class="text-xs font-medium text-slate-700">规则选项 (sing-box 1.14)</h5>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5 text-xs">
            <label class="block space-y-1">
              <span class="text-slate-500">策略 (strategy)</span>
              <select
                name="dnsRuleStrategy"
                class="field w-full px-2 py-1 font-mono text-xs"
                bind:value={drawer.draft.strategy}
              >
                <option value="">(继承全局)</option>
                {#each STRATEGIES as st}
                  <option value={st.id}>{st.label}</option>
                {/each}
              </select>
            </label>
            <label class="block space-y-1">
              <span class="text-slate-500">rewrite_ttl (秒)</span>
              <input
                type="text"
                name="dnsRuleRewriteTtl"
                inputmode="numeric"
                bind:value={drawer.draft.rewriteTtl}
                placeholder="可选非负整数…"
                class="field w-full px-2 py-1 font-mono text-xs"
              />
            </label>
            <label class="block space-y-1">
              <span class="text-slate-500">client_subnet</span>
              <input
                type="text"
                name="dnsRuleClientSubnet"
                autocomplete="off"
                spellcheck="false"
                bind:value={drawer.draft.clientSubnet}
                placeholder="可选 IP/CIDR…"
                class="field w-full px-2 py-1 font-mono text-xs"
              />
            </label>
            <label class="flex items-center gap-2 text-slate-700 pt-5 cursor-pointer">
              <input
                type="checkbox"
                name="dnsRuleDisableCache"
                bind:checked={drawer.draft.disableCache}
                class="rounded border-slate-300 bg-white"
              />
              <span>禁用本条缓存 (disable_cache)</span>
            </label>
          </div>
        </section>
      {/if}
    {/if}

    {#if drawer.kind === 'server' || !drawer.draft.logical}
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
            name="dnsOtherJson"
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
