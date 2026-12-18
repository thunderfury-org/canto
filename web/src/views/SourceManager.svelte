<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { formatDateTime } from '../data/listUtils.js';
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
  import ActionMenu from '../components/ActionMenu.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import SkeletonBlock from '../components/SkeletonBlock.svelte';
  import TruncatedText from '../components/TruncatedText.svelte';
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
      const name = createDraft.name?.trim();
      await store.createSource(createDraft);
      forceCloseCreateDrawer();
      store.notify(name ? `已添加节点源「${name}」` : '已添加节点源');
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
      store.notify('节点源刷新完成');
    } catch (err) {
      actionError = err.message || String(err);
      store.notify('节点源刷新失败', 'error');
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
      store.notify(`已删除节点源「${src.name}」`);
      if (wasSelected) {
        store.navigate('sources', {}, { force: true });
      }
    } catch (err) {
      actionError = err.message || String(err);
      store.notify('删除节点源失败', 'error');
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
  <div class="space-y-6">
    <!-- Top Bar -->
    <div
      class="bg-white border border-slate-200 rounded-lg p-5 sm:p-6 flex flex-col sm:flex-row sm:items-center justify-between gap-4"
    >
      <div class="min-w-0">
        <h1 class="text-lg font-semibold text-slate-900 flex items-center gap-2 tracking-tight">
          <Network size={18} class="text-slate-500" aria-hidden="true" />
          <span>节点源</span>
        </h1>
        <p class="text-xs text-slate-500 mt-1">
          汇聚外部机场节点和自建节点，供订阅里的节点分组按正则匹配
        </p>
      </div>

      <div class="flex items-center gap-2 shrink-0">
        <button type="button" onclick={openCreate} class="btn btn-primary">
          <Plus size={14} aria-hidden="true" />
          <span>添加节点源</span>
        </button>
      </div>
    </div>

    {#if actionError}
      <div
        aria-live="polite"
        class="text-xs px-4 py-3 rounded-lg bg-rose-50 border border-rose-200 text-rose-700 flex items-center justify-between gap-3"
      >
        <div class="flex items-center gap-2 min-w-0">
          <AlertCircle size={15} class="text-rose-600 shrink-0" aria-hidden="true" />
          <span class="truncate">{actionError}</span>
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <button type="button" onclick={() => store.loadSources()} class="btn btn-secondary">
            <RefreshCw size={12} aria-hidden="true" />
            <span>重试</span>
          </button>
          <button
            type="button"
            onclick={() => (actionError = '')}
            class="btn btn-ghost btn-icon"
            aria-label="关闭错误提示"
          >
            <X size={13} aria-hidden="true" />
          </button>
        </div>
      </div>
    {/if}

    <!-- Search Filter -->
    <div
      class="field-group flex items-center gap-2 bg-white px-3 py-2 rounded-lg border border-slate-200"
    >
      <Search size={14} class="text-slate-400 shrink-0" aria-hidden="true" />
      <input
        type="text"
        name="sourceSearch"
        autocomplete="off"
        spellcheck="false"
        bind:value={searchKeyword}
        aria-label="搜索节点源名称或地址"
        placeholder="搜索节点源名称或地址…"
        class="bg-transparent text-xs text-slate-900 placeholder-slate-400 w-full focus:outline-none"
      />
      {#if searchKeyword}
        <button
          type="button"
          onclick={() => (searchKeyword = '')}
          class="text-slate-400 hover:text-slate-700 p-1 transition-colors cursor-pointer"
          aria-label="清空搜索"
        >
          <X size={12} aria-hidden="true" />
        </button>
      {/if}
    </div>

    <!-- Single-Column Master-Row List -->
    <div class="space-y-4">
      {#if store.isAuthenticated && !store.sourcesLoaded}
        <SkeletonBlock variant="list" rows={3} />
      {:else if store.sources.length === 0}
        <EmptyState
          icon={Network}
          title="还没有节点源"
          description="添加外部节点源地址或手动录入自建节点，解析后的节点将供模板分组匹配。"
          actionLabel="添加节点源"
          onAction={openCreate}
        />
      {:else if filteredSources.length === 0}
        <EmptyState
          compact
          icon={Search}
          title="未找到匹配的节点源"
          description="没有名称或地址包含「{searchKeyword}」的节点源。"
          actionLabel="清空搜索"
          actionVariant="secondary"
          onAction={() => (searchKeyword = '')}
        />
      {:else}
        {#each filteredSources as src (src.id)}
          {@const boundProfiles = findProfilesUsingSource(src.id, store.profiles)}
          {@const dirty = store.draftEpoch >= 0 && store.isSourceDirty(src.id)}
          {@const missing = store.draftEpoch >= 0 && store.isSourceMissing(src.id)}
          <div
            class="group bg-white border border-slate-200 hover:border-slate-300 hover:bg-slate-50/50 rounded-lg p-5 transition-all duration-150"
          >
            <div class="flex flex-col md:flex-row md:items-center justify-between gap-4">
              <!-- Left: Clickable Source Summary -->
              <button
                type="button"
                onclick={() => selectSource(src.id)}
                class="space-y-2 min-w-0 flex-1 text-left cursor-pointer bg-transparent border-0 p-0"
              >
                <div class="flex items-center gap-2 flex-wrap">
                  <span
                    class="font-semibold text-slate-900 text-sm group-hover:text-brand-600 transition-colors max-w-full truncate"
                    title={src.name}
                  >
                    {src.name}
                  </span>
                  {#if dirty}
                    <span
                      class="text-[10px] font-mono font-medium px-1.5 py-0.5 rounded bg-amber-50 border border-amber-200 text-amber-700"
                    >
                      ● 未保存
                    </span>
                  {/if}
                  {#if missing}
                    <span
                      class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-rose-50 border border-rose-200 text-rose-700"
                    >
                      已丢失
                    </span>
                  {/if}
                  <span
                    class="px-2 py-0.5 rounded text-[11px] font-mono bg-slate-50 text-slate-600 border border-slate-200"
                  >
                    {src.type === 'subscription' ? '外部节点源' : '自建/手动源'}
                  </span>
                  <span
                    class="px-1.5 py-0.5 rounded font-mono text-[11px] {src.status === 'error'
                      ? 'bg-rose-50 text-rose-700 border border-rose-200'
                      : 'bg-emerald-50 text-emerald-700 border border-emerald-200'}"
                  >
                    {src.status === 'error' ? 'error' : src.status || 'active'}
                  </span>
                  <span class="text-xs text-slate-600 font-mono tabular-nums">
                    {formatNodeCount(getEffectiveNodes(src).length, src.nodes?.length || 0)}
                  </span>
                  <span class="text-[11px] text-slate-500 tabular-nums">
                    更新于 {formatDateTime(src.lastUpdated)}
                  </span>
                  {#if src.type === 'subscription'}
                    <span
                      class="px-2 py-0.5 rounded text-[11px] font-mono bg-slate-50 text-slate-600 border border-slate-200"
                    >
                      {formatSourceRefreshSummary(src.refreshIntervalSecs, defaultTtlSecs)}
                    </span>
                  {/if}
                </div>

                {#if src.url}
                  <p class="max-w-2xl text-xs font-mono text-slate-500 truncate" title={src.url}>
                    {src.url}
                  </p>
                {/if}

                {#if src.lastError}
                  <div class="text-xs text-rose-700 flex items-center gap-1.5">
                    <AlertCircle size={13} class="text-rose-600 shrink-0" aria-hidden="true" />
                    <span class="truncate" title={src.lastError}>{src.lastError}</span>
                  </div>
                {/if}

                {#if boundProfiles.length > 0}
                  <div class="text-xs text-slate-500 flex items-center gap-1.5 pt-0.5">
                    <Boxes size={12} class="text-slate-400 shrink-0" aria-hidden="true" />
                    <span class="truncate" title={boundProfiles.map((p) => p.name).join('、')}>
                      已关联订阅:
                      <span class="text-slate-700 font-medium">
                        {boundProfiles.map((p) => p.name).join('、')}
                      </span>
                    </span>
                  </div>
                {/if}
              </button>

              <!-- Right: Overflow menu -->
              <div class="flex items-center gap-2 shrink-0 self-end md:self-center">
                <ActionMenu
                  ariaLabel="更多操作：{src.name}"
                  items={[
                    {
                      label: '编辑节点源',
                      icon: Pencil,
                      onclick: () => selectSource(src.id),
                    },
                    {
                      label: refreshingId === src.id ? '刷新中…' : '刷新节点',
                      icon: RefreshCw,
                      disabled: refreshingId === src.id,
                      onclick: () => handleRefreshSource(src.id),
                    },
                    {
                      label: '删除节点源',
                      icon: Trash2,
                      danger: true,
                      dividerBefore: true,
                      onclick: () => handleDeleteSource(src),
                    },
                  ]}
                />
              </div>
            </div>
          </div>
        {/each}
      {/if}
    </div>
  </div>
{:else if !activeSource}
  {#if store.isAuthenticated && !store.sourcesLoaded}
    <SkeletonBlock variant="page" rows={3} />
  {:else}
    <EmptyState
      icon={Network}
      title="未找到对应的节点源"
      description="该节点源可能已被删除或链接无效。"
      actionLabel="返回节点源列表"
      actionVariant="secondary"
      onAction={() => selectSource(null)}
    />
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
    bodyClass="space-y-5 text-xs"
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
      <label for="src-name-input" class="block text-slate-700 font-medium mb-1.5">
        节点源名称
      </label>
      <input
        id="src-name-input"
        name="newSourceName"
        type="text"
        autocomplete="off"
        bind:value={createDraft.name}
        placeholder="例如：备用专线 或 阿里云日本自建…"
        class="field w-full px-3 py-2 text-xs font-medium"
      />
    </div>

    <div>
      <span class="block text-slate-700 font-medium mb-1.5">来源类型</span>
      <div class="grid grid-cols-2 gap-2.5">
        <button
          type="button"
          aria-pressed={createDraft.type === 'subscription'}
          onclick={() => (createDraft.type = 'subscription')}
          class="p-2.5 rounded-md border text-center transition-all duration-150 cursor-pointer {createDraft.type ===
          'subscription'
            ? 'bg-brand-50 border-brand-200 text-brand-700 font-medium'
            : 'bg-white border-slate-200 text-slate-600 hover:text-slate-900 hover:bg-slate-50'}"
        >
          外部节点源地址
        </button>
        <button
          type="button"
          aria-pressed={createDraft.type === 'manual'}
          onclick={() => (createDraft.type = 'manual')}
          class="p-2.5 rounded-md border text-center transition-all duration-150 cursor-pointer {createDraft.type ===
          'manual'
            ? 'bg-brand-50 border-brand-200 text-brand-700 font-medium'
            : 'bg-white border-slate-200 text-slate-600 hover:text-slate-900 hover:bg-slate-50'}"
        >
          自建/手动录入节点
        </button>
      </div>
    </div>

    {#if createDraft.type === 'subscription'}
      <div class="space-y-1.5">
        <label for="src-url-input" class="block text-slate-700 font-medium">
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
          class="field w-full px-3 py-2 text-xs font-mono"
        />
        <span class="text-[11px] text-slate-500 block pt-0.5">
          支持 Clash YAML、标准 Base64 协议列表（SS/VMess/VLESS/Trojan/Hysteria2）及 sing-box 原生
          JSON
        </span>
      </div>
    {:else}
      <div class="space-y-1.5">
        <label for="src-content-input" class="block text-slate-700 font-medium">
          节点配置 / 链接
        </label>
        <textarea
          id="src-content-input"
          name="newSourceContent"
          spellcheck="false"
          bind:value={createDraft.content}
          rows="6"
          placeholder="粘贴 vless://… 节点分享链接、Clash YAML 或 sing-box outbound 原生 JSON 结构…"
          class="field w-full p-3 text-xs font-mono leading-relaxed"
        ></textarea>
      </div>
    {/if}

    {#if createError}
      <div
        aria-live="polite"
        class="text-xs px-3 py-2 rounded-md bg-rose-50 border border-rose-200 text-rose-700"
      >
        {createError}
      </div>
    {/if}
  </Drawer>
{/if}
