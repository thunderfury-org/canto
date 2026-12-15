<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import { formatDateTime, formatLocalDateTime } from '../data/listUtils.js';
  import { formatNodeCount, getEffectiveNodes } from '../data/sourceDraft.js';
  import Boxes from 'lucide-svelte/icons/boxes';
  import FileCode2 from 'lucide-svelte/icons/file-code-2';
  import Network from 'lucide-svelte/icons/network';
  import Server from 'lucide-svelte/icons/server';
  import Copy from 'lucide-svelte/icons/copy';
  import Check from 'lucide-svelte/icons/check';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import Eye from 'lucide-svelte/icons/eye';
  import Clock from 'lucide-svelte/icons/clock';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';

  let copiedToken = $state(null);
  let nowMs = $state(Date.now());

  onMount(() => {
    if (store.isAuthenticated) {
      void store.loadStatus();
    }
    const timer = setInterval(() => {
      nowMs = Date.now();
    }, 15000);
    return () => clearInterval(timer);
  });

  async function copyText(text, key) {
    if (!text) return;
    const ok = await copyTextToClipboard(text);
    if (ok) {
      copiedToken = key;
      setTimeout(() => (copiedToken = null), 2000);
    }
  }

  function getTemplateName(tplId) {
    const t = store.templates.find((x) => x.id === tplId);
    return t ? t.name : tplId;
  }

  function getSourceNames(sourceIds) {
    return store.sources.filter((s) => sourceIds.includes(s.id)).map((s) => s.name);
  }

  function formatUptimeFromStart(startedAt, fallbackSecs) {
    const then = Date.parse(startedAt);
    if (!Number.isNaN(then)) {
      return formatUptime(Math.max(0, Math.floor((nowMs - then) / 1000)));
    }
    return formatUptime(fallbackSecs);
  }

  function formatUptime(secs) {
    if (secs == null) return '--';
    const total = Number(secs);
    if (!Number.isFinite(total) || total < 0) return '--';
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    const seconds = Math.floor(total % 60);
    if (hours > 0) return `${hours}h ${minutes}m`;
    if (minutes > 0) return `${minutes}m ${seconds}s`;
    return `${seconds}s`;
  }

  function formatFreshness(value) {
    if (!value) return '尚未刷新';
    const then = Date.parse(value);
    if (Number.isNaN(then)) return String(value);
    const delta = Math.max(0, Math.floor((nowMs - then) / 1000));
    if (delta < 60) return '刚刚';
    if (delta < 3600) return `${Math.floor(delta / 60)} 分钟前`;
    if (delta < 86400) return `${Math.floor(delta / 3600)} 小时前`;
    return `${Math.floor(delta / 86400)} 天前`;
  }

  let latestSourceRefresh = $derived.by(() => {
    const stamps = store.sources
      .map((s) => s.lastUpdated)
      .filter(Boolean)
      .map((value) => Date.parse(value))
      .filter((value) => !Number.isNaN(value));
    if (stamps.length === 0) return null;
    return new Date(Math.max(...stamps)).toISOString();
  });
</script>

