<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import { resolveStudioSubscriptionUrl } from '../data/profileShare.js';
  import { formatDateTime } from '../data/listUtils.js';
  import { formatNodeCount, getEffectiveNodes } from '../data/sourceDraft.js';
  import EmptyState from '../components/EmptyState.svelte';
  import ProfileQrModal from '../components/ProfileQrModal.svelte';
  import SkeletonBlock from '../components/SkeletonBlock.svelte';
  import TruncatedText from '../components/TruncatedText.svelte';
  import Boxes from 'lucide-svelte/icons/boxes';
  import FileCode2 from 'lucide-svelte/icons/file-code-2';
  import Network from 'lucide-svelte/icons/network';
  import Server from 'lucide-svelte/icons/server';
  import Copy from 'lucide-svelte/icons/copy';
  import Check from 'lucide-svelte/icons/check';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import Eye from 'lucide-svelte/icons/eye';
  import QrCode from 'lucide-svelte/icons/qr-code';
  import Clock from 'lucide-svelte/icons/clock';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';

  let copiedToken = $state(null);
  let qrProfileId = $state(null);
  let nowMs = $state(Date.now());

  let qrProfile = $derived(
    qrProfileId ? store.profiles.find((p) => p.id === qrProfileId) || null : null,
  );
  let qrIsDirty = $derived(
    Boolean(qrProfile && store.selectedProfileId === qrProfile.id && store.hasDirtySubscription),
  );

  function subscriptionUrlOf(prof) {
    const origin = typeof window !== 'undefined' ? window.location.origin : '';
    return resolveStudioSubscriptionUrl(prof, origin);
  }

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
      store.notify('已复制订阅地址');
      setTimeout(() => (copiedToken = null), 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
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

  let showStatsSkeleton = $derived(
    store.statusLoading && !store.studioStatus && !store.statusError,
  );
</script>

<div class="space-y-6">
  <div class="flex items-center justify-between">
    <h1 class="text-lg font-semibold text-slate-900 tracking-tight">仪表盘</h1>
  </div>

  {#if store.statusError}
    <div
      aria-live="polite"
      class="text-xs text-rose-700 bg-rose-50 border border-rose-200 rounded-lg px-4 py-3 flex items-center justify-between gap-3"
    >
      <div class="flex items-center gap-2 min-w-0">
        <AlertCircle size={15} class="text-rose-600 shrink-0" aria-hidden="true" />
        <span class="truncate">{store.statusError}</span>
      </div>
      <button
        type="button"
        onclick={() => store.loadStatus()}
        disabled={store.statusLoading}
        class="btn btn-secondary shrink-0"
      >
        <RefreshCw size={12} class={store.statusLoading ? 'animate-spin' : ''} aria-hidden="true" />
        <span>重试</span>
      </button>
    </div>
  {/if}

  <!-- 4-Card Symmetric Stats Grid -->
  {#if showStatsSkeleton}
    <SkeletonBlock variant="stats" />
  {:else}
    <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-5">
      <!-- Card 1: Uptime -->
      <div
        class="bg-white border border-slate-200 rounded-lg p-5 flex items-center justify-between gap-3"
      >
        <div class="min-w-0 flex-1">
          <div class="text-xs font-medium text-slate-500">服务运行时间</div>
          <div class="text-2xl font-bold text-slate-900 mt-1.5 font-mono tabular-nums">
            {formatUptimeFromStart(store.studioStatus?.startedAt, store.studioStatus?.uptimeSecs)}
          </div>
          <div class="text-xs text-slate-500 mt-1.5 font-mono tabular-nums">
            {#if store.studioStatus?.startedAt}
              <TruncatedText
                text={formatDateTime(store.studioStatus.startedAt)}
                className="text-xs text-slate-500 font-mono tabular-nums"
              />
            {:else}
              <span>同步中…</span>
            {/if}
          </div>
        </div>
        <div
          class="w-10 h-10 rounded-md bg-slate-50 border border-slate-200 flex items-center justify-center text-slate-500 shrink-0"
        >
          <Clock size={18} aria-hidden="true" />
        </div>
      </div>

      <!-- Card 2: Profiles -->
      <a
        href="#/profiles"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('profiles');
        }}
        class="bg-white border border-slate-200 hover:border-slate-300 hover:bg-slate-50/70 rounded-lg p-5 flex items-center justify-between gap-3 text-left transition-all duration-150 cursor-pointer group w-full"
      >
        <div class="min-w-0 flex-1">
          <div
            class="text-xs font-medium text-slate-500 group-hover:text-slate-700 transition-colors"
          >
            订阅
          </div>
          <div class="text-2xl font-bold text-slate-900 mt-1.5 font-mono tabular-nums">
            {store.profiles.length}
          </div>
          <div class="text-xs text-slate-500 mt-1.5">已发布的订阅</div>
        </div>
        <div
          class="w-10 h-10 rounded-md bg-slate-50 border border-slate-200 flex items-center justify-center text-slate-500 group-hover:text-brand-600 group-hover:border-brand-200 transition-colors shrink-0"
        >
          <Boxes size={18} aria-hidden="true" />
        </div>
      </a>

      <!-- Card 3: Templates -->
      <a
        href="#/templates"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('templates');
        }}
        class="bg-white border border-slate-200 hover:border-slate-300 hover:bg-slate-50/70 rounded-lg p-5 flex items-center justify-between gap-3 text-left transition-all duration-150 cursor-pointer group w-full"
      >
        <div class="min-w-0 flex-1">
          <div
            class="text-xs font-medium text-slate-500 group-hover:text-slate-700 transition-colors"
          >
            配置模板库
          </div>
          <div class="text-2xl font-bold text-slate-900 mt-1.5 font-mono tabular-nums">
            {store.templates.length}
          </div>
          <div class="text-xs text-slate-500 mt-1.5">DNS / 策略组 / 路由</div>
        </div>
        <div
          class="w-10 h-10 rounded-md bg-slate-50 border border-slate-200 flex items-center justify-center text-slate-500 group-hover:text-brand-600 group-hover:border-brand-200 transition-colors shrink-0"
        >
          <FileCode2 size={18} aria-hidden="true" />
        </div>
      </a>

      <!-- Card 4: Nodes & Sources Combined -->
      <a
        href="#/sources"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('sources');
        }}
        class="bg-white border border-slate-200 hover:border-slate-300 hover:bg-slate-50/70 rounded-lg p-5 flex items-center justify-between gap-3 text-left transition-all duration-150 cursor-pointer group w-full"
      >
        <div class="min-w-0 flex-1">
          <div
            class="text-xs font-medium text-slate-500 group-hover:text-slate-700 transition-colors"
          >
            汇聚代理节点
          </div>
          <div class="text-2xl font-bold text-slate-900 mt-1.5 font-mono tabular-nums">
            {store.totalNodesCount}
          </div>
          <div class="text-xs text-slate-500 mt-1.5">
            <TruncatedText
              text="来自 {store.sources.length} 个源 · {formatFreshness(latestSourceRefresh)}"
              className="text-xs text-slate-500"
            />
          </div>
        </div>
        <div
          class="w-10 h-10 rounded-md bg-slate-50 border border-slate-200 flex items-center justify-center text-slate-500 group-hover:text-brand-600 group-hover:border-brand-200 transition-colors shrink-0"
        >
          <Server size={18} aria-hidden="true" />
        </div>
      </a>
    </div>
  {/if}

  <!-- Main Content: 2-Column Responsive Bento (Profiles 7 : Sources 5) -->
  <div class="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
    <!-- Left Column: Active Profiles (Col 7) -->
    <div class="lg:col-span-7 bg-white border border-slate-200 rounded-lg overflow-hidden">
      <div class="px-6 py-4 border-b border-slate-200 flex items-center justify-between">
        <div class="flex items-center gap-2">
          <Boxes size={16} class="text-slate-500" aria-hidden="true" />
          <h2 class="text-sm font-semibold text-slate-900">订阅</h2>
        </div>
        <a
          href="#/profiles"
          onclick={(e) => {
            e.preventDefault();
            store.navigate('profiles');
          }}
          class="text-xs text-slate-600 hover:text-brand-600 transition-colors flex items-center gap-1 font-medium"
        >
          <span>管理全部</span>
          <ArrowRight size={12} aria-hidden="true" />
        </a>
      </div>

      {#if store.isAuthenticated && !store.profilesLoaded}
        <div class="p-5">
          <SkeletonBlock variant="list" rows={2} />
        </div>
      {:else if store.profiles.length === 0}
        <div class="p-6">
          <EmptyState
            compact
            icon={Boxes}
            title="还没有订阅"
            description="绑定一份配置模板和节点源，保存后即可得到供网关拉取或 sing-box 客户端导入的订阅地址。"
            actionLabel="新建订阅"
            onAction={() => store.navigate('profiles', { subtab: 'new' })}
          />
        </div>
      {:else}
        <div class="divide-y divide-slate-200">
          {#each store.profiles as prof (prof.id)}
            {@const profUrl = subscriptionUrlOf(prof)}
            <div
              class="px-6 py-4 hover:bg-slate-50 transition-colors duration-150 flex flex-col sm:flex-row sm:items-center justify-between gap-3"
            >
              <div class="space-y-1.5 min-w-0 flex-1">
                <div class="flex items-center gap-2 min-w-0">
                  <TruncatedText text={prof.name} className="font-medium text-slate-900 text-sm" />
                </div>
                {#if prof.description}
                  <TruncatedText
                    text={prof.description}
                    as="p"
                    className="text-xs text-slate-500"
                  />
                {/if}

                <div class="flex flex-wrap items-center gap-1.5 pt-0.5 text-xs">
                  <span class="text-slate-500">模板:</span>
                  <span
                    class="px-2 py-0.5 rounded bg-slate-50 text-slate-700 border border-slate-200 font-medium text-[11px]"
                  >
                    {getTemplateName(prof.templateId)}
                  </span>
                  {#if prof.sourceIds && prof.sourceIds.length > 0}
                    <span class="text-slate-500 ml-1">节点源:</span>
                    {#each getSourceNames(prof.sourceIds) as sName}
                      <span
                        class="px-2 py-0.5 rounded bg-slate-50 text-slate-600 border border-slate-200 text-[11px]"
                      >
                        {sName}
                      </span>
                    {/each}
                  {/if}
                </div>
              </div>

              <div class="flex flex-wrap items-center gap-2 shrink-0">
                <button
                  type="button"
                  onclick={() => (qrProfileId = prof.id)}
                  disabled={!profUrl}
                  class="btn btn-secondary"
                >
                  <QrCode size={12} class="text-slate-500" aria-hidden="true" />
                  <span>二维码</span>
                </button>
                <button
                  type="button"
                  onclick={() => copyText(profUrl, prof.id)}
                  disabled={!profUrl}
                  class="btn btn-secondary"
                >
                  {#if copiedToken === prof.id}
                    <Check size={12} class="text-emerald-600" aria-hidden="true" />
                    <span class="text-emerald-700 font-medium" aria-live="polite">已复制</span>
                  {:else}
                    <Copy size={12} class="text-slate-500" aria-hidden="true" />
                    <span>复制链接</span>
                  {/if}
                </button>

                <button
                  type="button"
                  onclick={() => store.navigate('profiles', { id: prof.id })}
                  class="btn btn-ghost"
                  title="打开订阅详情"
                >
                  <Eye size={13} aria-hidden="true" />
                  <span>打开</span>
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Right Column: Recent Source Refreshes (Col 5) -->
    <div class="lg:col-span-5 bg-white border border-slate-200 rounded-lg overflow-hidden">
      <div class="px-6 py-4 border-b border-slate-200 flex items-center justify-between">
        <div class="flex items-center gap-2">
          <RefreshCw size={16} class="text-slate-500" aria-hidden="true" />
          <h2 class="text-sm font-semibold text-slate-900">节点源最近刷新</h2>
        </div>
        <a
          href="#/sources"
          onclick={(e) => {
            e.preventDefault();
            store.navigate('sources');
          }}
          class="text-xs text-slate-600 hover:text-brand-600 transition-colors flex items-center gap-1 font-medium"
        >
          <span>管理节点源</span>
          <ArrowRight size={12} aria-hidden="true" />
        </a>
      </div>

      {#if store.isAuthenticated && !store.sourcesLoaded}
        <div class="p-5">
          <SkeletonBlock variant="list" rows={2} />
        </div>
      {:else if store.sources.length === 0}
        <div class="p-6">
          <EmptyState
            compact
            icon={Network}
            title="还没有节点源"
            description="添加外部节点源或手动录入自建节点后，即可用于订阅组装。"
            actionLabel="添加节点源"
            onAction={() => store.navigate('sources')}
          />
        </div>
      {:else}
        <div class="divide-y divide-slate-200">
          {#each store.sources as src (src.id)}
            <div
              class="px-5 py-3.5 flex items-center justify-between gap-3 text-xs hover:bg-slate-50 transition-colors duration-150"
            >
              <div class="min-w-0 flex-1">
                <TruncatedText text={src.name} className="font-medium text-slate-900 text-xs" />
                <div class="text-slate-500 mt-1 text-[11px] font-mono tabular-nums truncate">
                  {formatNodeCount(getEffectiveNodes(src).length, src.nodes?.length || 0)}
                  {#if src.lastError}
                    <span class="text-rose-700 font-sans" title={src.lastError}>
                      · {src.lastError}</span
                    >
                  {/if}
                </div>
              </div>
              <div class="flex items-center gap-3 shrink-0">
                <div class="text-right">
                  <div
                    translate="no"
                    class="font-mono text-[11px] font-medium {src.status === 'error'
                      ? 'text-rose-700'
                      : 'text-emerald-700'}"
                  >
                    {src.status === 'error' ? 'error' : src.status || 'active'}
                  </div>
                  <div class="text-slate-500 mt-0.5 text-[11px] tabular-nums">
                    {formatFreshness(src.lastUpdated)}
                  </div>
                </div>
                <button
                  type="button"
                  onclick={() => store.navigate('sources', { id: src.id })}
                  class="btn btn-secondary"
                  title="查看此源解析出来的所有节点"
                >
                  <Eye size={12} aria-hidden="true" />
                  <span>查看</span>
                </button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>

<ProfileQrModal
  open={Boolean(qrProfile)}
  profile={qrProfile}
  isDirty={qrIsDirty}
  onclose={() => (qrProfileId = null)}
/>
