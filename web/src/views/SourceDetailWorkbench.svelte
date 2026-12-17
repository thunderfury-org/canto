<script>
  import { store } from '../data/store.svelte.js';
  import { createStableKeyResolver, formatLocalDateTime } from '../data/listUtils.js';
  import {
    REFRESH_TTL_PRESETS,
    collectAvailableProtocols,
    deriveSourceNodes,
    detectStaleCustomTags,
    emptySourceDraft,
    filterSourceNodes,
    findProfilesUsingSource,
    formatNodeCount,
    formatSourceRefreshSummary,
    formatTtlDuration,
    moveRenameRule,
    pruneStaleCustomTags,
    refreshSelectValue,
    resolveDefaultTtlSecs,
    sourceSaveBlocker,
    validateFilterRegex,
    validateRenameRegex,
  } from '../data/sourceDraft.js';
  import NodeDetailDrawer from '../components/NodeDetailDrawer.svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import Boxes from 'lucide-svelte/icons/boxes';
  import Check from 'lucide-svelte/icons/check';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Search from 'lucide-svelte/icons/search';
  import Server from 'lucide-svelte/icons/server';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import X from 'lucide-svelte/icons/x';

  let {
    activeSource,
    refreshingId = null,
    actionError = '',
    onBack = () => {},
    onRefresh = () => {},
    onDelete = () => {},
    onClearError = () => {},
  } = $props();

  const getRenameRuleKey = createStableKeyResolver('rename_rule');

  let saving = $state(false);
  let discarding = $state(false);
  let savedNotice = $state(false);
  let nodeSearch = $state('');
  let nodeTab = $state('all');
  let selectedOriginalTag = $state(null);
  let trackedSourceId = $state(null);
  let customRefreshMode = $state(false);
  let customRefreshMinutes = $state('10');

  $effect(() => {
    const id = activeSource?.id || null;
    if (id !== trackedSourceId) {
      trackedSourceId = id;
      nodeSearch = '';
      nodeTab = 'all';
      selectedOriginalTag = null;
      savedNotice = false;
      const initialDraft = id ? store.getSourceDraft(id) : emptySourceDraft();
      const selectVal = refreshSelectValue(initialDraft.refreshIntervalSecs);
      customRefreshMode = selectVal === 'custom';
      if (selectVal === 'custom' && initialDraft.refreshIntervalSecs > 0) {
        customRefreshMinutes = String(
          Math.max(1, Math.round(initialDraft.refreshIntervalSecs / 60)),
        );
      } else {
        customRefreshMinutes = '10';
      }
    }
  });

  let activeDraft = $derived.by(() => {
    store.draftEpoch;
    const id = activeSource?.id;
    if (!id) return emptySourceDraft();
    return store.getSourceDraft(id);
  });

  let detailDirty = $derived.by(() => {
    store.draftEpoch;
    const id = activeSource?.id;
    return id ? store.isSourceDirty(id) : false;
  });

  let detailMissing = $derived.by(() => {
    store.draftEpoch;
    const id = activeSource?.id;
    return id ? store.isSourceMissing(id) : false;
  });

  let detailBlocker = $derived(sourceSaveBlocker(activeDraft, activeSource));
  let detailSavable = $derived.by(() => {
    store.draftEpoch;
    const id = activeSource?.id;
    return id ? store.canSaveSource(id) : false;
  });

  let rawNodes = $derived(activeSource?.nodes || []);
  let includeRegexError = $derived(validateFilterRegex(activeDraft.includePattern));
  let excludeRegexError = $derived(validateFilterRegex(activeDraft.excludePattern));
  let availableProtocols = $derived(
    collectAvailableProtocols(rawNodes, activeDraft.excludeProtocols),
  );

  let processedNodes = $derived(deriveSourceNodes(rawNodes, activeDraft));
  let detailEffectiveCount = $derived(processedNodes.filter((n) => n.effective).length);
  let detailFilteredCount = $derived(processedNodes.filter((n) => !n.effective).length);

  let tabFilteredNodes = $derived.by(() => {
    if (nodeTab === 'effective') return processedNodes.filter((n) => n.effective);
    if (nodeTab === 'filtered') return processedNodes.filter((n) => !n.effective);
    return processedNodes;
  });

  let displayNodes = $derived(filterSourceNodes(tabFilteredNodes, nodeSearch));
  let selectedNodeItem = $derived.by(() => {
    if (!selectedOriginalTag) return null;
    return processedNodes.find((n) => n.originalTag === selectedOriginalTag) || null;
  });
  let staleCustomTags = $derived(detectStaleCustomTags(rawNodes, activeDraft.customTags || {}));
  let boundProfiles = $derived(findProfilesUsingSource(activeSource?.id, store.profiles));
  let defaultTtlSecs = $derived(resolveDefaultTtlSecs(store.studioStatus));
  let refreshSelect = $derived(
    customRefreshMode ? 'custom' : refreshSelectValue(activeDraft.refreshIntervalSecs),
  );

  function patchActiveDraft(patch) {
    if (!activeSource?.id) return;
    savedNotice = false;
    onClearError();
    store.editSourceDraft(activeSource.id, patch);
  }

  async function handleSaveSourceDraft() {
    const id = activeSource?.id;
    if (!id || !detailSavable || saving || discarding) return;
    saving = true;
    onClearError();
    try {
      const ok = await store.saveSourceDraft(id);
      if (ok) {
        savedNotice = true;
        setTimeout(() => {
          savedNotice = false;
        }, 2000);
      }
    } finally {
      saving = false;
    }
  }

  async function handleDiscardSourceDraft() {
    const id = activeSource?.id;
    if (!id || (!detailDirty && !detailMissing) || saving || discarding) return;
    discarding = true;
    savedNotice = false;
    onClearError();
    try {
      await store.discardSourceDraft(id);
      const resetDraft = store.getSourceDraft(id);
      const selectVal = refreshSelectValue(resetDraft.refreshIntervalSecs);
      customRefreshMode = selectVal === 'custom';
      if (selectVal === 'custom' && resetDraft.refreshIntervalSecs > 0) {
        customRefreshMinutes = String(Math.max(1, Math.round(resetDraft.refreshIntervalSecs / 60)));
      }
    } finally {
      discarding = false;
    }
  }

  function handleRefreshSelectChange(value) {
    if (value === 'inherit') {
      customRefreshMode = false;
      patchActiveDraft({ refreshIntervalSecs: null });
      return;
    }
    if (value === 'custom') {
      customRefreshMode = true;
      const current = activeDraft.refreshIntervalSecs;
      const mins =
        typeof current === 'number' && current > 0 ? Math.max(1, Math.round(current / 60)) : 10;
      customRefreshMinutes = String(mins);
      patchActiveDraft({ refreshIntervalSecs: mins * 60 });
      return;
    }
    customRefreshMode = false;
    patchActiveDraft({ refreshIntervalSecs: Number(value) });
  }

  function handleCustomMinutesInput(raw) {
    customRefreshMinutes = raw;
    const trimmed = raw.trim();
    if (!trimmed) {
      patchActiveDraft({ refreshIntervalSecs: -1 });
      return;
    }
    const mins = Number(trimmed);
    if (!Number.isFinite(mins) || !Number.isInteger(mins) || mins < 1) {
      patchActiveDraft({ refreshIntervalSecs: -1 });
      return;
    }
    patchActiveDraft({ refreshIntervalSecs: mins * 60 });
  }

  function toggleProtocolBlacklist(proto) {
    const list = activeDraft.excludeProtocols || [];
    const next = list.includes(proto) ? list.filter((p) => p !== proto) : [...list, proto];
    patchActiveDraft({ excludeProtocols: next });
  }

  function handleAddRenameRule() {
    const rules = activeDraft.renameRules || [];
    patchActiveDraft({ renameRules: [...rules, { pattern: '', replacement: '' }] });
  }

  function handleUpdateRenameRule(idx, patch) {
    const rules = (activeDraft.renameRules || []).map((r, i) =>
      i === idx ? { ...r, ...patch } : r,
    );
    patchActiveDraft({ renameRules: rules });
  }

  function handleMoveRenameRule(fromIdx, toIdx) {
    const rules = moveRenameRule(activeDraft.renameRules || [], fromIdx, toIdx);
    patchActiveDraft({ renameRules: rules });
  }

  function handleRemoveRenameRule(idx) {
    const rules = (activeDraft.renameRules || []).filter((_, i) => i !== idx);
    patchActiveDraft({ renameRules: rules });
  }

  function handleCustomNameChange(originalTag, val) {
    const customTags = { ...(activeDraft.customTags || {}) };
    if (!val || !val.trim()) {
      delete customTags[originalTag];
    } else {
      customTags[originalTag] = val;
    }
    patchActiveDraft({ customTags });
  }

  function handlePruneStaleMappings() {
    const pruned = pruneStaleCustomTags(rawNodes, activeDraft.customTags || {});
    patchActiveDraft({ customTags: pruned });
  }
