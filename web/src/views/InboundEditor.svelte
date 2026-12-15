<script>
  import {
    ENDPOINT_TYPES,
    INBOUND_TYPES,
    TUN_STACKS,
    applyEndpointDraft,
    applyInboundDraft,
    createEndpointDraft,
    createInboundDraft,
    createNewEndpointDraft,
    createNewInboundDraft,
    duplicateTags,
    endpointDraftError,
    endpointFamily,
    inboundDraftError,
    inboundFamily,
    selectEndpointType,
    selectInboundType,
    summarizeEndpoint,
    summarizeInbound,
    typeOptions,
  } from '../data/inbounds.js';
  import { store } from '../data/store.svelte.js';
  import {
    TAG_NAMESPACES,
    findReferencesToOutbound,
    findRulesUsingInbound,
    validateTagValue,
  } from '../data/templateDocument.js';
  import { createStableKeyResolver } from '../data/listUtils.js';
  import Cable from 'lucide-svelte/icons/cable';
  import Waypoints from 'lucide-svelte/icons/waypoints';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Drawer from '../components/Drawer.svelte';

  const getInboundKey = createStableKeyResolver('inbound');
  const getEndpointKey = createStableKeyResolver('endpoint');

  let {
    inbounds = [],
    endpoints = [],
    outboundTags = [],
    templateContent = null,
    onCommitInbounds = () => {},
    onCommitEndpoints = () => {},
  } = $props();

  let drawer = $state(null);
  let initialDraftJson = $state('');

  let inboundItems = $derived(Array.isArray(inbounds) ? inbounds : []);
  let endpointItems = $derived(Array.isArray(endpoints) ? endpoints : []);
  let inboundDupes = $derived(new Set(duplicateTags(inboundItems)));
  let endpointDupes = $derived(new Set(duplicateTags(endpointItems)));
  let drawerTitle = $derived.by(() => {
    if (!drawer) return '';
    if (drawer.kind === 'inbound') return drawer.mode === 'create' ? '新建入站' : '编辑入站';
    return drawer.mode === 'create' ? '新建端点' : '编辑端点';
  });
  let drawerProblem = $derived.by(() => {
    if (!drawer) return '';
    const baseErr =
      drawer.kind === 'inbound'
        ? inboundDraftError(drawer.draft)
        : endpointDraftError(drawer.draft);
    if (baseErr) return baseErr;
    const isInbound = drawer.kind === 'inbound';
    const check = validateTagValue(
      templateContent ||
        store.selectedTemplate?.content || { inbounds: inboundItems, endpoints: endpointItems },
      {
        namespace: isInbound ? TAG_NAMESPACES.INBOUND : TAG_NAMESPACES.OUTBOUND,
        section: isInbound ? 'inbounds' : 'endpoints',
        index: drawer.mode === 'edit' ? drawer.index : -1,
        nextTag: drawer.draft.tag,
      },
    );
    return check.ok ? '' : check.error;
  });
  let drawerHint = $derived('');
  let inboundTypeChoices = $derived(
    drawer?.kind === 'inbound' ? typeOptions(INBOUND_TYPES, drawer.draft.type) : [],
  );
  let endpointTypeChoices = $derived(
    drawer?.kind === 'endpoint' ? typeOptions(ENDPOINT_TYPES, drawer.draft.type) : [],
  );

  function cloneData(value) {
    return $state.snapshot(value);
  }

  function openInboundEdit(index) {
    const source = inboundItems[index];
    drawer = {
      kind: 'inbound',
      mode: 'edit',
      index,
      draft: createInboundDraft(source ? cloneData(source) : {}),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openInboundCreate() {
    drawer = {
      kind: 'inbound',
      mode: 'create',
      index: -1,
      draft: createNewInboundDraft(inboundItems.map((item) => item?.tag).filter(Boolean)),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openEndpointEdit(index) {
    const source = endpointItems[index];
    drawer = {
      kind: 'endpoint',
      mode: 'edit',
      index,
      draft: createEndpointDraft(source ? cloneData(source) : {}),
    };
    initialDraftJson = JSON.stringify(drawer.draft);
  }

  function openEndpointCreate() {
    const occupied = Array.from(
      new Set([...outboundTags, ...endpointItems.map((item) => item?.tag).filter(Boolean)]),
    );
    drawer = {
      kind: 'endpoint',
      mode: 'create',
      index: -1,
      draft: createNewEndpointDraft(occupied),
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
    try {
      if (drawer.kind === 'inbound') {
        const item = applyInboundDraft(plain);
        const rename =
          drawer.mode === 'edit'
            ? {
                oldTag: String(inboundItems[drawer.index]?.tag || '').trim(),
                nextTag: String(item.tag || '').trim(),
              }
            : null;
        const next = inboundItems.slice();
        if (drawer.mode === 'create') next.push(item);
        else next[drawer.index] = item;
        drawer = null;
        onCommitInbounds(next, rename);
        return;
      }
      const item = applyEndpointDraft(plain);
      const rename =
        drawer.mode === 'edit'
          ? {
              oldTag: String(endpointItems[drawer.index]?.tag || '').trim(),
              nextTag: String(item.tag || '').trim(),
            }
          : null;
      const next = endpointItems.slice();
      if (drawer.mode === 'create') next.push(item);
      else next[drawer.index] = item;
      drawer = null;
      onCommitEndpoints(next, rename);
    } catch {
      return;
    }
  }

  async function removeInbound(index) {
    const inbound = inboundItems[index];
    const tag = inbound?.tag || '';
    const refs = findRulesUsingInbound(tag, templateContent || store.selectedTemplate?.content);
    const impacts =
      refs.length > 0
        ? {
            title: '受影响的分流规则',
            items: refs,
            warning: '删除后可能导致这些分流规则失效！',
          }
        : null;
    const ok = await store.confirm({
      title: '删除入站',
      message: `确定删除入站「${tag || '此入站'}」吗？`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    onCommitInbounds(inboundItems.filter((_, itemIndex) => itemIndex !== index));
    if (drawer?.kind === 'inbound' && drawer.mode === 'edit') forceCancelDrawer();
  }

  async function removeEndpoint(index) {
    const ep = endpointItems[index];
    const tag = ep?.tag || '';
    const refs = findReferencesToOutbound(tag, templateContent || store.selectedTemplate?.content);
    const impacts =
      refs.length > 0
        ? {
            title: '正在引用此端点的策略与规则',
            items: refs,
            warning: '删除后这些出站引用将无法通过模板校验！',
          }
        : null;
    const ok = await store.confirm({
      title: '删除端点',
      message: `确定删除端点「${tag || '此端点'}」吗？`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    onCommitEndpoints(endpointItems.filter((_, itemIndex) => itemIndex !== index));
    if (drawer?.kind === 'endpoint' && drawer.mode === 'edit') forceCancelDrawer();
  }

  function onInboundType(event) {
    const nextType = event.currentTarget.value;
    try {
      drawer.draft = selectInboundType(cloneData(drawer.draft), nextType);
    } catch {
      event.currentTarget.value = drawer.draft.type;
    }
  }

  function onEndpointType(event) {
    const nextType = event.currentTarget.value;
    try {
      drawer.draft = selectEndpointType(cloneData(drawer.draft), nextType);
    } catch {
      event.currentTarget.value = drawer.draft.type;
    }
  }
</script>

<div class="space-y-4">
  <div class="surface-card p-4 space-y-3">
    <div
      class="flex flex-col sm:flex-row sm:items-center justify-between border-b border-[#32302c] pb-3 gap-3"
    >
      <div>
        <h3 class="text-sm font-semibold text-slate-100 flex items-center gap-1.5">
          <Cable size={15} class="text-slate-400" aria-hidden="true" />
          <span>入站</span>
        </h3>
        <span class="text-xs text-slate-400">
          网关运行时会用 canto.toml 里的 mixed / tproxy / dns 入站替换模板入站。端点、日志和 Clash
          API 仍会进入运行配置。
        </span>
      </div>
      <button
        type="button"
        onclick={openInboundCreate}
        class="btn btn-secondary btn-cta btn-row shrink-0 self-start sm:self-auto"
      >
        <Plus size={13} aria-hidden="true" />
        <span>添加入站</span>
      </button>
    </div>

    <div class="surface-well overflow-hidden">
      <div
        class="hidden md:flex items-center gap-3 px-3 py-2 bg-[#1b1d1f] border-b border-[#32302c] text-[11px] text-slate-400"
      >
        <span class="w-36 shrink-0">标签</span>
        <span class="w-28 shrink-0">类型</span>
        <span class="flex-1 min-w-0">摘要</span>
        <span class="w-32 shrink-0 text-right">操作</span>
      </div>
      {#if inboundItems.length === 0}
        <div class="py-8 text-center text-xs text-slate-400">还没有入站</div>
      {/if}
      <div class="divide-y divide-[#2a2c2f]">
        {#each inboundItems as inbound, index (getInboundKey(inbound, index))}
          {@const summary = summarizeInbound(inbound)}
          <div
            class="flex flex-col sm:flex-row sm:items-center gap-2 sm:gap-3 px-3 py-2.5 hover:bg-[#242628] transition-colors"
          >
            <button
              type="button"
              class="flex-1 min-w-0 grid grid-cols-2 md:flex md:items-center gap-x-3 gap-y-1 text-left cursor-pointer bg-transparent border-0 p-0 rounded"
              onclick={() => openInboundEdit(index)}
            >
              <span class="w-full md:w-36 md:shrink-0 min-w-0">
                <span class="block truncate font-mono text-xs font-semibold text-slate-50"
                  >{summary.tag || '未命名'}</span
                >
                {#if summary.tag && inboundDupes.has(summary.tag)}
                  <span class="text-[10px] text-amber-300">标签重复</span>
                {/if}
              </span>
              <span
                class="font-mono text-[11px] text-slate-200 md:w-28 md:shrink-0 text-right md:text-left"
                >{summary.type || '未设置'}</span
              >
              <span class="col-span-2 md:flex-1 min-w-0 truncate font-mono text-xs text-slate-300"
                >{summary.summary}</span
              >
            </button>
            <div class="flex items-center justify-end gap-1.5 shrink-0">
              <button
                type="button"
                title="编辑此入站"
                aria-label="编辑此入站"
                onclick={() => openInboundEdit(index)}
                class="btn btn-secondary btn-row"
              >
                <Pencil size={12} aria-hidden="true" />
                <span>编辑</span>
              </button>
              <button
                type="button"
                title="删除此入站"
                aria-label="删除此入站"
                onclick={() => removeInbound(index)}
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

  <div class="surface-card p-4 space-y-3">
    <div
      class="flex flex-col sm:flex-row sm:items-center justify-between border-b border-[#32302c] pb-3 gap-3"
    >
      <div>
        <h3 class="text-sm font-semibold text-slate-100 flex items-center gap-1.5">
          <Waypoints size={15} class="text-slate-400" aria-hidden="true" />
          <span>端点</span>
        </h3>
      </div>
      <button
        type="button"
        onclick={openEndpointCreate}
        class="btn btn-secondary btn-cta btn-row shrink-0 self-start sm:self-auto"
      >
        <Plus size={13} aria-hidden="true" />
        <span>添加端点</span>
      </button>
    </div>

    <div class="surface-well overflow-hidden">
      <div
        class="hidden md:flex items-center gap-3 px-3 py-2 bg-[#1b1d1f] border-b border-[#32302c] text-[11px] text-slate-400"
      >
        <span class="w-36 shrink-0">标签</span>
        <span class="w-28 shrink-0">类型</span>
        <span class="flex-1 min-w-0">摘要</span>
        <span class="w-32 shrink-0 text-right">操作</span>
      </div>
      {#if endpointItems.length === 0}
        <div class="py-8 text-center text-xs text-slate-400">还没有端点</div>
      {/if}
      <div class="divide-y divide-[#2a2c2f]">
        {#each endpointItems as endpoint, index (getEndpointKey(endpoint, index))}
          {@const summary = summarizeEndpoint(endpoint)}
          <div
            class="flex flex-col sm:flex-row sm:items-center gap-2 sm:gap-3 px-3 py-2.5 hover:bg-[#242628] transition-colors"
          >
            <button
              type="button"
              class="flex-1 min-w-0 grid grid-cols-2 md:flex md:items-center gap-x-3 gap-y-1 text-left cursor-pointer bg-transparent border-0 p-0 rounded"
              onclick={() => openEndpointEdit(index)}
            >
              <span class="w-full md:w-36 md:shrink-0 min-w-0">
                <span class="block truncate font-mono text-xs font-semibold text-slate-50"
                  >{summary.tag || '未命名'}</span
                >
                {#if summary.tag && endpointDupes.has(summary.tag)}
                  <span class="text-[10px] text-amber-300">标签重复</span>
                {/if}
              </span>
              <span
                class="font-mono text-[11px] text-slate-200 md:w-28 md:shrink-0 text-right md:text-left"
                >{summary.type || '未设置'}</span
              >
              <span class="col-span-2 md:flex-1 min-w-0 truncate font-mono text-xs text-slate-300"
                >{summary.summary}</span
              >
            </button>
            <div class="flex items-center justify-end gap-1.5 shrink-0">
              <button
                type="button"
                title="编辑此端点"
                aria-label="编辑此端点"
                onclick={() => openEndpointEdit(index)}
                class="btn btn-secondary btn-row"
              >
                <Pencil size={12} aria-hidden="true" />
                <span>编辑</span>
              </button>
              <button
                type="button"
                title="删除此端点"
                aria-label="删除此端点"
                onclick={() => removeEndpoint(index)}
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
</div>

{#if drawer}
  <Drawer
    title={drawerTitle}
    problem={drawerProblem}
    hint={drawerHint || '确定后将写入当前模板草稿，请点击页头「保存」持久化'}
    dirty={drawer ? initialDraftJson !== JSON.stringify(drawer.draft) : false}
    onclose={cancelDrawer}
    onconfirm={finishDrawer}
    bodyClass="space-y-4"
  >
    <label class="block space-y-1">
      <span class="text-xs text-slate-300">标签</span>
      <input
        type="text"
        name="entryTag"
        autocomplete="off"
        spellcheck="false"
        bind:value={drawer.draft.tag}
        class="field w-full px-2 py-1.5 text-xs font-mono text-slate-100"
      />
    </label>

    {#if drawer.kind === 'inbound'}
      <label class="block space-y-1">
        <span class="text-xs text-slate-300">类型</span>
        <select
          name="inboundType"
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          value={drawer.draft.type}
          onchange={onInboundType}
        >
          {#each inboundTypeChoices as option}
            <option value={option.value}
              >{option.known ? option.value : `${option.value}（未识别）`}</option
            >
          {/each}
        </select>
      </label>
      {#if inboundFamily(drawer.draft.type) === 'tun'}
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">接口名</span>
            <input
              type="text"
              name="inboundInterfaceName"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.interfaceName}
              oninput={() => {
                drawer.draft.interfaceOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">协议栈 (stack)</span>
            <select
              name="inboundStack"
              value={drawer.draft.stack || ''}
              onchange={(e) => {
                drawer.draft.stack = e.currentTarget.value;
                drawer.draft.stackOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            >
              <option value="">(默认)</option>
              {#each TUN_STACKS as st}
                <option value={st}>{st}</option>
              {/each}
            </select>
          </label>
        </div>
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">地址 (address，逗号或换行分隔)</span>
          <input
            type="text"
            name="inboundAddress"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.addressText}
            oninput={() => {
              drawer.draft.addressOwned = true;
            }}
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">MTU</span>
            <input
              type="text"
              name="inboundMtu"
              autocomplete="off"
              inputmode="numeric"
              bind:value={drawer.draft.mtu}
              oninput={() => {
                drawer.draft.mtuOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">UDP 超时 (udp_timeout)</span>
            <input
              type="text"
              name="inboundTunUdpTimeout"
              autocomplete="off"
              spellcheck="false"
              placeholder="5m（可选）…"
              bind:value={drawer.draft.udpTimeout}
              oninput={() => {
                drawer.draft.udpTimeoutOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
        </div>
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">route_address (可选)</span>
          <input
            type="text"
            name="inboundRouteAddress"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.routeAddressText}
            oninput={() => {
              drawer.draft.routeAddressOwned = true;
            }}
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">route_exclude_address (可选)</span>
          <input
            type="text"
            name="inboundRouteExcludeAddress"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.routeExcludeAddressText}
            oninput={() => {
              drawer.draft.routeExcludeAddressOwned = true;
            }}
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
        <div class="grid grid-cols-2 gap-2 text-xs text-slate-300">
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="inboundAutoRoute"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.autoRoute === true}
              onchange={(event) => {
                drawer.draft.autoRoute = event.currentTarget.checked;
                drawer.draft.autoRouteOwned = true;
              }}
            />
            <span>自动路由 (auto_route)</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="inboundStrictRoute"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.strictRoute === true}
              onchange={(event) => {
                drawer.draft.strictRoute = event.currentTarget.checked;
                drawer.draft.strictRouteOwned = true;
              }}
            />
            <span>严格路由 (strict_route)</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="inboundAutoRedirect"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.autoRedirect === true}
              onchange={(event) => {
                drawer.draft.autoRedirect = event.currentTarget.checked;
                drawer.draft.autoRedirectOwned = true;
              }}
            />
            <span>auto_redirect</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="inboundEndpointIndependentNat"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.endpointIndependentNat === true}
              onchange={(event) => {
                drawer.draft.endpointIndependentNat = event.currentTarget.checked;
                drawer.draft.endpointIndependentNatOwned = true;
              }}
            />
            <span>endpoint_independent_nat</span>
          </label>
        </div>
      {:else if inboundFamily(drawer.draft.type) === 'listen'}
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">监听地址</span>
            <input
              type="text"
              name="inboundListen"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.listen}
              oninput={() => {
                drawer.draft.listenOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">监听端口</span>
            <input
              type="text"
              name="inboundListenPort"
              autocomplete="off"
              inputmode="numeric"
              bind:value={drawer.draft.listenPort}
              oninput={() => {
                drawer.draft.portOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">network (可选)</span>
            <select
              name="inboundNetwork"
              value={drawer.draft.network || ''}
              onchange={(e) => {
                drawer.draft.network = e.currentTarget.value;
                drawer.draft.networkOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            >
              <option value="">(默认 tcp+udp)</option>
              <option value="tcp">tcp</option>
              <option value="udp">udp</option>
            </select>
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">UDP 超时 (udp_timeout)</span>
            <input
              type="text"
              name="inboundUdpTimeout"
              autocomplete="off"
              spellcheck="false"
              placeholder="5m（可选）…"
              bind:value={drawer.draft.udpTimeout}
              oninput={() => {
                drawer.draft.udpTimeoutOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">override_address</span>
            <input
              type="text"
              name="inboundOverrideAddress"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.overrideAddress}
              oninput={() => {
                drawer.draft.overrideAddressOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">override_port</span>
            <input
              type="text"
              name="inboundOverridePort"
              autocomplete="off"
              inputmode="numeric"
              bind:value={drawer.draft.overridePort}
              oninput={() => {
                drawer.draft.overridePortOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
        </div>
        <div class="flex flex-wrap gap-4 text-xs text-slate-300">
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input
              type="checkbox"
              name="inboundTcpFastOpen"
              checked={drawer.draft.tcpFastOpen === true}
              onchange={(e) => {
                drawer.draft.tcpFastOpen = e.currentTarget.checked;
                drawer.draft.tcpFastOpenOwned = true;
              }}
              class="rounded border-slate-700 bg-slate-900"
            />
            <span>tcp_fast_open</span>
          </label>
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input
              type="checkbox"
              name="inboundTcpMultiPath"
              checked={drawer.draft.tcpMultiPath === true}
              onchange={(e) => {
                drawer.draft.tcpMultiPath = e.currentTarget.checked;
                drawer.draft.tcpMultiPathOwned = true;
              }}
              class="rounded border-slate-700 bg-slate-900"
            />
            <span>tcp_multi_path</span>
          </label>
          <label class="flex items-center gap-1.5 cursor-pointer">
            <input
              type="checkbox"
              name="inboundUdpFragment"
              checked={drawer.draft.udpFragment === true}
              onchange={(e) => {
                drawer.draft.udpFragment = e.currentTarget.checked;
                drawer.draft.udpFragmentOwned = true;
              }}
              class="rounded border-slate-700 bg-slate-900"
            />
            <span>udp_fragment</span>
          </label>
        </div>
      {:else if drawer.draft.type}
        <p class="text-[11px] text-slate-500">未识别类型，其余字段留在其他字段里。</p>
      {/if}
    {:else}
      <label class="block space-y-1">
        <span class="text-xs text-slate-300">类型</span>
        <select
          name="endpointType"
          class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          value={drawer.draft.type}
          onchange={onEndpointType}
        >
          {#each endpointTypeChoices as option}
            <option value={option.value}
              >{option.known ? option.value : `${option.value}（未识别）`}</option
            >
          {/each}
        </select>
      </label>
      {#if endpointFamily(drawer.draft.type) === 'tailscale'}
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <label class="block space-y-1 sm:col-span-2">
            <span class="text-xs text-slate-300">Auth Key</span>
            <input
              type="password"
              name="endpointAuthKey"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.authKey}
              oninput={() => {
                drawer.draft.authOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">主机名 (hostname)</span>
            <input
              type="text"
              name="endpointHostname"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.hostname}
              oninput={() => {
                drawer.draft.hostnameOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">state_directory</span>
            <input
              type="text"
              name="endpointStateDir"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.stateDirectory}
              oninput={() => {
                drawer.draft.stateDirectoryOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">control_url (Headscale)</span>
            <input
              type="url"
              name="endpointControlUrl"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.controlUrl}
              oninput={() => {
                drawer.draft.controlUrlOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">detour</span>
            <select
              name="endpointDetour"
              value={drawer.draft.detour || ''}
              onchange={(e) => {
                drawer.draft.detour = e.currentTarget.value;
                drawer.draft.detourOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            >
              <option value="">(无)</option>
              {#each outboundTags as oTag}
                <option value={oTag}>{oTag}</option>
              {/each}
              {#if drawer.draft.detour && !outboundTags.includes(drawer.draft.detour)}
                <option value={drawer.draft.detour}>{drawer.draft.detour}（未定义）</option>
              {/if}
            </select>
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">exit_node</span>
            <input
              type="text"
              name="endpointExitNode"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.exitNode}
              oninput={() => {
                drawer.draft.exitNodeOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">udp_timeout</span>
            <input
              type="text"
              name="endpointTsUdpTimeout"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.udpTimeout}
              oninput={() => {
                drawer.draft.udpTimeoutOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
        </div>
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">advertise_routes (CIDR 列表)</span>
          <input
            type="text"
            name="endpointAdvertiseRoutes"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.advertiseRoutesText}
            oninput={() => {
              drawer.draft.advertiseRoutesOwned = true;
            }}
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
        <div class="grid grid-cols-2 gap-2 text-xs text-slate-300">
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="endpointAcceptRoutes"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.acceptRoutes === true}
              onchange={(event) => {
                drawer.draft.acceptRoutes = event.currentTarget.checked;
                drawer.draft.acceptOwned = true;
              }}
            />
            <span>接受路由 (accept_routes)</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="endpointEphemeral"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.ephemeral === true}
              onchange={(event) => {
                drawer.draft.ephemeral = event.currentTarget.checked;
                drawer.draft.ephemeralOwned = true;
              }}
            />
            <span>临时节点 (ephemeral)</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="endpointAdvertiseExitNode"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.advertiseExitNode === true}
              onchange={(event) => {
                drawer.draft.advertiseExitNode = event.currentTarget.checked;
                drawer.draft.advertiseExitNodeOwned = true;
              }}
            />
            <span>advertise_exit_node</span>
          </label>
          <label class="flex items-center gap-2 cursor-pointer">
            <input
              type="checkbox"
              name="endpointAllowLan"
              class="rounded border-slate-700 bg-slate-900"
              checked={drawer.draft.exitNodeAllowLanAccess === true}
              onchange={(event) => {
                drawer.draft.exitNodeAllowLanAccess = event.currentTarget.checked;
                drawer.draft.exitNodeAllowLanAccessOwned = true;
              }}
            />
            <span>允许 LAN (exit_node_allow_lan)</span>
          </label>
        </div>
      {:else if endpointFamily(drawer.draft.type) === 'wireguard'}
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">私钥 (private_key)</span>
          <input
            type="password"
            name="endpointPrivateKey"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.privateKey}
            oninput={() => {
              drawer.draft.privateOwned = true;
            }}
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">本地地址 (address)</span>
          <input
            type="text"
            name="endpointAddress"
            autocomplete="off"
            spellcheck="false"
            bind:value={drawer.draft.addressText}
            oninput={() => {
              drawer.draft.addressOwned = true;
            }}
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
          />
        </label>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">接口名 (name)</span>
            <input
              type="text"
              name="endpointWgName"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.wgName}
              oninput={() => {
                drawer.draft.wgNameOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">监听端口</span>
            <input
              type="text"
              name="endpointListenPort"
              autocomplete="off"
              inputmode="numeric"
              bind:value={drawer.draft.listenPort}
              oninput={() => {
                drawer.draft.portOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">MTU</span>
            <input
              type="text"
              name="endpointMtu"
              autocomplete="off"
              inputmode="numeric"
              bind:value={drawer.draft.mtu}
              oninput={() => {
                drawer.draft.mtuOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">workers</span>
            <input
              type="text"
              name="endpointWorkers"
              autocomplete="off"
              inputmode="numeric"
              bind:value={drawer.draft.workers}
              oninput={() => {
                drawer.draft.workersOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
        </div>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5 items-center">
          <label class="block space-y-1">
            <span class="text-xs text-slate-300">udp_timeout</span>
            <input
              type="text"
              name="endpointWgUdpTimeout"
              autocomplete="off"
              spellcheck="false"
              bind:value={drawer.draft.udpTimeout}
              oninput={() => {
                drawer.draft.udpTimeoutOwned = true;
              }}
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-200"
            />
          </label>
          <label class="flex items-center gap-2 text-xs text-slate-300 pt-4 cursor-pointer">
            <input
              type="checkbox"
              name="endpointWgSystem"
              checked={drawer.draft.wgSystem === true}
              onchange={(e) => {
                drawer.draft.wgSystem = e.currentTarget.checked;
                drawer.draft.wgSystemOwned = true;
              }}
              class="rounded border-slate-700 bg-slate-900"
            />
            <span>system 接口模式</span>
          </label>
        </div>
        <label class="block space-y-1">
          <span class="text-xs text-slate-300">对端节点列表 (peers JSON Array)</span>
          <textarea
            name="endpointWgPeers"
            rows="4"
            spellcheck="false"
            bind:value={drawer.draft.peersText}
            oninput={() => {
              drawer.draft.peersOwned = true;
            }}
            class="field w-full px-2.5 py-1.5 text-xs font-mono text-slate-200"
          ></textarea>
        </label>
      {:else if drawer.draft.type}
        <p class="text-[11px] text-slate-500">未识别类型，其余字段留在其他字段里。</p>
      {/if}
    {/if}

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
          name="entryOtherJson"
          aria-label="其他字段 JSON"
          bind:value={drawer.draft.otherText}
          spellcheck="false"
          class="field w-full h-36 px-3 py-2 text-xs font-mono"
        ></textarea>
      {/if}
    </section>
  </Drawer>
{/if}
