<script>
  import {
    ADDRESS_REQUIRED_SERVER_TYPES,
    DNS_FLAGS,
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
    resolverIssue,
    resolverOptions,
    selectDnsResultMode,
    selectServerType,
    serverDraftError,
    serverTypeOptions,
    serverUsesAddress,
    strategyOptions,
    summarizeDnsRule,
    tagOptions,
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
    addOverlayRule,
    buildDerivedRuleRows,
    clearStaleSuppressions,
    findStaleSuppressions,
    moveOverlayRule,
    readDnsOverlay,
    removeOverlayRule,
    reorderOverlayRule,
    replaceOverlayRule,
    suppressBaseRule,
    unsuppressBaseRule,
  } from '../data/templateOverlay.js';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { createStableKeyResolver, prefersReducedMotion } from '../data/listUtils.js';
  import RuleConditionsEditor from '../components/RuleConditionsEditor.svelte';
  import { store } from '../data/store.svelte.js';
  import Drawer from '../components/Drawer.svelte';
  import ActionMenu from '../components/ActionMenu.svelte';
  import Radio from 'lucide-svelte/icons/radio';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Pencil from 'lucide-svelte/icons/pencil';
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';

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
    dns?.cache_capacity;
    cacheCapacityError = '';
  });

  function commitCacheCapacityInput(raw) {
    const text = String(raw ?? '').trim();
    if (!text) {
      cacheCapacityError = '';
      onCommit(withDnsCacheCapacity(baseDns(), ''));
      return;
    }
    if (!/^[0-9]+$/.test(text)) {
      cacheCapacityError = 'cache_capacity 必须为非负整数';
      return;
    }
    cacheCapacityError = '';
    onCommit(withDnsCacheCapacity(baseDns(), text));
  }

  const TONE_CLASS = {
    server: 'text-slate-800 font-medium bg-slate-100 border-slate-300',
    reject: 'text-rose-700 font-medium bg-rose-50 border-rose-200',
    predefined: 'text-amber-700 font-medium bg-amber-50 border-amber-200',
    missing: 'text-rose-700 bg-rose-50 border-rose-200',
    other: 'text-slate-700 bg-white border-slate-200',
    none: 'text-slate-500 bg-white border-slate-200',
  };

  const TYPE_LABEL = {
    https: 'https (DoH)',
    h3: 'h3 (HTTP/3)',
    tls: 'tls (DoT)',
    quic: 'quic (DoQ)',
    tcp: 'tcp',
    udp: 'udp',
    local: 'local (本地)',
    hosts: 'hosts (静态表)',
    dhcp: 'dhcp',
    fakeip: 'fakeip',
    tailscale: 'tailscale',
    resolved: 'resolved',
  };

  const dnsMatchFields = matchFieldsFor('dns');

  const getServerKey = createStableKeyResolver('dns_server');
  const getRuleKey = createStableKeyResolver('dns_rule');
  const reducedMotion = prefersReducedMotion();

  let effectiveDns = $derived(isDerived ? (baseContent?.dns ?? dns) : dns);
  let servers = $derived(Array.isArray(effectiveDns?.servers) ? effectiveDns.servers : []);
  let rules = $derived(Array.isArray(dns?.rules) ? dns.rules : []);
  let dnsOverlay = $derived(readDnsOverlay(overlay));
  let prependRules = $derived(dnsOverlay.rules.prepend);
  let appendRules = $derived(dnsOverlay.rules.append);
  let staleSuppressions = $derived(
    isDerived ? findStaleSuppressions(overlay, 'dns', baseContent) : [],
  );

  let derivedRows = $derived(isDerived ? buildDerivedRuleRows(overlay, baseContent, 'dns') : []);

  let serverTags = $derived(servers.map((server) => (server?.tag ? String(server.tag) : '')));
  let namedServerTags = $derived(serverTags.filter(Boolean));
  let duplicatedTags = $derived(new Set(duplicateServerTags(servers)));
  let strategies = $derived(strategyOptions(effectiveDns?.strategy || ''));
  let drawerTitle = $derived.by(() => {
    if (!drawer) return '';
    if (drawer.kind === 'server') {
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
      mode: 'create',
      index: -1,
      draft: createNewServerDraft(serverTags),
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

  async function removeServer(index) {
    const server = servers[index];
    const serverTag = server?.tag || '';
    const refs = findRulesUsingDnsServer(
      serverTag,
      templateContent || store.selectedTemplate?.content || { dns: baseDns() },
    );
    const impacts =
      refs.length > 0
        ? {
            title: '受影响的 DNS 项',
            items: refs,
            warning: '删除后可能导致 DNS 查询失败！',
          }
        : null;
    const ok = await store.confirm({
      title: '删除 DNS 服务器',
      message: `确定删除 DNS 服务器「${serverTag || '此服务器'}」吗？`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    onCommit(withDnsServers(baseDns(), removeRule(servers, index)));
    if (drawer?.kind === 'server' && drawer.mode === 'edit') forceCancelDrawer();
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

  function typeLabel(type) {
    return TYPE_LABEL[type] || type || 'https';
  }
</script>

<div class="space-y-4">
  <fieldset disabled={isDerived} class="min-w-0 border-0 p-0 m-0">
    <div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
      <div class="flex items-center justify-between border-b border-slate-200 pb-3 gap-3">
        <div>
          <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5">
            <Radio size={15} class="text-slate-500" aria-hidden="true" />
            <span>上游 DNS 服务器</span>
            {#if isDerived}
              <span
                class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-slate-100 border-slate-200 text-slate-600"
              >
                继承
              </span>
            {/if}
          </h3>
          <span class="text-xs text-slate-500">
            {isDerived
              ? '由基础模板继承（只读）；当前支持在下方对 DNS 分流规则进行增量叠加'
              : '配置协议、上游地址、出站 detour 和域名解析'}
          </span>
        </div>
        <button type="button" onclick={openServerCreate} class="btn btn-secondary shrink-0">
          <Plus size={13} aria-hidden="true" />
          <span>添加 DNS 服务器</span>
        </button>
      </div>

      <div class="border border-slate-200 rounded-lg overflow-hidden bg-slate-50">
        <div
          class="hidden md:flex items-center gap-3 px-3 py-2 bg-slate-50 border-b border-slate-200 text-[11px] text-slate-500"
        >
          <span class="w-36 shrink-0">标签</span>
          <span class="w-28 shrink-0">协议</span>
          <span class="flex-1 min-w-0">地址</span>
          <span class="w-36 shrink-0">Detour</span>
          <span class="w-40 shrink-0">域名解析</span>
          <span class="w-10 shrink-0 text-right">操作</span>
        </div>
        {#if servers.length === 0}
          <div class="py-8 text-center text-xs text-slate-500">还没有 DNS 服务器</div>
        {/if}
        <div class="divide-y divide-slate-200">
          {#each servers as server, index (getServerKey(server, index))}
            {@const resolverState = resolverIssue(server, namedServerTags)}
            {@const detourMissing = missingTag(server?.detour, outboundTags)}
            {@const serverType = server?.type || 'https'}
            {@const usesAddress = serverUsesAddress(serverType)}
            {@const invalidServerField =
              !usesAddress &&
              ((server?.server != null && String(server.server).trim() !== '') ||
                server?.server_port != null)}
            {@const displayAddress = usesAddress
              ? server?.server
                ? `${server.server}${server.server_port ? ':' + server.server_port : ''}${server.path || ''}`
                : '无地址'
              : serverType === 'fakeip'
                ? server?.inet4_range || server?.inet6_range || 'fakeip'
                : serverType === 'dhcp'
                  ? server?.interface || 'auto'
                  : '无地址'}
            {@const domainResolverLabel =
              typeof server?.domain_resolver === 'string'
                ? server.domain_resolver
                : server?.domain_resolver?.server || ''}
            <div
              class="group flex items-center gap-3 px-3 py-2.5 bg-white hover:bg-slate-50 transition-colors"
            >
              <button
                type="button"
                aria-label="编辑此 DNS 服务器"
                class="flex-1 min-w-0 grid grid-cols-2 md:flex md:items-center gap-x-3 gap-y-1 text-left cursor-pointer bg-transparent border-0 p-0"
                onclick={() => openServerEdit(index)}
              >
                <span class="w-full md:w-36 md:shrink-0 min-w-0">
                  <span
                    class="block truncate font-mono text-xs font-semibold text-slate-900 group-hover:text-brand-600 transition-colors"
                    >{server?.tag || '未命名'}</span
                  >
                  {#if server?.tag && duplicatedTags.has(server.tag)}
                    <span class="text-[10px] text-amber-700">标签重复</span>
                  {/if}
                </span>
                <span class="font-mono text-[11px] text-slate-700 md:w-28 md:shrink-0"
                  >{server?.type || 'https'}</span
                >
                <span class="col-span-2 md:col-span-1 md:flex-1 min-w-0">
                  <span class="block truncate font-mono text-xs text-slate-700"
                    >{displayAddress}</span
                  >
                  {#if invalidServerField}
                    <span class="text-[10px] text-amber-700"
                      >不支持 server 字段（编辑保存后可清理）</span
                    >
                  {/if}
                </span>
                <span class="min-w-0 md:w-36 md:shrink-0">
                  <span class="block truncate font-mono text-xs text-slate-700"
                    >{server?.detour || '无'}</span
                  >
                  {#if detourMissing}
                    <span class="text-[10px] text-amber-700">未定义</span>
                  {/if}
                </span>
                <span class="min-w-0 md:w-40 md:shrink-0">
                  <span class="block truncate font-mono text-xs text-slate-700"
                    >{domainResolverLabel || '无'}</span
                  >
                  {#if resolverState === 'self'}
                    <span class="text-[10px] text-amber-700">指向自身</span>
                  {:else if resolverState === 'missing'}
                    <span class="text-[10px] text-amber-700">未定义</span>
                  {/if}
                </span>
              </button>
              <div class="w-10 flex items-center justify-end shrink-0">
                <ActionMenu
                  ariaLabel="操作 DNS 服务器 {server?.tag || index + 1}"
                  items={[
                    {
                      label: '编辑',
                      icon: Pencil,
                      onclick: () => openServerEdit(index),
                    },
                    {
                      label: '删除服务器',
                      icon: Trash2,
                      danger: true,
                      dividerBefore: true,
                      onclick: () => removeServer(index),
                    },
                  ]}
                />
              </div>
            </div>
          {/each}
        </div>
      </div>
    </div>
  </fieldset>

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

    {#if isDerived && staleSuppressions.length > 0}
      <div
        aria-live="polite"
        class="rounded-lg border border-amber-200 bg-amber-50 p-3 flex flex-col sm:flex-row sm:items-start justify-between gap-2.5 text-xs text-amber-800"
      >
        <div class="space-y-1 min-w-0">
          <div class="font-semibold flex items-center gap-1.5">
            <AlertTriangle size={14} class="shrink-0" aria-hidden="true" />
            <span>失效屏蔽项：基础模板已修改或移除以下 {staleSuppressions.length} 条 DNS 规则</span>
          </div>
          <ul class="list-disc pl-5 space-y-0.5 font-mono text-[11px] text-amber-800">
            {#each staleSuppressions as staleRule}
              {@const staleSummary = summarizeDnsRule(staleRule)}
              <li>
                {staleSummary.conditionsText || '无匹配条件'} → {staleSummary.resultText || '默认'}
              </li>
            {/each}
          </ul>
        </div>
        <button
          type="button"
          onclick={() => onCommitOverlay(clearStaleSuppressions(overlay, 'dns', baseContent))}
          class="btn btn-secondary shrink-0"
        >
          <Trash2 size={12} aria-hidden="true" />
          <span>一键清理失效屏蔽项</span>
        </button>
      </div>
    {/if}

    <fieldset
      disabled={isDerived}
      class="bg-slate-50 border border-slate-200 rounded-lg px-3.5 py-2 flex flex-wrap items-center gap-x-5 gap-y-2 text-xs m-0"
    >
      {#if isDerived}
        <span
          class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-slate-100 border-slate-200 text-slate-600"
        >
          继承
        </span>
      {/if}
      <label class="flex items-center gap-2 text-slate-500">
        <span class="text-slate-500">解析策略</span>
        <select
          name="dnsStrategy"
          class="bg-white border border-slate-200 rounded px-2 py-0.5 text-xs font-mono text-slate-800 cursor-pointer"
          value={effectiveDns?.strategy || ''}
          onchange={(event) => onCommit(withDnsStrategy(baseDns(), event.currentTarget.value))}
        >
          <option value="">(未设置)</option>
          {#each strategies as option}
            <option value={option.value}
              >{option.known ? option.label : `${option.label}（未识别）`}</option
            >
          {/each}
        </select>
      </label>
      {#each DNS_FLAGS as flag}
        <label class="flex items-center gap-2 text-slate-700 cursor-pointer select-none">
          <input
            type="checkbox"
            name="dnsFlag-{flag.key}"
            class="rounded border-slate-300 bg-white text-slate-700 focus:ring-0 focus:ring-offset-0 cursor-pointer"
            checked={effectiveDns?.[flag.key] === true}
            onchange={(event) =>
              onCommit(withDnsFlag(baseDns(), flag.key, event.currentTarget.checked))}
          />
          <span>{flag.label}</span>
        </label>
      {/each}
      <label class="flex items-center gap-1.5 text-slate-500">
        <span class="text-slate-500">全局 client_subnet</span>
        <input
          type="text"
          name="dnsGlobalClientSubnet"
          autocomplete="off"
          spellcheck="false"
          placeholder="可选 IP/CIDR…"
          value={effectiveDns?.client_subnet || ''}
          onchange={(event) => onCommit(withDnsClientSubnet(baseDns(), event.currentTarget.value))}
          class="field w-32 px-2 py-0.5 text-xs font-mono"
        />
      </label>
      <div class="flex flex-col gap-0.5">
        <label class="flex items-center gap-1.5 text-slate-500">
          <span class="text-slate-500">cache_capacity</span>
          <input
            type="number"
            name="dnsCacheCapacity"
            inputmode="numeric"
            placeholder="默认…"
            value={effectiveDns?.cache_capacity ?? ''}
            onchange={(event) => commitCacheCapacityInput(event.currentTarget.value)}
            class="field w-24 px-2 py-0.5 text-xs font-mono {cacheCapacityError
              ? 'border-rose-600'
              : ''}"
          />
        </label>
        {#if cacheCapacityError}
          <span aria-live="polite" class="text-[10px] text-rose-700">{cacheCapacityError}</span>
        {/if}
      </div>
    </fieldset>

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
          {#if derivedRows.length === 0}
            <div class="py-10 text-center text-xs text-slate-500">
              当前既无继承 DNS 规则也无增量规则，可点击上方「+ 前置规则」或「+ 追加规则」添加
            </div>
          {/if}
          {#each derivedRows as row (row.rowKey)}
            {@const summary = summarizeDnsRule(row.rule)}
            {@const missing = findUndefinedRuleTags(row.rule, ruleTags)}
            {@const missingServer =
              summary.resultKind === 'server' ? missingTag(summary.server, namedServerTags) : ''}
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
              class="group relative flex items-center gap-3 px-3 py-2.5 transition-colors {isBaseRow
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
              <div class="w-14 flex items-center justify-center gap-1.5 shrink-0 text-slate-500">
                {#if !isBaseRow}
                  <button
                    type="button"
                    draggable="true"
                    title="拖动排序"
                    aria-label="拖动排序"
                    class="text-slate-400 group-hover:text-slate-700 hover:!text-slate-800 cursor-grab active:cursor-grabbing p-0.5 bg-transparent border-0"
                    ondragstart={(event) => onDragStart(event, row.zoneIndex, row.zone)}
                    ondragend={onDragEnd}
                  >
                    <GripVertical size={13} aria-hidden="true" />
                  </button>
                {/if}
                <span class="font-mono tabular-nums text-[11px] text-slate-500">
                  {row.execNumber != null ? String(row.execNumber).padStart(2, '0') : '—'}
                </span>
              </div>

              {#if isBaseRow}
                <div
                  class="flex-1 min-w-0 flex items-center gap-3 py-0.5 {row.suppressed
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
                      class="font-mono text-xs text-slate-700 break-words {row.suppressed
                        ? 'line-through'
                        : ''}"
                    >
                      {#if summary.conditionsText}
                        <span>{summary.conditionsText}</span>
                      {:else}
                        <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
                      {/if}
                    </div>
                  </div>
                  <div class="w-48 shrink-0 flex items-center gap-2">
                    <span class="text-slate-400 shrink-0">→</span>
                    {#if summary.resultText}
                      <span
                        class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border font-mono {TONE_CLASS[
                          missingServer ? 'missing' : dnsResultTone(summary)
                        ] || TONE_CLASS.none}"
                      >
                        <span class="truncate max-w-[140px]">
                          {missingServer ? `${summary.resultText}（未定义）` : summary.resultText}
                        </span>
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
                      onclick={() => onCommitOverlay(unsuppressBaseRule(overlay, 'dns', row.rule))}
                      class="btn btn-secondary text-[11px] px-2 py-1"
                    >
                      <RotateCcw size={12} aria-hidden="true" />
                      <span>取消屏蔽</span>
                    </button>
                  {:else}
                    <button
                      type="button"
                      onclick={() => onCommitOverlay(suppressBaseRule(overlay, 'dns', row.rule))}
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
                  class="flex-1 min-w-0 flex items-center gap-3 py-0.5 text-left cursor-pointer bg-transparent border-0"
                  onclick={() => openRuleEdit(row.zoneIndex, row.zone)}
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
                        <span class="truncate max-w-[140px]">
                          {missingServer ? `${summary.resultText}（未定义）` : summary.resultText}
                        </span>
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
                      : '追加'} DNS 规则"
                    items={[
                      {
                        label: '编辑规则',
                        icon: Pencil,
                        onclick: () => openRuleEdit(row.zoneIndex, row.zone),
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
          {#if isDerived}
            <span
              class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-slate-100 border-slate-200 text-slate-600"
            >
              继承
            </span>
          {/if}
          <span class="text-slate-500 text-[11px] hidden sm:inline"
            >未命中上方任何规则时使用的 DNS 服务器</span
          >
        </div>
        <div class="md:w-48 shrink-0 flex items-center gap-2">
          <span class="text-slate-400 shrink-0" aria-hidden="true">→</span>
          <select
            name="dnsFinal"
            aria-label="兜底 DNS 服务器"
            disabled={isDerived}
            class="bg-white border border-slate-200 rounded px-2.5 py-1 text-xs font-mono cursor-pointer {missingTag(
              effectiveDns?.final,
              namedServerTags,
            )
              ? 'text-rose-700'
              : 'text-slate-800'}"
            value={effectiveDns?.final || ''}
            onchange={(event) => onCommit(withDnsFinal(baseDns(), event.currentTarget.value))}
          >
            <option value="">(未设置)</option>
            {#each tagOptions(namedServerTags, effectiveDns?.final || '') as option}
              <option value={option.value}
                >{option.defined ? option.value : `${option.value}（未定义）`}</option
              >
            {/each}
          </select>
        </div>
        <div class="hidden md:block {isDerived ? 'md:w-32' : 'md:w-56'} shrink-0"></div>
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
      <label class="block space-y-1">
        <span class="text-xs text-slate-700">标签</span>
        <input
          type="text"
          name="dnsServerTag"
          autocomplete="off"
          spellcheck="false"
          bind:value={drawer.draft.tag}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-900"
        />
      </label>
      <label class="block space-y-1">
        <span class="text-xs text-slate-700">协议</span>
        <select
          name="dnsServerType"
          value={drawer.draft.type}
          onchange={(event) => {
            drawer.draft = selectServerType(cloneData(drawer.draft), event.currentTarget.value);
          }}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
        >
          {#each serverTypeOptions(drawer.draft.type) as option}
            <option value={option.value}
              >{option.known ? typeLabel(option.value) : `${option.value}（未识别）`}</option
            >
          {/each}
        </select>
      </label>
      {#if ADDRESS_REQUIRED_SERVER_TYPES.has(drawer.draft.type)}
        <div class="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
          <label class="block space-y-1 sm:col-span-2">
            <span class="text-xs text-slate-700">服务器地址 (server)</span>
            <input
              type="text"
              name="dnsServerAddress"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.server}
              placeholder="如 1.1.1.1 或 dns.google…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-700">端口 (可选)</span>
            <input
              type="text"
              name="dnsServerPort"
              inputmode="numeric"
              autocomplete="off"
              bind:value={drawer.draft.serverPort}
              placeholder="默认…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            />
          </label>
        </div>
      {/if}
      {#if drawer.draft.type === 'https' || drawer.draft.type === 'h3'}
        <label class="block space-y-1">
          <span class="text-xs text-slate-700">DoH 路径 (path，可选)</span>
          <input
            type="text"
            name="dnsServerPath"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.path}
            placeholder="/dns-query…"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
          />
        </label>
      {:else if drawer.draft.type === 'dhcp'}
        <label class="block space-y-1">
          <span class="text-xs text-slate-700">网络接口 (interface，可选)</span>
          <input
            type="text"
            name="dnsServerInterface"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.interfaceName}
            placeholder="留空自动检测…"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
          />
        </label>
      {:else if drawer.draft.type === 'fakeip'}
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <label class="block space-y-1">
            <span class="text-xs text-slate-700">IPv4 网段 (inet4_range)</span>
            <input
              type="text"
              name="dnsServerInet4Range"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.inet4Range}
              placeholder="198.18.0.0/15…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-700">IPv6 网段 (inet6_range)</span>
            <input
              type="text"
              name="dnsServerInet6Range"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.inet6Range}
              placeholder="fc00::/18…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            />
          </label>
        </div>
      {/if}
      <label class="block space-y-1">
        <span class="text-xs text-slate-700">Detour</span>
        <select
          name="dnsServerDetour"
          bind:value={drawer.draft.detour}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
        >
          <option value="">(无)</option>
          {#each tagOptions(outboundTags, drawer.draft.detour) as option}
            <option value={option.value}
              >{option.defined ? option.value : `${option.value}（未定义）`}</option
            >
          {/each}
        </select>
      </label>
      <label class="block space-y-1">
        <span class="text-xs text-slate-700">域名解析</span>
        <select
          name="dnsServerDomainResolver"
          bind:value={drawer.draft.domainResolver}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
        >
          <option value="">(无)</option>
          {#each resolverOptions(namedServerTags, drawer.draft.tag, drawer.draft.domainResolver) as option}
            <option value={option.value}>
              {option.self
                ? `${option.value}（指向自身）`
                : option.defined
                  ? option.value
                  : `${option.value}（未定义）`}
            </option>
          {/each}
        </select>
      </label>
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
