<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import {
    buildCaptureIntentChips,
    buildDiagnosticWarnings,
    isExternalHttpUrl,
    summarizeNetworkStatus,
  } from '../data/gatewayView.js';
  import DiagnosticWarningsList from './DiagnosticWarningsList.svelte';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import Wrench from 'lucide-svelte/icons/wrench';

  let {
    diagnostics = null,
    network = null,
    lifecycle = 'uninitialized',
    clashApiUiUrl = '',
  } = $props();

  let warnings = $derived(buildDiagnosticWarnings(diagnostics));
  let intentChips = $derived(buildCaptureIntentChips(diagnostics?.captureIntent));
  let showExternalUi = $derived(isExternalHttpUrl(clashApiUiUrl));
  let netSummary = $derived(summarizeNetworkStatus(network, diagnostics));
  let isRunning = $derived(lifecycle === 'running');
  let isBusy = $derived(Boolean(gatewayStore.actionBusy));
  let isRefreshing = $derived(gatewayStore.actionBusy === 'network' || netSummary.inFlight);
  let refreshDisabledTitle = $derived(
    !isRunning ? '需在网关运行态刷新' : !netSummary.enabled ? '未启用流量捕获' : undefined,
  );

  function chipToneClass(tone) {
    if (tone === 'emerald') return 'bg-emerald-50 text-emerald-700 border-emerald-200';
    if (tone === 'brand') return 'bg-brand-50 text-brand-700 border-brand-200';
    if (tone === 'amber') return 'bg-amber-50 text-amber-800 border-amber-200';
    return 'bg-slate-100 text-slate-700 border-slate-200';
  }

  async function handleRefreshNetwork() {
    const res = await gatewayStore.refreshGatewayNetwork(false);
    if (res.ok) {
      store.notify(res.data?.message || '已完成网络规则自检刷新');
    } else {
      store.notify(res.error || '刷新网络规则失败', 'error');
    }
  }
</script>

<section
  aria-label="宿主机与网络诊断"
  class="bg-white border border-slate-200 rounded-lg overflow-hidden"