<div class="space-y-6">
  <div class="flex flex-wrap items-baseline justify-between gap-2 pb-3 border-b border-[#2e3033]">
    <div>
      <h1 class="text-lg font-semibold tracking-tight text-slate-50">仪表盘</h1>
      <p class="text-xs text-slate-400 mt-0.5">服务运行状态与配置分发概览</p>
    </div>
    {#if store.studioStatus?.startedAt}
      <span
        class="inline-flex items-center gap-1.5 text-[11px] font-mono text-slate-400"
        title="UTC: {formatDateTime(store.studioStatus.startedAt)}"
      >
        <span class="w-1.5 h-1.5 rounded-full bg-emerald-400" aria-hidden="true"></span>
        <span>在线 · 启动于 {formatLocalDateTime(store.studioStatus.startedAt)}</span>
      </span>
    {/if}
  </div>

  {#if store.statusError}
    <div
      aria-live="polite"
      class="text-xs text-rose-300 bg-rose-950/40 border border-rose-800/60 rounded px-3 py-2"
    >
      {store.statusError}
    </div>
  {/if}

  <!-- Summary Metrics Grid -->
  <div class="grid grid-cols-2 lg:grid-cols-4 gap-3">
    <!-- Card 1: Uptime -->
    <div class="surface-card p-4 flex flex-col justify-between gap-2.5">
      <div class="flex items-center justify-between text-xs text-slate-400">
        <span class="font-medium">服务运行时间</span>
        <Clock size={14} class="text-slate-500" aria-hidden="true" />
      </div>
      <div>
        <div class="text-2xl font-semibold text-slate-50 font-mono tabular-nums tracking-tight">
          {formatUptimeFromStart(store.studioStatus?.startedAt, store.studioStatus?.uptimeSecs)}
        </div>
        <div class="text-[11px] text-slate-400 mt-1 font-mono tabular-nums truncate">
          {store.studioStatus?.startedAt
            ? formatLocalDateTime(store.studioStatus.startedAt)
            : '同步中…'}
        </div>
      </div>
    </div>

    <!-- Card 2: Profiles -->
    <a
      href="#/profiles"
      onclick={(e) => {
        e.preventDefault();
        store.navigate('profiles');
      }}
      class="surface-card hover:border-[#5c564e] hover:bg-[#282a2d] p-4 flex flex-col justify-between gap-2.5 text-left transition-colors cursor-pointer group"
    >
      <div class="flex items-center justify-between text-xs text-slate-400">
        <span class="font-medium group-hover:text-slate-200 transition-colors">已发布订阅</span>
        <Boxes
          size={14}
          class="text-slate-500 group-hover:text-slate-300 transition-colors"
          aria-hidden="true"
        />
      </div>
      <div>
        <div class="text-2xl font-semibold text-slate-50 font-mono tabular-nums tracking-tight">
          {store.profiles.length}
        </div>
        <div class="text-[11px] text-slate-400 mt-1 flex items-center justify-between">
          <span>{store.profiles.length > 0 ? '可供网关拉取' : '尚未发布订阅'}</span>
          <ArrowRight
            size={12}
            class="text-slate-500 group-hover:translate-x-0.5 group-hover:text-slate-200 transition-all"
            aria-hidden="true"
          />
        </div>
      </div>
    </a>

    <!-- Card 3: Templates -->
    <a
      href="#/templates"
      onclick={(e) => {
        e.preventDefault();
        store.navigate('templates');
      }}
      class="surface-card hover:border-[#5c564e] hover:bg-[#282a2d] p-4 flex flex-col justify-between gap-2.5 text-left transition-colors cursor-pointer group"
    >
      <div class="flex items-center justify-between text-xs text-slate-400">
        <span class="font-medium group-hover:text-slate-200 transition-colors">配置模板</span>
        <FileCode2
          size={14}
          class="text-slate-500 group-hover:text-slate-300 transition-colors"
          aria-hidden="true"
        />
      </div>
      <div>
        <div class="text-2xl font-semibold text-slate-50 font-mono tabular-nums tracking-tight">
          {store.templates.length}
        </div>
        <div class="text-[11px] text-slate-400 mt-1 flex items-center justify-between">
          <span>DNS / 策略组 / 路由</span>
          <ArrowRight
            size={12}
            class="text-slate-500 group-hover:translate-x-0.5 group-hover:text-slate-200 transition-all"
            aria-hidden="true"
          />
        </div>
      </div>
    </a>

    <!-- Card 4: Nodes & Sources Combined -->
    <a
      href="#/sources"
      onclick={(e) => {
        e.preventDefault();
        store.navigate('sources');
      }}
      class="surface-card hover:border-[#5c564e] hover:bg-[#282a2d] p-4 flex flex-col justify-between gap-2.5 text-left transition-colors cursor-pointer group"
    >
      <div class="flex items-center justify-between text-xs text-slate-400">
        <span class="font-medium group-hover:text-slate-200 transition-colors">汇聚代理节点</span>
        <Server
          size={14}
          class="text-slate-500 group-hover:text-slate-300 transition-colors"
          aria-hidden="true"
        />
      </div>
      <div>
        <div class="text-2xl font-semibold text-slate-50 font-mono tabular-nums tracking-tight">
          {store.totalNodesCount}
        </div>
        <div class="text-[11px] text-slate-400 mt-1 flex items-center justify-between gap-1">
          <span class="truncate"
            >来自 {store.sources.length} 个源 · {formatFreshness(latestSourceRefresh)}</span
          >
          <ArrowRight
            size={12}
            class="text-slate-500 shrink-0 group-hover:translate-x-0.5 group-hover:text-slate-200 transition-all"
            aria-hidden="true"
          />
        </div>
      </div>
    </a>
  </div>

  <!-- Main Content: 2-Column Responsive Bento (Profiles 7 : Sources 5) -->
  <div class="grid grid-cols-1 lg:grid-cols-12 gap-4 items-start">
    <!-- Left Column: Active Profiles (Col 7) -->
    <div class="lg:col-span-7 surface-card overflow-hidden">
      <div class="px-4 py-3 border-b border-[#32302c] flex items-center justify-between">
        <div class="flex items-center gap-2">
          <Boxes size={15} class="text-slate-400" aria-hidden="true" />
          <h2 class="text-sm font-semibold text-slate-100">订阅</h2>
        </div>
        <a
          href="#/profiles"
          onclick={(e) => {
            e.preventDefault();
            store.navigate('profiles');
          }}
          class="text-xs text-slate-300 hover:text-slate-50 transition-colors flex items-center gap-1"
        >
          <span>管理全部</span>
          <ArrowRight size={12} aria-hidden="true" />
        </a>
      </div>

      {#if store.profiles.length === 0}
        <div class="px-6 py-7 text-center space-y-2.5">
          <p class="text-sm font-medium text-slate-200">还没有订阅</p>
          <p class="text-xs text-slate-400 max-w-md mx-auto">
            绑定配置模板与节点源即可生成拉取链接，用于配置网关拉取目标
            <span class="font-mono text-slate-300" translate="no">[singbox].source</span>。
          </p>
          <div class="pt-1">
            <button
              type="button"
              onclick={() => store.navigate('profiles', { subtab: 'new' })}
              class="btn btn-secondary btn-cta"
            >
              <Plus size={13} aria-hidden="true" />
              <span>新建订阅</span>
            </button>
          </div>
        </div>
      {:else}
        <div class="divide-y divide-[#2e3033]">
          {#each store.profiles as prof}
            <div
              class="p-3.5 sm:p-4 hover:bg-[#2a2c2f] transition-colors flex flex-col sm:flex-row sm:items-center justify-between gap-3"
            >
              <div class="space-y-1.5 min-w-0 flex-1">
                <div class="flex items-center gap-2">
                  <span class="font-medium text-slate-100 text-sm truncate">{prof.name}</span>
                </div>
                {#if prof.description}
                  <p class="text-xs text-slate-400 truncate">{prof.description}</p>
                {/if}

                <div class="flex flex-wrap items-center gap-1.5 pt-0.5 text-xs">
                  <span class="text-slate-400">模板:</span>
                  <span class="surface-chip px-2 py-0.5 text-slate-200 font-medium text-[11px]">
                    {getTemplateName(prof.templateId)}
                  </span>
                  {#if prof.sourceIds && prof.sourceIds.length > 0}
                    <span class="text-slate-400 ml-1">节点源:</span>
                    {#each getSourceNames(prof.sourceIds) as sName}
                      <span class="surface-chip px-2 py-0.5 text-slate-300 text-[11px]">
                        {sName}
                      </span>
                    {/each}
                  {/if}
                </div>
              </div>

              <div class="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  onclick={() => copyText(prof.publicUrl, prof.id)}
                  class="btn btn-secondary btn-row"
                >
                  {#if copiedToken === prof.id}
                    <Check size={12} class="text-emerald-400" aria-hidden="true" />
                    <span class="text-emerald-400 font-medium" aria-live="polite">已复制</span>
                  {:else}
                    <Copy size={12} class="text-slate-400" aria-hidden="true" />
                    <span>复制链接</span>
                  {/if}
                </button>

                <button
                  type="button"
                  onclick={() => store.navigate('profiles', { id: prof.id })}
                  class="btn btn-secondary btn-row"
                  title="打开订阅详情"
                >
                  <Eye size={12} aria-hidden="true" />
                  <span>打开</span>
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Right Column: Recent Source Refreshes (Col 5) -->
    <div class="lg:col-span-5 surface-card overflow-hidden">
      <div class="px-4 py-3 border-b border-[#32302c] flex items-center justify-between">
        <div class="flex items-center gap-2">
          <RefreshCw size={15} class="text-slate-400" aria-hidden="true" />
          <h2 class="text-sm font-semibold text-slate-100">节点源最近刷新</h2>
        </div>
        <a
          href="#/sources"
          onclick={(e) => {
            e.preventDefault();
            store.navigate('sources');
          }}
          class="text-xs text-slate-300 hover:text-slate-50 transition-colors flex items-center gap-1"
        >
          <span>管理节点源</span>
          <ArrowRight size={12} aria-hidden="true" />
        </a>
      </div>

      {#if store.sources.length === 0}
        <div class="px-6 py-7 text-center space-y-2.5">
          <p class="text-sm font-medium text-slate-200">还没有节点源</p>
          <p class="text-xs text-slate-400">添加外部节点源或手动录入节点后，即可在订阅中引用。</p>
          <div class="pt-1">
            <button
              type="button"
              onclick={() => store.navigate('sources')}
              class="btn btn-secondary btn-cta"
            >
              <Plus size={13} aria-hidden="true" />
              <span>添加节点源</span>
            </button>
          </div>
        </div>
      {:else}
        <div class="divide-y divide-[#2e3033]">
          {#each store.sources as src}
            <div
              class="px-4 py-3 flex items-center justify-between gap-2.5 text-xs hover:bg-[#2a2c2f] transition-colors"
            >
              <div class="min-w-0 flex-1">
                <div class="font-medium text-slate-100 truncate">{src.name}</div>
                <div class="text-slate-400 mt-0.5 text-[11px] font-mono tabular-nums">
                  {formatNodeCount(getEffectiveNodes(src).length, src.nodes?.length || 0)}
                  {#if src.lastError}
                    <span class="text-rose-400 font-sans"> · {src.lastError}</span>
                  {/if}
                </div>
              </div>
              <div class="flex items-center gap-3 shrink-0">
                <div class="text-right">
                  <div
                    translate="no"
                    class="inline-flex items-center gap-1.5 font-mono text-[11px] {src.status ===
                    'error'
                      ? 'text-rose-300'
                      : 'text-emerald-300'}"
                  >
                    <span
                      class="w-1.5 h-1.5 rounded-full {src.status === 'error'
                        ? 'bg-rose-400'
                        : 'bg-emerald-400'}"
                      aria-hidden="true"
                    ></span>
                    <span>{src.status === 'error' ? 'error' : src.status || 'active'}</span>
                  </div>
                  <div class="text-slate-500 mt-0.5 text-[11px]">
                    {formatFreshness(src.lastUpdated)}
                  </div>
                </div>
                <button
                  type="button"
                  onclick={() => store.navigate('sources', { id: src.id })}
                  class="btn btn-secondary btn-row"
                  title="查看此源解析出来的所有节点"
                >
                  <Eye size={12} aria-hidden="true" />
                  <span>查看节点</span>
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>
