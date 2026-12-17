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
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { createStableKeyResolver, prefersReducedMotion } from '../data/listUtils.js';
  import RuleConditionsEditor from '../components/RuleConditionsEditor.svelte';
  import { store } from '../data/store.svelte.js';
  import Drawer from '../components/Drawer.svelte';
  import Radio from 'lucide-svelte/icons/radio';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import GripVertical from 'lucide-svelte/icons/grip-vertical';
  import Pencil from 'lucide-svelte/icons/pencil';

  let {
    dns = null,
    outboundTags = [],
    ruleTags = [],
    templateContent = null,
    onCommit = () => {},
  } = $props();

  let drawer = $state(null);
  let dragFrom = $state(-1);
  let dragOver = $state(-1);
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
    server: 'text-slate-200 font-medium bg-slate-800 border-slate-600',
    reject: 'text-rose-400 font-medium bg-rose-950/40 border-rose-800/50',
    predefined: 'text-amber-300 font-medium bg-amber-950/40 border-amber-800/50',
    missing: 'text-rose-400 bg-rose-950/40 border-rose-800/50',
    other: 'text-slate-300 bg-slate-900/80 border-slate-800',
    none: 'text-slate-500 bg-slate-900/80 border-slate-800',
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

  let servers = $derived(Array.isArray(dns?.servers) ? dns.servers : []);
  let rules = $derived(Array.isArray(dns?.rules) ? dns.rules : []);
  let serverTags = $derived(servers.map((server) => (server?.tag ? String(server.tag) : '')));
  let namedServerTags = $derived(serverTags.filter(Boolean));
  let duplicatedTags = $derived(new Set(duplicateServerTags(servers)));
  let strategies = $derived(strategyOptions(dns?.strategy || ''));
  let drawerTitle = $derived.by(() => {
    if (!drawer) return '';
    if (drawer.kind === 'server') {
      return drawer.mode === 'create' ? '新建 DNS 服务器' : '编辑 DNS 服务器';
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

  function openRuleEdit(index) {
    const source = rules[index];
    drawer = {
      kind: 'rule',
      mode: 'edit',
      index,
      draft: createDnsRuleDraft(source ? cloneData(source) : {}),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openRuleCreate() {
    drawer = {
      kind: 'rule',
      mode: 'create',
      index: -1,
      draft: createNewDnsRuleDraft(preferredDnsServer(baseDns())),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openLogicalRuleCreate() {
    drawer = {
      kind: 'rule',
      mode: 'create',
      index: -1,
      draft: createNewLogicalDnsRuleDraft(preferredDnsServer(baseDns())),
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

  function move(index, direction) {
    commitRules(moveRule([...rules], index, direction));
  }

  async function removeAt(index) {
    const ok = await store.confirm({
      title: '删除 DNS 分流规则',
      message: `确定删除第 ${index + 1} 条 DNS 分流规则吗？`,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    commitRules(removeRule([...rules], index));
    if (drawer?.kind === 'rule' && drawer.mode === 'edit') forceCancelDrawer();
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
    if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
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
  <div class="surface-card p-4 space-y-3">
    <div
      class="flex flex-col sm:flex-row sm:items-center justify-between border-b border-[#32302c] pb-3 gap-3"
    >
      <div>
        <h3 class="text-sm font-semibold text-slate-100 flex items-center gap-1.5">
          <Radio size={15} class="text-slate-400" aria-hidden="true" />
          <span>上游 DNS 服务器</span>
        </h3>
        <span class="text-xs text-slate-400">配置协议、上游地址、出站 detour 和域名解析</span>
      </div>
      <button
        type="button"
        onclick={openServerCreate}
        class="btn btn-secondary btn-cta btn-row shrink-0 self-start sm:self-auto"
      >
        <Plus size={13} aria-hidden="true" />
        <span>添加 DNS 服务器</span>
      </button>
    </div>

    <div class="surface-well overflow-hidden">
      <div
        class="hidden md:flex items-center gap-3 px-3 py-2 bg-[#1b1d1f] border-b border-[#32302c] text-[11px] text-slate-400"
      >
        <span class="w-36 shrink-0">标签</span>
        <span class="w-24 shrink-0">协议</span>
        <span class="flex-1 min-w-0">地址</span>
        <span class="w-32 shrink-0">Detour</span>
        <span class="w-36 shrink-0">域名解析</span>
        <span class="w-32 shrink-0 text-right">操作</span>
      </div>
      {#if servers.length === 0}
        <div class="py-8 text-center text-xs text-slate-400">还没有 DNS 服务器</div>
      {/if}
      <div class="divide-y divide-[#2a2c2f]">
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
            class="flex flex-col sm:flex-row sm:items-center gap-2.5 sm:gap-3 px-3 py-2.5 hover:bg-[#242628] transition-colors"
          >
            <button
              type="button"
              class="flex-1 min-w-0 grid grid-cols-2 md:flex md:items-center gap-x-3 gap-y-1.5 text-left cursor-pointer bg-transparent border-0 p-0"
              onclick={() => openServerEdit(index)}
            >
              <span class="w-full md:w-36 md:shrink-0 min-w-0">
                <span class="block truncate font-mono text-xs font-semibold text-slate-50"
                  >{server?.tag || '未命名'}</span
                >
                {#if server?.tag && duplicatedTags.has(server.tag)}
                  <span class="text-[10px] text-amber-300">标签重复</span>
                {/if}
              </span>
              <span
                class="font-mono text-[11px] text-slate-200 md:w-24 md:shrink-0 text-right md:text-left"
                >{server?.type || 'https'}</span
              >
              <span class="col-span-2 md:col-span-1 md:flex-1 min-w-0">
                <span class="block truncate font-mono text-xs text-slate-300">{displayAddress}</span
                >
                {#if invalidServerField}
                  <span class="text-[10px] text-amber-300"
                    >不支持 server 字段（编辑保存后可清理）</span
                  >
                {/if}
              </span>
              <span class="min-w-0 md:w-32 md:shrink-0 flex items-center gap-1 md:block">
                <span class="md:hidden text-[10px] text-slate-500 font-sans shrink-0">Detour:</span>
                <span class="block truncate font-mono text-xs text-slate-300"
                  >{server?.detour || '无'}</span
                >
                {#if detourMissing}
                  <span class="text-[10px] text-amber-300">未定义</span>
                {/if}
              </span>
              <span class="min-w-0 md:w-36 md:shrink-0 flex items-center gap-1 md:block">
                <span class="md:hidden text-[10px] text-slate-500 font-sans shrink-0">解析:</span>
                <span class="block truncate font-mono text-xs text-slate-300"
                  >{domainResolverLabel || '无'}</span
                >
                {#if resolverState === 'self'}
                  <span class="text-[10px] text-amber-300">指向自身</span>
                {:else if resolverState === 'missing'}
                  <span class="text-[10px] text-amber-300">未定义</span>
                {/if}
              </span>
            </button>
            <div class="flex items-center justify-end gap-1.5 shrink-0">
              <button
                type="button"
                title="编辑此 DNS 服务器"
                aria-label="编辑此 DNS 服务器"
                onclick={() => openServerEdit(index)}
                class="btn btn-secondary btn-row"
              >
                <Pencil size={12} aria-hidden="true" />
                <span>编辑</span>
              </button>
              <button
                type="button"
                title="删除此 DNS 服务器"
                aria-label="删除此 DNS 服务器"
                onclick={() => removeServer(index)}
                class="btn btn-secondary btn-danger btn-row"
              >
                <Trash2 size={12} aria-hidden="true" />
                <span>删除</span>
              </button>
            </div>
          </div>
        {/each}
      </div>
    </div>
  </div>

  <div class="surface-card p-4 space-y-3.5">
    <div
      class="flex flex-col sm:flex-row sm:items-center justify-between border-b border-[#32302c] pb-3 gap-3"
    >
      <div>
        <h3 class="text-sm font-semibold text-slate-100">DNS 分流规则</h3>
        <span class="text-xs text-slate-400"
          >从上到下逐条评估 DNS 查询，首条匹配即使用对应解析结果</span
        >
      </div>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <button type="button" onclick={openLogicalRuleCreate} class="btn btn-secondary btn-row">
          <Plus size={13} aria-hidden="true" />
          <span>新建逻辑规则</span>
        </button>
        <button type="button" onclick={openRuleCreate} class="btn btn-secondary btn-cta btn-row">
          <Plus size={13} aria-hidden="true" />
          <span>添加 DNS 规则</span>
        </button>
      </div>
    </div>

    <div class="surface-well px-3.5 py-2.5 flex flex-wrap items-center gap-x-5 gap-y-2 text-xs">
      <label class="flex items-center gap-2 text-slate-400">
        <span class="text-slate-400">解析策略</span>
        <select
          name="dnsStrategy"
          class="field px-2 py-0.5 text-xs font-mono text-slate-200 cursor-pointer"
          value={dns?.strategy || ''}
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
        <label class="flex items-center gap-2 text-slate-300 cursor-pointer select-none">
          <input
            type="checkbox"
            name="dnsFlag-{flag.key}"
            checked={dns?.[flag.key] === true}
            onchange={(event) =>
              onCommit(withDnsFlag(baseDns(), flag.key, event.currentTarget.checked))}
          />
          <span>{flag.label}</span>
        </label>
      {/each}
      <label class="flex items-center gap-1.5 text-slate-400">
        <span class="text-slate-400">全局 client_subnet</span>
        <input
          type="text"
          name="dnsGlobalClientSubnet"
          autocomplete="off"
          spellcheck="false"
          placeholder="可选 IP/CIDR…"
          value={dns?.client_subnet || ''}
          onchange={(event) => onCommit(withDnsClientSubnet(baseDns(), event.currentTarget.value))}
          class="field w-32 px-2 py-0.5 text-xs font-mono"
        />
      </label>
      <div class="flex flex-col gap-0.5">
        <label class="flex items-center gap-1.5 text-slate-400">
          <span class="text-slate-400">cache_capacity</span>
          <input
            type="number"
            name="dnsCacheCapacity"
            inputmode="numeric"
            placeholder="默认…"
            value={dns?.cache_capacity ?? ''}
            onchange={(event) => commitCacheCapacityInput(event.currentTarget.value)}
            class="field w-24 px-2 py-0.5 text-xs font-mono {cacheCapacityError
              ? 'border-rose-600'
              : ''}"
          />
        </label>
        {#if cacheCapacityError}
          <span aria-live="polite" class="text-[10px] text-rose-400">{cacheCapacityError}</span>
        {/if}
      </div>
    </div>

    <div class="surface-well overflow-hidden">
      <div
        class="hidden md:flex items-center gap-3 px-3 py-2 bg-[#1b1d1f] border-b border-[#32302c] text-[11px] text-slate-400"
      >
        <span class="w-14 text-center shrink-0">序号</span>
        <span class="flex-1 min-w-0">匹配规则</span>
        <span class="w-44 shrink-0 pl-5">解析结果</span>
        <span class="w-[244px] text-right shrink-0 pr-1">操作</span>
      </div>
      <div class="divide-y divide-[#2a2c2f]" role="list">
        {#if rules.length === 0}
          <div class="py-10 text-center text-xs text-slate-400">还没有 DNS 规则</div>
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
            class="group relative flex flex-col md:flex-row md:items-center gap-2 md:gap-3 px-3 py-2 transition-colors {isDragging
              ? 'opacity-25 bg-[#242628]'
              : isOver
                ? 'bg-[#2c2e31] ring-1 ring-slate-400/70 z-10'
                : 'hover:bg-[#242628]'}"
            ondragover={(event) => onDragOver(event, rIdx)}
            ondrop={(event) => onDrop(event, rIdx)}
          >
            <div class="flex items-start md:items-center gap-2 md:gap-3 min-w-0 w-full md:contents">
              <div
                class="w-12 md:w-14 flex items-center justify-start md:justify-center gap-1 md:gap-1.5 shrink-0 text-slate-500 pt-0.5 md:pt-0"
              >
                <button
                  type="button"
                  draggable="true"
                  title="拖动排序"
                  aria-label="拖动排序"
                  class="text-slate-600 group-hover:text-slate-300 hover:!text-slate-200 cursor-grab active:cursor-grabbing p-0.5 bg-transparent border-0"
                  ondragstart={(event) => onDragStart(event, rIdx)}
                  ondragend={onDragEnd}
                >
                  <GripVertical size={13} aria-hidden="true" />
                </button>
                <span class="font-mono tabular-nums text-[11px] text-slate-400"
                  >{String(rIdx + 1).padStart(2, '0')}</span
                >
              </div>
              <button
                type="button"
                class="flex-1 min-w-0 py-0.5 text-left cursor-pointer bg-transparent border-0"
                onclick={() => openRuleEdit(rIdx)}
              >
                <div class="font-mono text-xs text-slate-200 break-words">
                  {#if summary.conditionsText}
                    <span>{summary.conditionsText}</span>
                  {:else}
                    <span class="text-slate-500 italic font-sans text-xs">无匹配条件</span>
                  {/if}
                </div>
                {#if summary.unknown || missing.length > 0}
                  <div class="flex flex-wrap items-center gap-2 mt-1 text-[10px]">
                    {#if summary.unknown}
                      <span class="surface-chip text-slate-300 px-1.5 py-0.5">另含未识别字段</span>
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
            <div
              class="flex items-center justify-between pl-7 md:pl-0 w-full md:contents gap-2 min-w-0"
            >
              <button
                type="button"
                class="flex md:w-44 shrink-0 items-center gap-1.5 text-left cursor-pointer bg-transparent border-0"
                onclick={() => openRuleEdit(rIdx)}
              >
                <span class="text-slate-600 shrink-0">→</span>
                {#if summary.resultText}
                  <span
                    class="inline-flex items-center px-2 py-0.5 rounded text-[11px] border font-mono {TONE_CLASS[
                      missingServer ? 'missing' : dnsResultTone(summary)
                    ] || TONE_CLASS.none}"
                  >
                    <span class="truncate max-w-[160px] md:max-w-[130px]"
                      >{missingServer
                        ? `${summary.resultText}（未定义）`
                        : summary.resultText}</span
                    >
                  </span>
                {:else}
                  <span class="text-slate-600 text-xs">未指定</span>
                {/if}
              </button>
              <div
                class="flex md:w-[244px] shrink-0 flex-wrap md:flex-nowrap items-center justify-end gap-1"
              >
                <button
                  type="button"
                  title="编辑此规则"
                  aria-label="编辑此规则"
                  onclick={() => openRuleEdit(rIdx)}
                  class="btn btn-secondary btn-row"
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
                  class="btn btn-secondary btn-row disabled:opacity-30"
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
                  class="btn btn-secondary btn-row disabled:opacity-30"
                >
                  <ArrowDown size={12} aria-hidden="true" />
                  <span>下移</span>
                </button>
                <button
                  type="button"
                  title="删除此规则"
                  aria-label="删除此规则"
                  onclick={() => removeAt(rIdx)}
                  class="btn btn-secondary btn-danger btn-row"
                >
                  <Trash2 size={12} aria-hidden="true" />
                  <span>删除</span>
                </button>
              </div>
            </div>
          </div>
        {/each}
      </div>
      <div
        class="flex flex-col md:flex-row md:items-center gap-2 md:gap-3 px-3 py-2.5 bg-[#1b1d1f] border-t border-dashed border-[#32302c] text-xs"
      >
        <div class="flex items-center gap-2 flex-1 min-w-0">
          <div
            class="w-14 flex items-center justify-start md:justify-center shrink-0 text-slate-600"
            aria-hidden="true"
          >
            ↳
          </div>
          <div class="flex-1 min-w-0">
            <span class="text-slate-200 font-medium">兜底服务器</span>
            <span class="text-slate-400 text-[11px] ml-2 hidden sm:inline"
              >未命中上方任何规则时使用的 DNS 服务器</span
            >
          </div>
        </div>
        <div class="w-full md:w-44 shrink-0 flex items-center gap-2 pl-7 md:pl-0">
          <span class="text-slate-600 shrink-0" aria-hidden="true">→</span>
          <select
            name="dnsFinal"
            aria-label="兜底 DNS 服务器"
            class="field px-2.5 py-1 text-xs font-mono cursor-pointer {missingTag(
              dns?.final,
              namedServerTags,
            )
              ? 'text-rose-300'
              : 'text-slate-200'}"
            value={dns?.final || ''}
            onchange={(event) => onCommit(withDnsFinal(baseDns(), event.currentTarget.value))}
          >
            <option value="">(未设置)</option>
            {#each tagOptions(namedServerTags, dns?.final || '') as option}
              <option value={option.value}
                >{option.defined ? option.value : `${option.value}（未定义）`}</option
              >
            {/each}
          </select>
        </div>
        <div class="hidden md:block md:w-56 shrink-0"></div>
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
        <span class="text-xs text-slate-300">标签</span>
        <input
          type="text"
          name="dnsServerTag"
          autocomplete="off"
          spellcheck="false"
          bind:value={drawer.draft.tag}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-100"
        />
      </label>
      <label class="block space-y-1">
        <span class="text-xs text-slate-300">协议</span>
        <select
          name="dnsServerType"
          value={drawer.draft.type}
          onchange={(event) => {
            drawer.draft = selectServerType(cloneData(drawer.draft), event.currentTarget.value);
          }}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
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
            <span class="text-xs text-slate-300">服务器地址 (server)</span>
            <input
              type="text"
              name="dnsServerAddress"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.server}
              placeholder="如 1.1.1.1 或 dns.google…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">端口 (可选)</span>
            <input
              type="text"
              name="dnsServerPort"
              inputmode="numeric"
              autocomplete="off"
              bind:value={drawer.draft.serverPort}
              placeholder="默认…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
        </div>
      {/if}
      {#if drawer.draft.type === 'https' || drawer.draft.type === 'h3'}
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">DoH 路径 (path，可选)</span>
          <input
            type="text"
            name="dnsServerPath"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.path}
            placeholder="/dns-query…"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
      {:else if drawer.draft.type === 'dhcp'}
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">网络接口 (interface，可选)</span>
          <input
            type="text"
            name="dnsServerInterface"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.interfaceName}
            placeholder="留空自动检测…"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
      {:else if drawer.draft.type === 'fakeip'}
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">IPv4 网段 (inet4_range)</span>
            <input
              type="text"
              name="dnsServerInet4Range"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.inet4Range}
              placeholder="198.18.0.0/15…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">IPv6 网段 (inet6_range)</span>
            <input
              type="text"
              name="dnsServerInet6Range"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.inet6Range}
              placeholder="fc00::/18…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
        </div>
      {/if}
      <label class="block space-y-1">
        <span class="text-xs text-slate-300">Detour</span>
        <select
          name="dnsServerDetour"
          bind:value={drawer.draft.detour}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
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
        <span class="text-xs text-slate-300">域名解析</span>
        <select
          name="dnsServerDomainResolver"
          bind:value={drawer.draft.domainResolver}
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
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
    {:else if drawer.draft.logical}
      <textarea
        name="dnsLogicalRuleJson"
        aria-label="逻辑规则 JSON"
        bind:value={drawer.draft.rawText}
        spellcheck="false"
        class="w-full h-[28rem] bg-slate-950 border border-slate-800 rounded px-3 py-2 text-xs font-mono text-slate-200"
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
        <h5 class="text-xs font-medium text-slate-300">结果</h5>
        {#if drawer.draft.resultMode === 'other'}
          <p class="text-[11px] text-amber-300">当前是自定义动作，选择下面的结果会替换它。</p>
        {/if}
        <div class="flex flex-wrap rounded border border-slate-800 overflow-hidden">
          {#each DNS_RESULT_MODES as mode}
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
        {#if drawer.draft.resultMode === 'server'}
          <select
            name="dnsRuleServer"
            aria-label="解析 DNS 服务器"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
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
            <span class="text-xs text-slate-400">拒绝方式 (method，可选)</span>
            <select
              name="dnsRuleRejectMethod"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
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
            class="field w-full px-2 py-1.5 text-xs font-mono text-amber-200"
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

      <section class="rounded border border-slate-800/80 bg-slate-950/40 p-3 space-y-2.5">
        <h5 class="text-xs font-medium text-slate-300">规则选项 (sing-box 1.14)</h5>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5 text-xs">
          <label class="block space-y-1">
            <span class="text-slate-400">策略 (strategy)</span>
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
            <span class="text-slate-400">rewrite_ttl (秒)</span>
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
            <span class="text-slate-400">client_subnet</span>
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
          <label class="flex items-center gap-2 text-slate-300 pt-5 cursor-pointer">
            <input
              type="checkbox"
              name="dnsRuleDisableCache"
              bind:checked={drawer.draft.disableCache}
              class="rounded border-slate-700 bg-slate-900"
            />
            <span>禁用本条缓存 (disable_cache)</span>
          </label>
        </div>
      </section>
    {/if}

    {#if drawer.kind === 'server' || !drawer.draft.logical}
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