>
  <div
    class="px-5 py-4 border-b border-slate-200 flex flex-wrap items-center justify-between gap-3"
  >
    <div class="flex items-center gap-2">
      <Wrench size={16} class="text-slate-500" aria-hidden="true" />
      <h2 class="text-sm font-semibold text-slate-900">宿主机与网络诊断</h2>
    </div>
    <div class="flex flex-wrap items-center gap-2 text-[11px]">
      <span
        class="px-2 py-0.5 rounded border font-medium {netSummary.watcherActive
          ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
          : netSummary.enabled
            ? 'bg-amber-50 text-amber-800 border-amber-200'
            : 'bg-slate-100 text-slate-600 border-slate-200'}"
      >
        {netSummary.watcherLabel}
      </span>
      <span
        class="px-2 py-0.5 rounded border font-mono {diagnostics?.nftAvailable
          ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
          : 'bg-rose-50 text-rose-700 border-rose-200'}"
      >
        nft: {diagnostics?.nftAvailable ? '可用' : '缺失'}
      </span>
      <span
        class="px-2 py-0.5 rounded border font-mono {diagnostics?.ipAvailable
          ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
          : 'bg-rose-50 text-rose-700 border-rose-200'}"
      >
        ip: {diagnostics?.ipAvailable ? '可用' : '缺失'}
      </span>
      <span
        class="px-2 py-0.5 rounded border {diagnostics?.webPortProtected
          ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
          : 'bg-slate-100 text-slate-600 border-slate-200'}"
      >
        控制台端口{diagnostics?.webPortProtected ? '已保护' : '未保护'}
      </span>
      <button
        type="button"
        onclick={handleRefreshNetwork}
        disabled={!isRunning || !netSummary.enabled || isBusy || netSummary.inFlight}
        title={refreshDisabledTitle}
        class="btn btn-secondary shrink-0"
      >
        <RefreshCw size={12} class={isRefreshing ? 'animate-spin' : ''} aria-hidden="true" />
        <span>{isRefreshing ? '刷新中…' : '刷新网络规则'}</span>
      </button>
    </div>
  </div>

  <div class="p-5 space-y-5">
    {#if netSummary.drift.drifted}
      <div
        role="status"
        class="rounded-md border border-amber-200 bg-amber-50 px-3.5 py-2.5 text-xs text-amber-900 flex items-start gap-2"
      >
        <AlertTriangle size={15} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
        <div class="space-y-1 min-w-0 leading-relaxed">
          <div class="font-medium">检测到宿主机网络拓扑与当前生效规则存在漂移</div>
          {#if netSummary.drift.ipv4Drifted}
            <div class="font-mono text-[11px] break-all">
              IPv4 探测: [{netSummary.drift.liveIpv4.join(', ') || '空'}] / 生效: [{netSummary.drift.appliedIpv4.join(
                ', ',
              ) || '空'}]
            </div>
          {/if}
          {#if netSummary.drift.ipv6Drifted}
            <div class="font-mono text-[11px] break-all">
              IPv6 探测: [{netSummary.drift.liveIpv6.join(', ') || '空'}] / 生效: [{netSummary.drift.appliedIpv6.join(
                ', ',
              ) || '空'}]
            </div>
          {/if}
        </div>
      </div>
    {/if}

    {#if network}
      <div
        class="flex flex-wrap items-center gap-x-4 gap-y-1.5 rounded-md border border-slate-200 bg-slate-50/70 px-3.5 py-2.5 text-xs"
      >
        <span class="font-medium text-slate-700">最近网络刷新</span>
        <span class="font-medium {netSummary.lastOutcome.className}">
          {netSummary.lastOutcome.label}
        </span>
        <span class="text-slate-600">触发：{netSummary.lastTriggerLabel}</span>
        <span class="font-mono text-slate-600 tabular-nums">
          尝试：{netSummary.lastAttemptLabel}
        </span>
        <span class="font-mono text-slate-600 tabular-nums">
          成功：{netSummary.lastSuccessLabel}
        </span>
        <span class="font-mono text-slate-600 tabular-nums">
          应用：{netSummary.lastAppliedLabel}
        </span>
        <span class="text-slate-600">
          nft 更新：{netSummary.lastNftUpdated ? '是' : '否'}
        </span>
        <span class="text-slate-600">
          策略路由修复：{netSummary.lastPolicyRouteRepaired ? '是' : '否'}
        </span>
        {#if netSummary.lastReason}
          <span class="text-[11px] text-slate-500 break-words w-full">
            说明：{netSummary.lastReason}
          </span>
        {/if}
      </div>
    {/if}

    {#if warnings.length > 0}
      <div class="space-y-2.5">
        <div class="text-xs font-medium text-slate-700">诊断告警 ({warnings.length})</div>
        <DiagnosticWarningsList {warnings} copyLabel="复制修复命令" />
      </div>
    {:else}
      <div
        class="rounded-md border border-emerald-200 bg-emerald-50/60 px-3.5 py-2.5 text-xs text-emerald-800 flex items-center gap-2"
      >
        <ShieldCheck size={15} class="text-emerald-600 shrink-0" aria-hidden="true" />
        <span>未检测到 fw4 syn_flood、br_netfilter、IPv6 转发或缺少 sniff 规则告警。</span>
      </div>
    {/if}

    <!-- Capture Intent -->
    <div class="space-y-2">
      <div class="text-xs font-medium text-slate-700">劫持意图（只读）</div>
      <div class="flex flex-wrap gap-1.5">
        {#each intentChips as chip (chip.key)}
          <span
            class="inline-flex items-center rounded border px-2 py-0.5 text-xs font-medium {chipToneClass(
              chip.tone,
            )}"
          >
            {chip.label}
          </span>
        {/each}
      </div>
    </div>

    <!-- Network details grid -->
    <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-5 gap-4 text-xs">
      <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3 space-y-1.5">
        <div class="text-[11px] font-medium text-slate-500">LAN IPv4 CIDR</div>
        {#if diagnostics?.lanIpv4Cidrs?.length}
          <div class="flex flex-wrap gap-1 font-mono text-[11px] text-slate-800">
            {#each diagnostics.lanIpv4Cidrs as cidr (cidr)}
              <span class="rounded border border-slate-200 bg-white px-1.5 py-0.5">{cidr}</span>
            {/each}
          </div>
        {:else}
          <div class="text-slate-400">暂无</div>
        {/if}
      </div>

      <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3 space-y-1.5">
        <div class="text-[11px] font-medium text-slate-500">LAN IPv6 CIDR</div>
        {#if diagnostics?.lanIpv6Cidrs?.length}
          <div class="flex flex-wrap gap-1 font-mono text-[11px] text-slate-800">
            {#each diagnostics.lanIpv6Cidrs as cidr (cidr)}
              <span class="rounded border border-slate-200 bg-white px-1.5 py-0.5">{cidr}</span>
            {/each}
          </div>
        {:else}
          <div class="text-slate-400">暂无</div>
        {/if}
      </div>

      <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3 space-y-1.5">
        <div class="text-[11px] font-medium text-slate-500">FakeIP IPv4</div>
        {#if diagnostics?.fakeipIpv4?.length}
          <div class="flex flex-wrap gap-1 font-mono text-[11px] text-slate-800">
            {#each diagnostics.fakeipIpv4 as cidr (cidr)}
              <span class="rounded border border-slate-200 bg-white px-1.5 py-0.5">{cidr}</span>
            {/each}
          </div>
        {:else}
          <div class="text-slate-400">未探测到</div>
        {/if}
      </div>

      <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3 space-y-1.5">
        <div class="text-[11px] font-medium text-slate-500">FakeIP IPv6</div>
        {#if diagnostics?.fakeipIpv6?.length}
          <div class="flex flex-wrap gap-1 font-mono text-[11px] text-slate-800">
            {#each diagnostics.fakeipIpv6 as cidr (cidr)}
              <span class="rounded border border-slate-200 bg-white px-1.5 py-0.5">{cidr}</span>
            {/each}
          </div>
        {:else}
          <div class="text-slate-400">未探测到</div>
        {/if}
      </div>

      <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3 space-y-1.5">
        <div class="text-[11px] font-medium text-slate-500">DNS 绕过 GID</div>
        {#if diagnostics?.dnsBypassGids?.length}
          <div class="flex flex-wrap gap-1 font-mono text-[11px] text-slate-800">
            {#each diagnostics.dnsBypassGids as gid (gid)}
              <span class="rounded border border-slate-200 bg-white px-1.5 py-0.5">{gid}</span>
            {/each}
          </div>
        {:else}
          <div class="text-slate-400">无</div>
        {/if}
      </div>
    </div>

    <!-- clash_api read-only status & optional external UI link -->
    <div
      class="flex flex-col sm:flex-row sm:items-center justify-between gap-3 rounded-md border border-slate-200 bg-slate-50/70 px-4 py-3 text-xs"
    >
      <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
        <span class="font-medium text-slate-700">clash_api</span>
        <span class="font-mono text-slate-600 tabular-nums">
          端口: {diagnostics?.clashApiPort ?? '未启用'}
        </span>
        <span
          class="rounded border px-2 py-0.5 text-[11px] font-medium {diagnostics?.clashApiProtected
            ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
            : 'bg-white text-slate-600 border-slate-200'}"
        >
          {diagnostics?.clashApiProtected ? '受 input_protect 保护' : '未启用保护'}
        </span>
      </div>
      {#if showExternalUi}
        <a
          href={clashApiUiUrl}
          target="_blank"
          rel="noopener noreferrer"
          class="btn btn-secondary shrink-0"
        >
          <ExternalLink size={12} aria-hidden="true" />
          <span>打开外部面板</span>
        </a>
      {/if}
    </div>
  </div>
</section>
