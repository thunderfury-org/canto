<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { formatGatewayTimestamp } from '../data/gatewayView.js';
  import {
    formatLogsForCopy,
    getLogLevelBadgeClass,
    getLogStreamBadge,
  } from '../data/gatewayLogs.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import Copy from 'lucide-svelte/icons/copy';
  import Pause from 'lucide-svelte/icons/pause';
  import Play from 'lucide-svelte/icons/play';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import ScrollText from 'lucide-svelte/icons/scroll-text';

  let logViewportEl = $state(null);

  const SOURCE_OPTIONS = [
    { key: 'all', label: '全部' },
    { key: 'canto', label: 'canto' },
    { key: 'sing_box', label: 'sing_box' },
  ];

  const LEVEL_OPTIONS = [
    { value: 'all', label: '全部级别' },
    { value: 'debug', label: 'DEBUG' },
    { value: 'info', label: 'INFO' },
    { value: 'warn', label: 'WARN' },
    { value: 'error', label: 'ERROR' },
  ];

  let streamBadge = $derived(getLogStreamBadge(gatewayStore.logStreamStatus));
  let canReconnect = $derived(
    gatewayStore.logStreamStatus === 'error' || gatewayStore.logStreamStatus === 'disconnected',
  );

  let visibleLogs = $derived(gatewayStore.filteredLogs);

  onMount(() => {
    gatewayStore.connectLogStream();
    return () => {
      gatewayStore.disconnectLogStream();
    };
  });

  $effect(() => {
    const count = visibleLogs.length;
    if (!gatewayStore.logPaused && logViewportEl && count > 0) {
      logViewportEl.scrollTop = logViewportEl.scrollHeight;
    }
  });

  async function handleCopyLogs() {
    const text = formatLogsForCopy(visibleLogs);
    if (!text) {
      store.notify('当前没有可复制的日志', 'info');
      return;
    }
    const ok = await copyTextToClipboard(text);
    if (ok) {
      store.notify(`已复制 ${visibleLogs.length} 条日志`);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
  }
</script>

<div class="space-y-4">
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-2.5">
      <h1 class="text-lg font-semibold text-slate-900 tracking-tight">实时日志</h1>
      <span
        aria-live="polite"
        class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium {streamBadge.badgeClass}"
      >
        <span class="h-1.5 w-1.5 rounded-full {streamBadge.dotClass}" aria-hidden="true"></span>
        <span>{streamBadge.label}</span>
      </span>
      {#if canReconnect}
        <button
          type="button"
          onclick={() => gatewayStore.connectLogStream()}
          class="btn btn-secondary"
        >
          <RefreshCw size={12} aria-hidden="true" />
          <span>重新连接</span>
        </button>
      {/if}
    </div>
    <span class="text-xs text-slate-500 font-mono tabular-nums">
      当前显示 {visibleLogs.length} 条（内存上限 500 条）
    </span>
  </div>

  <!-- Toolbar -->
  <div
    class="bg-white border border-slate-200 rounded-lg p-3.5 flex flex-col lg:flex-row lg:items-center justify-between gap-3"
  >
    <div class="flex flex-wrap items-center gap-2.5">
      <div
        role="group"
        aria-label="日志来源过滤"
        class="inline-flex items-center gap-1 rounded-md border border-slate-200 bg-slate-100/80 p-0.5"
      >
        {#each SOURCE_OPTIONS as opt (opt.key)}
          <button
            type="button"
            aria-pressed={gatewayStore.logSourceFilter === opt.key}
            onclick={() => gatewayStore.setLogFilters({ source: opt.key })}
            class="px-2.5 py-1 rounded text-xs font-medium transition-colors cursor-pointer {gatewayStore.logSourceFilter ===
            opt.key
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900'}"
          >
            {opt.label}
          </button>
        {/each}
      </div>

      <select
        aria-label="日志级别"
        value={gatewayStore.logLevelFilter}
        onchange={(e) => gatewayStore.setLogFilters({ level: e.currentTarget.value })}
        class="field px-2.5 py-1.5 text-xs"
      >
        {#each LEVEL_OPTIONS as opt (opt.value)}
          <option value={opt.value}>{opt.label}</option>
        {/each}
      </select>
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <button
        type="button"
        onclick={() => (gatewayStore.logPaused = !gatewayStore.logPaused)}
        class="btn btn-secondary"
      >
        {#if gatewayStore.logPaused}
          <Play size={12} aria-hidden="true" />
          <span>恢复滚动</span>
        {:else}
          <Pause size={12} aria-hidden="true" />
          <span>暂停滚动</span>
        {/if}
      </button>

      <button
        type="button"
        onclick={handleCopyLogs}
        disabled={visibleLogs.length === 0}
        class="btn btn-secondary"
      >
        <Copy size={12} aria-hidden="true" />
        <span>复制日志</span>
      </button>

      <button
        type="button"
        onclick={() => gatewayStore.clearLogs()}
        disabled={gatewayStore.logs.length === 0}
        class="btn btn-secondary"
      >
        <Trash2 size={12} aria-hidden="true" />
        <span>清空</span>
      </button>
    </div>
  </div>

  <!-- Log Stream Viewport -->
  <div
    bind:this={logViewportEl}
    role="log"
    aria-live="off"
    aria-label="网关实时日志输出"
    class="bg-white border border-slate-200 rounded-lg overflow-auto h-[28rem] font-mono text-xs divide-y divide-slate-100"
  >
    {#if visibleLogs.length === 0}
      <div class="h-full flex flex-col items-center justify-center gap-2 text-slate-500 p-6">
        <ScrollText size={20} class="text-slate-400" aria-hidden="true" />
        <p class="font-sans text-xs">暂无匹配的日志条目</p>
      </div>
    {:else}
      {#each visibleLogs as entry (entry.seq)}
        <div
          class="px-3.5 py-2 flex flex-col sm:flex-row sm:items-baseline gap-1.5 sm:gap-2.5 hover:bg-slate-50"
        >
          <span class="text-[11px] text-slate-400 tabular-nums shrink-0">
            {formatGatewayTimestamp(entry.timestamp)}
          </span>
          <div class="flex items-center gap-1.5 shrink-0">
            <span
              class="px-1.5 py-0.5 rounded border text-[10px] font-medium bg-slate-50 text-slate-700 border-slate-200"
            >
              {entry.source}
            </span>
            <span
              class="px-1.5 py-0.5 rounded border text-[10px] font-semibold uppercase {getLogLevelBadgeClass(
                entry.level,
              )}"
            >
              {entry.level}
            </span>
          </div>
          <span class="text-slate-800 whitespace-pre-wrap break-all flex-1 min-w-0">
            {entry.message}
          </span>
        </div>
      {/each}
    {/if}
  </div>
</div>
