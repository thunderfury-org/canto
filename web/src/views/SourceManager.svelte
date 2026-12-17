<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { formatLocalDateTime } from '../data/listUtils.js';
  import {
    canSaveSource,
    emptySourceDraft,
    findProfilesUsingSource,
    formatNodeCount,
    formatSourceRefreshSummary,
    getEffectiveNodes,
    isSourceDirty,
    resolveDefaultTtlSecs,
    sourceSaveBlocker,
  } from '../data/sourceDraft.js';
  import Drawer from '../components/Drawer.svelte';
  import SourceDetailWorkbench from './SourceDetailWorkbench.svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Boxes from 'lucide-svelte/icons/boxes';
  import Network from 'lucide-svelte/icons/network';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Search from 'lucide-svelte/icons/search';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import X from 'lucide-svelte/icons/x';

  let createDrawerOpen = $state(false);
  let createDraft = $state(emptySourceDraft());
  let creating = $state(false);
  let createError = $state('');

  let refreshingId = $state(null);
  let actionError = $state('');
  let searchKeyword = $state('');
  let trackedSourceId = $state(null);

  let createBlocker = $derived(sourceSaveBlocker(createDraft));
  let createSavable = $derived(canSaveSource(createDraft));
  let createDirty = $derived(isSourceDirty(createDraft, null));
  let activeSource = $derived(store.selectedSource);
  let defaultTtlSecs = $derived(resolveDefaultTtlSecs(store.studioStatus));

  onMount(() => {
    if (store.isAuthenticated) {
      void store.loadSources();
    }
  });

  $effect(() => {
    const id = store.selectedSourceId;
    if (id !== trackedSourceId) {
      trackedSourceId = id;
      actionError = '';
      if (id && createDrawerOpen) {
        forceCloseCreateDrawer();
      }
    }
  });

  function selectSource(id) {
    actionError = '';
    if (!id) {
      store.navigate('sources', {});
      return;
    }
    store.navigate('sources', { id });
  }

  function openCreate() {
    createDraft = emptySourceDraft();
    createError = '';
    createDrawerOpen = true;
  }

  function forceCloseCreateDrawer() {
    createDrawerOpen = false;
    createDraft = emptySourceDraft();
    createError = '';
  }

  async function handleCreateSource() {
    if (!createSavable || creating) return;
    creating = true;
    createError = '';
    try {
      await store.createSource(createDraft);
      forceCloseCreateDrawer();
    } catch (err) {
      createError = err.message || String(err);
    } finally {
      creating = false;
    }
  }

  async function handleRefreshSource(sourceId) {
    if (!sourceId || refreshingId === sourceId) return;
    refreshingId = sourceId;
    actionError = '';
    try {
      await store.refreshSource(sourceId);
    } catch (err) {
      actionError = err.message || String(err);
    } finally {
      refreshingId = null;
    }
  }

  async function handleDeleteSource(src) {
    if (!src) return;
    const boundProfiles = findProfilesUsingSource(src.id, store.profiles);
    const soleSourceProfiles = boundProfiles.filter((p) => (p.sourceIds || []).length <= 1);
    if (soleSourceProfiles.length > 0) {
      await store.confirm({
        title: '无法直接删除节点源',
        message: `节点源「${src.name}」是以下订阅的唯一节点源，直接删除会导致订阅为空。请先在「订阅」中解除或更换绑定。`,
        impacts: {
          title: `受影响的 ${soleSourceProfiles.length} 个订阅`,
          items: soleSourceProfiles.map((p) => p.name),
          warning: '后端会拒绝删除仍为某些订阅唯一数据源的节点源 (409 Conflict)。',
        },
        tone: 'warning',
        confirmText: '知道了',
        cancelText: '关闭',
      });
      return;
    }
    const impacts =
      boundProfiles.length > 0
        ? {
            title: `被以下 ${boundProfiles.length} 个订阅引用`,
            items: boundProfiles.map((p) => p.name),
            warning: '删除后这些订阅将不再包含该节点源的节点。',
          }
        : null;
    const ok = await store.confirm({
      title: '删除节点源',
      message: `确定删除节点源「${src.name}」吗？此操作不可撤销。`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    actionError = '';
    const wasSelected = store.selectedSourceId === src.id;
    try {
      await store.removeSource(src.id);
      if (wasSelected) {
        store.navigate('sources', {}, { force: true });
      }
    } catch (err) {
      actionError = err.message || String(err);
    }
  }

  let filteredSources = $derived.by(() => {
    const q = searchKeyword.trim().toLowerCase();
    if (!q) return store.sources;
    return store.sources.filter(
      (s) =>
        s.name.toLowerCase().includes(q) ||
        (s.url && s.url.toLowerCase().includes(q)) ||
        s.type.toLowerCase().includes(q),
    );
  });
</script>

{#if !store.selectedSourceId}
  <div class="space-y-5">
    <!-- Top Header -->
    <div
      class="flex flex-col sm:flex-row sm:items-center justify-between gap-3 pb-3 border-b border-[#2e3033]"
    >
      <div class="min-w-0">
        <h1 class="text-lg font-semibold tracking-tight text-slate-50">节点源</h1>
        <p class="text-xs text-slate-400 mt-0.5">
          汇聚外部机场订阅与自建节点，供模板内的节点分组按正则动态匹配
        </p>
      </div>

      <div class="flex items-center gap-2 shrink-0">
        <button type="button" onclick={openCreate} class="btn btn-secondary btn-cta">
          <Plus size={14} aria-hidden="true" />
          <span>添加节点源</span>
        </button>
      </div>
    </div>

    {#if actionError}
      <div
        aria-live="polite"
        class="text-xs px-3 py-2 rounded bg-rose-950/40 border border-rose-800/40 text-rose-300 flex items-center gap-2"
      >
        <AlertCircle size={14} class="shrink-0" aria-hidden="true" />
        <span>{actionError}</span>
      </div>
    {/if}

    <!-- Search & Count Bar -->
    {#if store.sources.length > 0}
      <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-2.5">
        <div
          class="field-group flex items-center gap-2 bg-[#141618] px-2.5 py-1.5 rounded border border-[#3c3a36] sm:w-80"
        >
          <Search size={13} class="text-slate-400 shrink-0" aria-hidden="true" />
          <input
            type="text"
            name="sourceSearch"
            autocomplete="off"
            spellcheck="false"
            bind:value={searchKeyword}
            aria-label="搜索节点源名称或地址"
            placeholder="搜索节点源名称或地址…"
            class="bg-transparent text-xs text-slate-200 placeholder-slate-500 w-full focus:outline-none"
          />
          {#if searchKeyword}
            <button
              type="button"
              onclick={() => (searchKeyword = '')}
              class="text-slate-500 hover:text-slate-300 p-0.5"
              aria-label="清空搜索"
            >
              <X size={12} aria-hidden="true" />
            </button>
          {/if}
        </div>
        <span class="text-[11px] font-mono tabular-nums text-slate-400">
          显示 {filteredSources.length} / {store.sources.length} 个节点源
        </span>
      </div>
    {/if}

    <!-- Single-Column Master-Row List -->
    <div class="space-y-3">
      {#if store.sources.length === 0}
        <div class="surface-card border-dashed p-10 text-center space-y-2.5">
          <Network size={28} class="mx-auto text-slate-500" aria-hidden="true" />
          <h2 class="text-sm font-semibold text-slate-100">还没有节点源</h2>
          <p class="text-xs text-slate-400">添加外部节点源地址或手动录入自建节点。</p>
          <div class="pt-1">
            <button type="button" onclick={openCreate} class="btn btn-secondary btn-cta">
              <Plus size={14} aria-hidden="true" />
              <span>添加节点源</span>
            </button>
          </div>
        </div>
      {:else if filteredSources.length === 0}
        <div class="surface-card p-8 text-center text-xs text-slate-400 font-mono">
          未匹配到名称符合「{searchKeyword}」的节点源
        </div>
      {/if}

      {#each filteredSources as src (src.id)}
        {@const boundProfiles = findProfilesUsingSource(src.id, store.profiles)}
        {@const dirty = store.draftEpoch >= 0 && store.isSourceDirty(src.id)}
        {@const missing = store.draftEpoch >= 0 && store.isSourceMissing(src.id)}
        <div class="surface-card hover:border-[#5c564e] p-4 transition-colors">
          <div class="flex flex-col md:flex-row md:items-center justify-between gap-3">
            <!-- Left: Source Summary -->
            <div class="space-y-1.5 min-w-0 flex-1">
              <div class="flex items-center gap-2 flex-wrap">
                <button
                  type="button"
                  onclick={() => selectSource(src.id)}
                  class="font-semibold text-slate-50 text-sm hover:underline text-left cursor-pointer bg-transparent border-0 p-0"
                >
                  {src.name}
                </button>
                {#if dirty}
                  <span
                    class="text-[10px] font-mono font-medium px-1.5 py-0.5 rounded bg-amber-950/60 border border-amber-800/60 text-amber-300"
                  >
                    ● 未保存
                  </span>
                {/if}
                {#if missing}
                  <span
                    class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-rose-950/60 border border-rose-800/60 text-rose-300"
                  >
                    已丢失
                  </span>
                {/if}
                <span class="surface-chip px-2 py-0.5 text-[11px] font-mono text-slate-200">
                  {src.type === 'subscription' ? '外部节点源' : '自建/手动源'}
                </span>
                <span
                  class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded font-mono text-[11px] {src.status ===
                  'error'
                    ? 'bg-rose-950/70 text-rose-300 border border-rose-800/60'
                    : 'bg-emerald-950/60 text-emerald-300 border border-emerald-800/60'}"
                >
                  <span
                    class="w-1.5 h-1.5 rounded-full {src.status === 'error'
                      ? 'bg-rose-400'
                      : 'bg-emerald-400'}"
                    aria-hidden="true"
                  ></span>
                  <span>{src.status === 'error' ? '异常' : '正常'}</span>
                </span>
                <span class="text-xs text-slate-300 font-mono tabular-nums">
                  {formatNodeCount(getEffectiveNodes(src).length, src.nodes?.length || 0)}
                </span>
                <span class="text-[11px] text-slate-400 tabular-nums">
                  更新于 {formatLocalDateTime(src.lastUpdated)}
                </span>
                {#if src.type === 'subscription'}
                  <span class="surface-chip px-2 py-0.5 text-[11px] font-mono text-slate-300">
                    {formatSourceRefreshSummary(src.refreshIntervalSecs, defaultTtlSecs)}
                  </span>
                {/if}
              </div>

              {#if src.url}
                <div class="text-xs font-mono text-slate-400 truncate max-w-2xl">
                  {src.url}
                </div>
              {/if}

              {#if src.lastError}
                <div class="text-xs text-rose-300 flex items-center gap-1.5">
                  <AlertCircle size={13} class="shrink-0" aria-hidden="true" />
                  <span>{src.lastError}</span>
                </div>
              {/if}

              {#if boundProfiles.length > 0}
                <div class="text-xs text-slate-400 flex items-center gap-1.5 pt-0.5">
                  <Boxes size={12} class="text-slate-500 shrink-0" aria-hidden="true" />
                  <span>
                    已关联订阅:
                    <span class="text-slate-200 font-medium">
                      {boundProfiles.map((p) => p.name).join('、')}
                    </span>
                  </span>
                </div>
              {/if}
            </div>

            <!-- Right: Bordered secondary action buttons -->
            <div class="flex items-center gap-1.5 shrink-0 self-end md:self-center">
              <button
                type="button"
                onclick={() => selectSource(src.id)}
                class="btn btn-secondary btn-row"
                title="进入节点源详情工作台"
                aria-label="编辑节点源 {src.name}"
              >
                <Pencil size={12} aria-hidden="true" />
                <span>编辑</span>
              </button>
              <button
                type="button"
                onclick={() => handleRefreshSource(src.id)}
                disabled={refreshingId === src.id}
                class="btn btn-secondary btn-row"
                title="重新拉取并解析原始节点"
                aria-label="刷新节点源 {src.name}"
              >
                <RefreshCw
                  size={12}
                  aria-hidden="true"
                  class={refreshingId === src.id ? 'animate-spin' : ''}
                />
                <span>刷新</span>
              </button>
              <button
                type="button"
                onclick={() => handleDeleteSource(src)}
                class="btn btn-secondary btn-danger btn-row"
                title="删除此节点源"
                aria-label="删除节点源 {src.name}"
              >
                <Trash2 size={12} aria-hidden="true" />
                <span>删除</span>
              </button>
            </div>
          </div>
        </div>
      {/each}
    </div>
  </div>
{:else if !activeSource}
  {#if store.isAuthenticated && !store.sourcesLoaded}
    <div
      class="bg-slate-900/90 border border-slate-800 rounded-lg p-8 text-center text-xs text-slate-400 font-mono"
    >
      正在加载节点源…
    </div>
  {:else}
    <div class="bg-slate-900/90 border border-slate-800 rounded-lg p-8 text-center space-y-3">
      <Network size={28} class="mx-auto text-slate-400" aria-hidden="true" />
      <h1 class="text-sm font-semibold text-slate-100">未找到对应的节点源</h1>
      <p class="text-xs text-slate-400">该节点源可能已被删除或链接无效。</p>
      <button
        type="button"
        onclick={() => selectSource(null)}
        class="btn btn-secondary inline-flex items-center gap-1.5"
      >
        <ArrowLeft size={13} aria-hidden="true" />
        <span>返回节点源列表</span>
      </button>
    </div>
  {/if}
{:else}
  <SourceDetailWorkbench
    {activeSource}
    {refreshingId}
    {actionError}
    onBack={() => selectSource(null)}
    onRefresh={handleRefreshSource}
    onDelete={handleDeleteSource}
    onClearError={() => {
      actionError = '';
    }}
  />
{/if}

<!-- Add New Node Source Drawer (List Page Only) -->
{#if createDrawerOpen}
  <Drawer
    title="添加新节点源"
    bodyClass="space-y-4 text-xs"
    problem={createBlocker}
    confirmText={creating ? '创建中…' : '确认并导入'}
    confirmDisabled={!createSavable || creating}
    dirty={createDirty}
    discardTitle="放弃未保存的内容？"
    discardMessage="当前有未保存的新建内容，确定放弃吗？"
    onclose={forceCloseCreateDrawer}
    onconfirm={handleCreateSource}
  >
    <div>
      <label for="src-name-input" class="block text-slate-300 font-medium mb-1"> 节点源名称 </label>
      <input
        id="src-name-input"
        name="newSourceName"
        type="text"
        autocomplete="off"
        bind:value={createDraft.name}
        placeholder="例如：备用专线 或 阿里云日本自建…"
        class="field w-full px-3 py-1.5 text-xs font-semibold"
      />
    </div>

    <div>
      <span class="block text-slate-300 font-medium mb-1.5">来源类型</span>
      <div class="grid grid-cols-2 gap-2">
        <button
          type="button"
          aria-pressed={createDraft.type === 'subscription'}
          onclick={() => (createDraft.type = 'subscription')}
          class="p-2 rounded border text-center transition-colors cursor-pointer {createDraft.type ===
          'subscription'
            ? 'bg-slate-800 border-slate-600 text-slate-100 font-medium'
            : 'bg-slate-950 border-slate-800 text-slate-400 hover:text-slate-200'}"
        >
          外部节点源地址
        </button>
        <button
          type="button"
          aria-pressed={createDraft.type === 'manual'}
          onclick={() => (createDraft.type = 'manual')}
          class="p-2 rounded border text-center transition-colors cursor-pointer {createDraft.type ===
          'manual'
            ? 'bg-slate-800 border-slate-600 text-slate-100 font-medium'
            : 'bg-slate-950 border-slate-800 text-slate-400 hover:text-slate-200'}"
        >
          自建/手动录入节点
        </button>
      </div>
    </div>

    {#if createDraft.type === 'subscription'}
      <div class="space-y-1">
        <label for="src-url-input" class="block text-slate-300 font-medium">
          节点源地址 (URL)
        </label>
        <input
          id="src-url-input"
          name="newSourceUrl"
          type="url"
          autocomplete="off"
          spellcheck="false"
          bind:value={createDraft.url}
          placeholder="https://airport.com/api/v1/client/subscribe?token=xxx…"
          class="field w-full px-3 py-1.5 text-xs font-mono"
        />
        <span class="text-[11px] text-slate-500 block pt-0.5">
          支持 Clash YAML、标准 Base64 协议列表（SS/VMess/VLESS/Trojan/Hysteria2）及 sing-box 原生
          JSON
        </span>
      </div>
    {:else}
      <div class="space-y-1">
        <label for="src-content-input" class="block text-slate-300 font-medium">
          节点配置 / 链接
        </label>
        <textarea
          id="src-content-input"
          name="newSourceContent"
          spellcheck="false"
          bind:value={createDraft.content}
          rows="6"
          placeholder="粘贴 vless://… 节点分享链接、Clash YAML 或 sing-box outbound 原生 JSON 结构…"
          class="field w-full p-2.5 text-xs font-mono leading-relaxed"
        ></textarea>
      </div>
    {/if}

    {#if createError}
      <div
        aria-live="polite"
        class="text-xs px-3 py-2 rounded bg-rose-950/40 border border-rose-800/40 text-rose-300"
      >
        {createError}
      </div>
    {/if}
  </Drawer>
{/if}