</script>

<!-- Full-Width Node Source Detail Workbench -->
<div class="space-y-4">
  <!-- Breadcrumb & Destructive Guard -->
  <div class="flex items-center justify-between gap-3">
    <button
      type="button"
      onclick={() => onBack()}
      class="text-xs text-slate-400 hover:text-slate-100 transition-colors flex items-center gap-1.5 py-1 px-2 rounded hover:bg-[#242628] -ml-2 cursor-pointer"
    >
      <ArrowLeft size={14} aria-hidden="true" />
      <span>返回节点源列表</span>
    </button>

    <button
      type="button"
      onclick={() => onDelete(activeSource)}
      class="btn btn-secondary btn-danger btn-row"
      title="删除此节点源"
    >
      <Trash2 size={12} aria-hidden="true" />
      <span>删除</span>
    </button>
  </div>

  {#if actionError || store.sourceSaveError}
    <div
      aria-live="polite"
      class="p-2.5 bg-rose-950/60 border border-rose-800/60 rounded text-xs text-rose-300 flex items-center gap-2"
    >
      <AlertCircle size={14} class="shrink-0" aria-hidden="true" />
      <span>{actionError || store.sourceSaveError}</span>
    </div>
  {/if}

  <!-- Workbench Top Bar: Identity, Status & Explicit Save / Discard / Refresh -->
  <div class="surface-card p-3.5 sm:p-4 space-y-2.5">
    <div class="flex flex-col md:flex-row md:items-center md:justify-between gap-3">
      <div class="min-w-0 flex-1 space-y-1.5">
        <div class="flex items-center gap-2 flex-wrap">
          <h1 class="text-base font-semibold text-slate-50 truncate">
            {activeDraft.name.trim() || activeSource.name || '未命名节点源'}
          </h1>
          <span class="surface-chip px-2 py-0.5 text-[11px] font-mono text-slate-200">
            {activeDraft.type === 'subscription' ? '外部节点源' : '自建/手动源'}
          </span>
          <span
            class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded font-mono text-[11px] {activeSource.status ===
            'error'
              ? 'bg-rose-950/70 text-rose-300 border border-rose-800/60'
              : 'bg-emerald-950/60 text-emerald-300 border border-emerald-800/60'}"
          >
            <span
              class="w-1.5 h-1.5 rounded-full {activeSource.status === 'error'
                ? 'bg-rose-400'
                : 'bg-emerald-400'}"
              aria-hidden="true"
            ></span>
            <span>{activeSource.status === 'error' ? '异常' : '正常'}</span>
          </span>
          <span class="text-xs text-slate-300 font-mono tabular-nums">
            {formatNodeCount(detailEffectiveCount, rawNodes.length)}
          </span>
          <span class="text-[11px] text-slate-400 tabular-nums">
            更新于 {formatLocalDateTime(activeSource.lastUpdated)}
          </span>
          {#if activeSource.type === 'subscription'}
            <span class="surface-chip px-2 py-0.5 text-[11px] font-mono text-slate-300">
              {formatSourceRefreshSummary(activeSource.refreshIntervalSecs, defaultTtlSecs)}
            </span>
          {/if}
        </div>

        {#if boundProfiles.length > 0}
          <div class="text-xs text-slate-400 flex items-center gap-1.5">
            <Boxes size={12} class="text-slate-500 shrink-0" aria-hidden="true" />
            <span>
              已关联订阅:
              <span class="text-slate-200 font-medium">
                {boundProfiles.map((p) => p.name).join('、')}
              </span>
            </span>
          </div>
        {/if}

        {#if activeSource.lastError}
          <div class="text-xs text-rose-300 flex items-center gap-1.5">
            <AlertCircle size={13} class="shrink-0" aria-hidden="true" />
            <span>{activeSource.lastError}</span>
          </div>
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-2 shrink-0 md:self-center">
        <span aria-live="polite" class="inline-flex items-center gap-1">
          {#if detailDirty}
            <span class="text-xs text-amber-300 font-mono">● 未保存</span>
          {:else if savedNotice}
            <span class="text-xs text-emerald-400 flex items-center gap-1 font-mono">
              <Check size={13} aria-hidden="true" /> 已保存
            </span>
          {/if}
        </span>
        {#if detailMissing}
          <span class="text-xs text-rose-300">节点源已不在服务器上</span>
        {/if}
        {#if detailDirty && detailBlocker}
          <span aria-live="polite" class="text-xs text-rose-300 font-mono">{detailBlocker}</span>
        {/if}

        <button
          type="button"
          onclick={() => onRefresh(activeSource.id)}
          disabled={refreshingId === activeSource.id || saving || discarding || detailMissing}
          class="btn btn-secondary"
          title="按已保存的来源配置重新拉取或解析原始节点"
        >
          <RefreshCw
            size={13}
            aria-hidden="true"
            class={refreshingId === activeSource.id ? 'animate-spin' : ''}
          />
          <span>{refreshingId === activeSource.id ? '刷新中…' : '刷新'}</span>
        </button>

        {#if detailDirty || detailMissing}
          <button
            type="button"
            onclick={handleDiscardSourceDraft}
            disabled={saving || discarding}
            class="btn btn-secondary"
          >
            {discarding ? '恢复中…' : '放弃'}
          </button>
        {/if}

        <button
          type="button"
          onclick={handleSaveSourceDraft}
          disabled={!detailSavable || saving || discarding}
          class="btn btn-primary"
        >
          {saving ? '保存中…' : '保存'}
        </button>
      </div>
    </div>
  </div>

  <!-- Source Configuration Draft Panel -->
  <section class="surface-card p-4 sm:p-5 text-xs">
    <div class="grid grid-cols-1 lg:grid-cols-12 gap-5">
      <!-- Left Column: Basic Source Identity & Prefix -->
      <div class="lg:col-span-6 space-y-4">
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <div class="space-y-1.5">
            <label for="detail-src-name" class="block text-slate-300 font-medium">节点源名称</label>
            <input
              id="detail-src-name"
              name="sourceName"
              type="text"
              autocomplete="off"
              value={activeDraft.name}
              oninput={(event) => patchActiveDraft({ name: event.currentTarget.value })}
              placeholder="例如：主力机场 或 香港自建专线…"
              class="field w-full px-3 py-1.5 text-xs font-semibold"
            />
          </div>

          <div class="space-y-1.5">
            <span class="block text-slate-300 font-medium">来源类型</span>
            <div class="surface-well grid grid-cols-2 gap-1 p-0.5">
              <button
                type="button"
                aria-pressed={activeDraft.type === 'subscription'}
                onclick={() => patchActiveDraft({ type: 'subscription' })}
                class="py-1 px-2 rounded text-center transition-colors cursor-pointer {activeDraft.type ===
                'subscription'
                  ? 'bg-[#2c2e31] text-slate-50 font-medium border border-[#4c4842]'
                  : 'text-slate-400 hover:text-slate-200 border border-transparent'}"
              >
                外部订阅
              </button>
              <button
                type="button"
                aria-pressed={activeDraft.type === 'manual'}
                onclick={() => patchActiveDraft({ type: 'manual' })}
                class="py-1 px-2 rounded text-center transition-colors cursor-pointer {activeDraft.type ===
                'manual'
                  ? 'bg-[#2c2e31] text-slate-50 font-medium border border-[#4c4842]'
                  : 'text-slate-400 hover:text-slate-200 border border-transparent'}"
              >
                手动录入
              </button>
            </div>
          </div>
        </div>

        {#if activeDraft.type === 'subscription'}
          <div class="space-y-1.5">
            <label for="detail-src-url" class="block text-slate-300 font-medium">
              节点源地址 (URL)
            </label>
            <input
              id="detail-src-url"
              name="sourceUrl"
              type="url"
              autocomplete="off"
              spellcheck="false"
              value={activeDraft.url}
              oninput={(event) => patchActiveDraft({ url: event.currentTarget.value })}
              placeholder="https://airport.com/api/v1/client/subscribe?token=xxx…"
              class="field w-full px-3 py-1.5 text-xs font-mono"
            />
            <span class="text-[11px] text-slate-400 block">
              支持 Clash YAML、Base64 列表与 sing-box 原生 JSON；仅地址变更时重新拉取远程内容。
            </span>
          </div>

          <div class="space-y-1.5 pt-2 border-t border-[#2e3033]">
            <div class="flex items-center justify-between gap-2">
              <label for="detail-src-refresh-ttl" class="text-slate-300 font-medium">
                自动更新周期
              </label>
              <span class="text-[11px] text-slate-400">
                仅在请求 `/sub/:token` 且超过周期时惰性更新
              </span>
            </div>
            <div class="flex items-center gap-2">
              <select
                id="detail-src-refresh-ttl"
                name="sourceRefreshTtl"
                value={refreshSelect}
                onchange={(event) => handleRefreshSelectChange(event.currentTarget.value)}
                class="field flex-1 px-3 py-1.5 text-xs"
              >
                <option value="inherit">
                  跟随全局默认（{defaultTtlSecs === 0
                    ? '已关闭'
                    : formatTtlDuration(defaultTtlSecs)}）
                </option>
                <option value="0">关闭自动更新（仅手动刷新）</option>
                {#each REFRESH_TTL_PRESETS as presetSecs}
                  <option value={String(presetSecs)}>{formatTtlDuration(presetSecs)}</option>
                {/each}
                <option value="custom">自定义（分钟）</option>
              </select>

              {#if refreshSelect === 'custom'}
                <div class="flex items-center gap-1.5 shrink-0">
                  <input
                    id="detail-src-refresh-custom-mins"
                    name="sourceRefreshCustomMinutes"
                    type="number"
                    min="1"
                    step="1"
                    value={customRefreshMinutes}
                    oninput={(event) => handleCustomMinutesInput(event.currentTarget.value)}
                    aria-label="自定义自动更新分钟数"
                    class="field w-24 px-2.5 py-1.5 text-xs font-mono tabular-nums"
                  />
                  <span class="text-slate-400 text-xs">分钟</span>
                </div>
              {/if}
            </div>
          </div>
        {:else}
          <div class="space-y-1.5">
            <label for="detail-src-content" class="block text-slate-300 font-medium">
              节点配置 / 链接
            </label>
            <textarea
              id="detail-src-content"
              name="sourceContent"
              spellcheck="false"
              rows="5"
              value={activeDraft.content}
              oninput={(event) => patchActiveDraft({ content: event.currentTarget.value })}
              placeholder="粘贴 vless://… 节点分享链接、Clash YAML 或 sing-box outbound 原生 JSON 结构…"
              class="field w-full p-2.5 text-xs font-mono leading-relaxed"
            ></textarea>
            <span class="text-[11px] text-slate-400 block">
              保存时仅当手动内容变更才重新解析；仅改名或调整过滤规则时保留既有原始节点。
            </span>
          </div>
        {/if}

        <!-- Source Prefix Input -->
        <div class="space-y-1.5 pt-2 border-t border-[#2e3033]">
          <div class="flex items-center justify-between gap-2">
            <label for="detail-src-prefix" class="text-slate-300 font-medium">节点源前缀</label>
            <span class="text-[11px] text-slate-400">拼接在生效节点标签最前方（保留尾部空格）</span>
          </div>
          <input
            id="detail-src-prefix"
            name="sourcePrefix"
            type="text"
            autocomplete="off"
            spellcheck="false"
            value={activeDraft.prefix}
            oninput={(event) => patchActiveDraft({ prefix: event.currentTarget.value })}
            placeholder="例如：[主力] 或 香港专线- （留空不拼接）…"
            class="field w-full px-3 py-1.5 text-xs font-mono"
          />
        </div>
      </div>

      <!-- Right Column: Non-Destructive Filters & Batch Rename -->
      <div class="lg:col-span-6 lg:border-l lg:border-[#2e3033] lg:pl-5 space-y-4">
        <div class="space-y-2">
          <div class="flex items-center justify-between gap-2">
            <h3 class="text-xs font-semibold text-slate-100">非破坏性过滤</h3>
            <span class="text-[11px] text-slate-400">保留全部原始节点，仅标注拦截状态</span>
          </div>

          <div class="space-y-1.5">
            <span class="text-slate-300 font-medium block">协议黑名单（点击切换拉黑/放行）</span>
            <div class="flex flex-wrap gap-1.5">
              {#each availableProtocols as proto}
                {@const isBlacklisted = (activeDraft.excludeProtocols || []).includes(proto)}
                <button
                  type="button"
                  onclick={() => toggleProtocolBlacklist(proto)}
                  class="px-2.5 py-1 rounded text-xs font-mono transition-colors cursor-pointer border inline-flex items-center gap-1.5 {isBlacklisted
                    ? 'bg-rose-950/60 border-rose-800/80 text-rose-200 font-medium'
                    : 'surface-well text-slate-300 hover:border-[#5c564e] hover:text-slate-100'}"
                  aria-pressed={isBlacklisted}
                >
                  <span
                    class="w-1.5 h-1.5 rounded-full {isBlacklisted
                      ? 'bg-rose-400'
                      : 'bg-slate-500'}"
                    aria-hidden="true"
                  ></span>
                  <span>{proto}</span>
                  {#if isBlacklisted}
                    <span class="text-[10px] text-rose-300 font-sans">已屏蔽</span>
                  {/if}
                </button>
              {/each}
            </div>
          </div>

          <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 pt-1">
            <div class="space-y-1">
              <label for="detail-src-include" class="text-slate-300 font-medium block">
                包含正则 <span class="text-[11px] font-normal text-slate-400">(默认忽略大小写)</span
                >
              </label>
              <input
                id="detail-src-include"
                name="sourceIncludePattern"
                type="text"
                autocomplete="off"
                spellcheck="false"
                value={activeDraft.includePattern}
                oninput={(event) => patchActiveDraft({ includePattern: event.currentTarget.value })}
                placeholder="如：(?i)(港|hk)（留空放行全部）…"
                class="field w-full px-2.5 py-1.5 text-xs font-mono {includeRegexError
                  ? 'border-rose-600'
                  : ''}"
              />
              {#if includeRegexError}
                <span aria-live="polite" class="text-[11px] text-rose-400 block"
                  >{includeRegexError}</span
                >
              {/if}
            </div>

            <div class="space-y-1">
              <label for="detail-src-exclude" class="text-slate-300 font-medium block">
                排除正则 <span class="text-[11px] font-normal text-slate-400">(默认忽略大小写)</span
                >
              </label>
              <input
                id="detail-src-exclude"
                name="sourceExcludePattern"
                type="text"
                autocomplete="off"
                spellcheck="false"
                value={activeDraft.excludePattern}
                oninput={(event) => patchActiveDraft({ excludePattern: event.currentTarget.value })}
                placeholder="如：(官网|到期|剩余)（留空不排除）…"
                class="field w-full px-2.5 py-1.5 text-xs font-mono {excludeRegexError
                  ? 'border-rose-600'
                  : ''}"
              />
              {#if excludeRegexError}
                <span aria-live="polite" class="text-[11px] text-rose-400 block"
                  >{excludeRegexError}</span
                >
              {/if}
            </div>
          </div>

          {#if rawNodes.length > 0 && detailEffectiveCount === 0}
            <div
              aria-live="polite"
              class="p-2.5 rounded bg-amber-950/40 border border-amber-800/50 text-amber-300 text-xs flex items-center gap-2"
            >
              <AlertCircle size={14} class="shrink-0" aria-hidden="true" />
              <span
                >当前过滤规则已过滤全部节点（生效节点数为
                0）。保存后下游配置编译将安全回退直连出站。</span
              >
            </div>
          {/if}
        </div>

        <!-- Batch Rename Rules List -->
        <div class="space-y-2 pt-3 border-t border-[#2e3033]">
          <div class="flex items-center justify-between gap-2">
            <div>
              <span class="text-slate-200 font-semibold block">批量正则重命名</span>
              <span class="text-[11px] text-slate-400"
                >按顺序全局替换，支持 $1 捕获组；同名自动追加 -2/-3</span
              >
            </div>
            <button
              type="button"
              onclick={handleAddRenameRule}
              class="btn btn-secondary btn-row shrink-0"
            >
              <Plus size={12} aria-hidden="true" />
              <span>添加规则</span>
            </button>
          </div>

          {#if (activeDraft.renameRules || []).length === 0}
            <div class="surface-well border-dashed p-3 text-center text-xs text-slate-400">
              暂无批量重命名规则
            </div>
          {:else}
            <div class="space-y-2">
              {#each activeDraft.renameRules as rule, idx (getRenameRuleKey(rule, idx))}
                {@const ruleErr = validateRenameRegex(rule.pattern)}
                <div class="surface-well p-2.5 space-y-2">
                  <div class="flex items-center justify-between gap-2">
                    <span class="text-xs font-mono tabular-nums font-semibold text-slate-300"
                      >规则 #{idx + 1}</span
                    >
                    <div class="flex items-center gap-1">
                      <button
                        type="button"
                        disabled={idx === 0}
                        onclick={() => handleMoveRenameRule(idx, idx - 1)}
                        class="btn btn-secondary btn-row"
                        title="上移此规则"
                        aria-label="上移规则 {idx + 1}"
                      >
                        <ArrowUp size={12} aria-hidden="true" />
                        <span>上移</span>
                      </button>
                      <button
                        type="button"
                        disabled={idx === activeDraft.renameRules.length - 1}
                        onclick={() => handleMoveRenameRule(idx, idx + 1)}
                        class="btn btn-secondary btn-row"
                        title="下移此规则"
                        aria-label="下移规则 {idx + 1}"
                      >
                        <ArrowDown size={12} aria-hidden="true" />
                        <span>下移</span>
                      </button>
                      <button
                        type="button"
                        onclick={() => handleRemoveRenameRule(idx)}
                        class="btn btn-secondary btn-danger btn-row"
                        title="删除此规则"
                        aria-label="删除规则 {idx + 1}"
                      >
                        <Trash2 size={12} aria-hidden="true" />
                        <span>删除</span>
                      </button>
                    </div>
                  </div>

                  <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                    <div class="space-y-1">
                      <label for="detail-rename-pat-{idx}" class="text-[11px] text-slate-400">
                        匹配正则
                      </label>
                      <input
                        id="detail-rename-pat-{idx}"
                        name="renamePattern-{idx}"
                        type="text"
                        autocomplete="off"
                        spellcheck="false"
                        value={rule.pattern}
                        oninput={(e) =>
                          handleUpdateRenameRule(idx, { pattern: e.currentTarget.value })}
                        placeholder="如：(?i)hk-(\\d+)…"
                        class="field w-full px-2.5 py-1 text-xs font-mono {ruleErr
                          ? 'border-rose-600'
                          : ''}"
                      />
                      {#if ruleErr}
                        <span aria-live="polite" class="text-[10px] text-rose-400 block"
                          >{ruleErr}</span
                        >
                      {/if}
                    </div>
                    <div class="space-y-1">
                      <label for="detail-rename-rep-{idx}" class="text-[11px] text-slate-400">
                        替换文本
                      </label>
                      <input
                        id="detail-rename-rep-{idx}"
                        name="renameReplacement-{idx}"
                        type="text"
                        autocomplete="off"
                        spellcheck="false"
                        value={rule.replacement}
                        oninput={(e) =>
                          handleUpdateRenameRule(idx, { replacement: e.currentTarget.value })}
                        placeholder="如：香港 $1…"
                        class="field w-full px-2.5 py-1 text-xs font-mono"
                      />
                    </div>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      </div>
    </div>
  </section>

  <!-- Stale Custom Renames Banner -->
  {#if staleCustomTags.length > 0}
    <div
      aria-live="polite"
      class="p-3 rounded border border-amber-800/60 bg-amber-950/30 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5"
    >
      <div class="flex items-center gap-2 min-w-0">
        <AlertCircle size={15} class="text-amber-400 shrink-0" aria-hidden="true" />
        <span class="text-xs text-amber-200 tabular-nums">
          检测到 {staleCustomTags.length} 条已失效的单节点改名映射（对应原始节点已不存在）
        </span>
      </div>
      <button
        type="button"
        onclick={handlePruneStaleMappings}
        class="btn btn-secondary btn-row shrink-0"
      >
        <Trash2 size={12} aria-hidden="true" />
        <span>一键清理失效映射</span>
      </button>
    </div>
  {/if}

  <!-- Nodes Table Panel -->
  <section class="surface-card overflow-hidden">
    <div
      class="px-4 py-3 border-b border-[#32302c] flex flex-col sm:flex-row sm:items-center justify-between gap-3"
    >
      <div class="flex items-center gap-3 flex-wrap">
        <div class="flex items-center gap-1.5">
          <Server size={15} class="text-slate-400 shrink-0" aria-hidden="true" />
          <h2 class="text-sm font-semibold text-slate-100">节点列表</h2>
        </div>

        <!-- Tab Switcher: 全部 / 生效 / 已过滤 -->
        <div class="surface-well flex items-center gap-0.5 p-0.5 text-xs tabular-nums">
          <button
            type="button"
            aria-pressed={nodeTab === 'all'}
            onclick={() => (nodeTab = 'all')}
            class="px-2.5 py-1 rounded transition-colors cursor-pointer {nodeTab === 'all'
              ? 'bg-[#2c2e31] text-slate-50 font-medium'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            全部 ({rawNodes.length})
          </button>
          <button
            type="button"
            aria-pressed={nodeTab === 'effective'}
            onclick={() => (nodeTab = 'effective')}
            class="px-2.5 py-1 rounded transition-colors cursor-pointer {nodeTab === 'effective'
              ? 'bg-[#2c2e31] text-slate-50 font-medium'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            生效 ({detailEffectiveCount})
          </button>
          <button
            type="button"
            aria-pressed={nodeTab === 'filtered'}
            onclick={() => (nodeTab = 'filtered')}
            class="px-2.5 py-1 rounded transition-colors cursor-pointer {nodeTab === 'filtered'
              ? 'bg-[#2c2e31] text-slate-50 font-medium'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            已过滤 ({detailFilteredCount})
          </button>
        </div>
      </div>

      <div
        class="field-group flex items-center gap-2 bg-[#141618] px-2.5 py-1.5 rounded border border-[#3c3a36] sm:w-80"
      >
        <Search size={13} class="text-slate-400 shrink-0" aria-hidden="true" />
        <input
          type="text"
          name="nodeSearch"
          autocomplete="off"
          spellcheck="false"
          bind:value={nodeSearch}
          aria-label="搜索节点标签、协议、服务器或端口"
          placeholder="搜索标签、协议、服务器或端口…"
          class="bg-transparent text-xs text-slate-200 placeholder-slate-500 w-full focus:outline-none font-mono"
        />
        {#if nodeSearch}
          <button
            type="button"
            onclick={() => (nodeSearch = '')}
            class="text-slate-500 hover:text-slate-300 p-0.5"
            aria-label="清空节点搜索"
          >
            <X size={12} aria-hidden="true" />
          </button>
        {/if}
      </div>
    </div>

    {#if displayNodes.length === 0}
      <div class="py-12 text-center text-xs text-slate-400 font-mono">
        {#if nodeSearch}
          未匹配到符合搜索关键字的节点
        {:else if nodeTab === 'effective'}
          当前规则下暂无生效节点
        {:else if nodeTab === 'filtered'}
          当前暂无已过滤节点
        {:else}
          该节点源尚未包含任何原始节点，请尝试点击顶栏「刷新」
        {/if}
      </div>
    {:else}
      <div class="overflow-x-auto">
        <table class="w-full text-xs text-left text-slate-300">
          <thead
            class="bg-[#1b1d1f] text-slate-400 font-mono border-b border-[#32302c] text-[11px]"
          >
            <tr>
              <th class="py-2.5 px-4 min-w-[200px]">节点标签</th>
              <th class="py-2.5 px-3 min-w-[90px]">协议</th>
              <th class="py-2.5 px-3 min-w-[95px]">状态</th>
              <th class="py-2.5 px-3 min-w-[160px]">服务器与端口</th>
              <th class="py-2.5 px-3 min-w-[120px]">特性</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-[#2e3033] font-mono text-[11px]">
            {#each displayNodes as { node, originalTag, finalTag, effective, reason } (`${originalTag}::${finalTag}`)}
              <tr
                class="transition-colors [content-visibility:auto] {effective
                  ? 'hover:bg-[#2a2c2f]'
                  : 'opacity-60 bg-[#181a1c]/60 hover:opacity-85 hover:bg-[#242628]'}"
              >
                <td
                  class="py-2.5 px-4 font-sans font-medium flex items-center gap-1.5 {effective
                    ? 'text-slate-100'
                    : 'text-slate-400'}"
                >
                  <Server size={11} class="text-slate-500 shrink-0" aria-hidden="true" />
                  <div class="min-w-0">
                    <button
                      type="button"
                      onclick={() => (selectedOriginalTag = originalTag)}
                      class="text-left break-all hover:underline cursor-pointer bg-transparent border-0 p-0 {effective
                        ? 'text-slate-100 font-semibold'
                        : 'text-slate-400'}"
                    >
                      {finalTag}
                    </button>
                    {#if effective && originalTag !== finalTag}
                      <div
                        class="text-[10px] text-slate-500 font-mono truncate"
                        title="原始标签: {originalTag}"
                      >
                        原始: {originalTag}
                      </div>
                    {/if}
                  </div>
                  {#if activeDraft.customTags?.[originalTag]}
                    <span
                      class="ml-1.5 px-1 py-0.5 rounded text-[10px] font-mono bg-amber-950/60 border border-amber-800/60 text-amber-300 shrink-0"
                      title="已配置单节点自定义名称"
                    >
                      手动改名
                    </span>
                  {/if}
                </td>
                <td class="py-2.5 px-3">
                  <span class="surface-chip px-1.5 py-0.5 text-[10px] font-mono text-slate-200">
                    {node.type}
                  </span>
                </td>
                <td class="py-2.5 px-3">
                  {#if effective}
                    <span
                      class="px-1.5 py-0.5 rounded text-[10px] font-mono bg-emerald-950/60 border border-emerald-800/60 text-emerald-300"
                    >
                      生效
                    </span>
                  {:else if reason === '协议黑名单'}
                    <span
                      class="px-1.5 py-0.5 rounded text-[10px] font-mono bg-rose-950/70 border border-rose-800/60 text-rose-300"
                    >
                      协议屏蔽
                    </span>
                  {:else if reason === '未命中包含'}
                    <span
                      class="px-1.5 py-0.5 rounded text-[10px] font-mono bg-amber-950/70 border border-amber-800/60 text-amber-300"
                    >
                      未命中包含
                    </span>
                  {:else if reason === '命中排除'}
                    <span
                      class="px-1.5 py-0.5 rounded text-[10px] font-mono bg-rose-950/70 border border-rose-800/60 text-rose-300"
                    >
                      命中排除
                    </span>
                  {/if}
                </td>
                <td class="py-2.5 px-3 text-slate-300">
                  <span class="break-all"
                    >{node.server || '-'}{node.server_port != null
                      ? `:${node.server_port}`
                      : ''}</span
                  >
                </td>
                <td class="py-2.5 px-3 text-slate-400 text-[10px]">
                  {#if node.tls?.reality}
                    <span class="text-emerald-400 font-semibold">Reality</span>
                  {:else if node.tls?.enabled}
                    <span class="text-slate-300">TLS ({node.tls.server_name || 'SNI'})</span>
                  {:else}
                    <span>-</span>
                  {/if}
                  {#if node.transport?.type}
                    <span class="ml-1 surface-chip px-1 text-slate-300">
                      {node.transport.type}
                    </span>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  </section>
</div>

{#if selectedNodeItem}
  <NodeDetailDrawer
    node={selectedNodeItem.node}
    effective={selectedNodeItem.effective}
    originalTag={selectedNodeItem.originalTag}
    finalTag={selectedNodeItem.finalTag}
    reason={selectedNodeItem.reason}
    customName={activeDraft.customTags?.[selectedNodeItem.originalTag] || ''}
    oncustomnamechange={handleCustomNameChange}
    onclose={() => (selectedOriginalTag = null)}
  />
{/if}
