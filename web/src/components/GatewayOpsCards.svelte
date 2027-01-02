<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import {
    formatGatewayReason,
    formatGatewayTimestamp,
    formatRefreshOutcome,
    formatRefreshTrigger,
    formatScheduleMode,
    formatStartupSource,
    summarizeSingBoxStatus,
  } from '../data/gatewayView.js';
  import TruncatedText from './TruncatedText.svelte';
  import Globe from 'lucide-svelte/icons/globe';
  import MapPin from 'lucide-svelte/icons/map-pin';
  import Package from 'lucide-svelte/icons/package';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import Search from 'lucide-svelte/icons/search';
  import Download from 'lucide-svelte/icons/download';

  let { status } = $props();

  let targetVersionInput = $state('');

  let source = $derived(status?.source || {});
  let cnIp = $derived(status?.cnIp || {});
  let cnIpv6 = $derived(cnIp?.ipv6 || {});
  let singBox = $derived(status?.singBox || {});
  let sourceOutcome = $derived(formatRefreshOutcome(source.lastOutcome));
  let cnIpOutcome = $derived(formatRefreshOutcome(cnIp.lastOutcome));
  let cnIpv6Outcome = $derived(formatRefreshOutcome(cnIpv6.lastOutcome));
  let singBoxSummary = $derived(summarizeSingBoxStatus(singBox));
  let isBusy = $derived(Boolean(gatewayStore.actionBusy));
  let isRunning = $derived(status?.lifecycle === 'running');
  let isStandby = $derived(!isRunning);
  let isStandbyInstall = $derived(isStandby);
  let isBinaryUpdating = $derived(
    gatewayStore.actionBusy === 'singbox-update' || Boolean(singBox.inFlight),
  );
  let isBinaryRollingBack = $derived(gatewayStore.actionBusy === 'singbox-rollback');
  let installActionLabel = $derived(
    isBinaryUpdating
      ? isStandbyInstall
        ? '安装中…'
        : '更新中…'
      : !singBox.installedVersion
        ? '安装二进制'
        : isStandby
          ? '待机安装/更新'
          : '更新二进制',
  );
  let cnIpRefreshDisabledTitle = $derived(
    !isRunning ? '需在网关运行态刷新' : !cnIp.enabled ? '未启用大陆 IP 绕过' : undefined,
  );

  async function refreshSource(force) {
    const res = await gatewayStore.refreshGatewaySource(force);
    if (res.ok) {
      store.notify(res.data?.message || (force ? '已强制刷新源配置' : '已触发源配置刷新'));
    } else {
      store.notify(res.error || '刷新源配置失败', 'error');
    }
  }

  async function refreshCnIp(force) {
    const res = await gatewayStore.refreshGatewayCnIp(force);
    if (res.ok) {
      store.notify(
        res.data?.message || (force ? '已强制刷新大陆 IP 列表' : '已触发大陆 IP 列表刷新'),
      );
    } else {
      store.notify(res.error || '刷新大陆 IP 列表失败', 'error');
    }
  }

  async function handleCheckSingBox() {
    const res = await gatewayStore.checkSingBoxUpdate(targetVersionInput);
    if (res.ok) {
      store.notify(
        res.data?.upToDate
          ? 'sing-box 二进制已是最新版本'
          : `发现目标版本 ${res.data?.targetVersion}`,
        res.data?.upToDate ? 'success' : 'info',
      );
    } else {
      store.notify(res.error || '检查新版本失败', 'error');
    }
  }

  async function handleInstallOrUpdate() {
    const version = targetVersionInput.trim();
    const label = version ? `版本 ${version}` : '按当前版本约束解析的目标版本';
    const confirmed = await store.confirm({
      title: isStandbyInstall ? '安装 sing-box 二进制' : '更新 sing-box 二进制',
      message: isStandbyInstall
        ? `即将下载、校验 SHA256 并安装 sing-box 二进制（${label}）。`
        : `即将下载、校验 SHA256 并原子切换 sing-box 二进制（${label}），随后短暂重启 sing-box。`,
      tone: 'warning',
      confirmText: isStandbyInstall ? '确认安装' : '确认更新',
      cancelText: '取消',
    });
    if (!confirmed) return;

    const res = await gatewayStore.installOrUpdateSingBox({
      version,
      force: false,
      standby: isStandbyInstall,
    });
    if (res.ok) {
      store.notify(res.data?.message || (isStandbyInstall ? 'sing-box 已安装' : 'sing-box 已更新'));
      targetVersionInput = '';
    } else {
      store.notify(res.error || 'sing-box 操作失败', 'error');
    }
  }

  async function handleRollback() {
    const confirmed = await store.confirm({
      title: '回滚 sing-box 二进制',
      message: `即将将 sing-box 二进制回滚至备份版本${singBox.backupVersion ? `（${singBox.backupVersion}）` : ''}，并短暂重启 sing-box。`,
      tone: 'warning',
      confirmText: '确认回滚',
      cancelText: '取消',
    });
    if (!confirmed) return;

    const res = await gatewayStore.rollbackSingBox();
    if (res.ok) {
      store.notify(res.data?.message || '已回滚 sing-box 二进制');
    } else {
      store.notify(res.error || '回滚失败', 'error');
    }
  }
</script>

<div class="grid grid-cols-1 lg:grid-cols-3 gap-5 items-stretch">
  <!-- Source Config Card -->
  <section
    aria-label="源配置运维"
    class="min-w-0 bg-white border border-slate-200 rounded-lg p-5 flex flex-col gap-4"
  >
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center gap-2 min-w-0">
        <Globe size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
        <h2 class="text-sm font-semibold text-slate-900">源配置</h2>
      </div>
      {#if source.inFlight}
        <span
          class="text-[11px] px-2 py-0.5 rounded border bg-brand-50 text-brand-700 border-brand-200"
        >
          刷新中
        </span>
      {/if}
    </div>

    <dl class="space-y-2 text-xs flex-1">
      <div class="space-y-0.5">
        <dt class="text-[11px] text-slate-500">源地址</dt>
        <dd class="font-mono text-slate-800 break-all">
          <TruncatedText
            text={source.locator || '未配置'}
            className="font-mono text-xs text-slate-800"
          />
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">启动来源</dt>
        <dd class="text-slate-800 font-medium">{formatStartupSource(source.startupSource)}</dd>
      </div>
      {#if source.startupFallbackError}
        <div
          class="text-[11px] text-amber-800 bg-amber-50 border border-amber-200 rounded px-2 py-1 break-words"
        >
          回退原因：{source.startupFallbackError}
        </div>
      {/if}
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">调度模式</dt>
        <dd class="text-slate-800">
          {formatScheduleMode(source.scheduleMode, source.refreshIntervalSecs)}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">最近尝试 / 触发</dt>
        <dd class="text-slate-800 font-mono tabular-nums text-right">
          {formatGatewayTimestamp(source.lastAttemptAt)} · {formatRefreshTrigger(
            source.lastTrigger,
          )}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">最近应用</dt>
        <dd class="text-slate-800 font-mono tabular-nums">
          {formatGatewayTimestamp(source.lastAppliedAt)}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">最近结果</dt>
        <dd class="font-medium {sourceOutcome.className}">
          {sourceOutcome.label}{#if source.consecutiveFailures > 0}
            <span class="text-rose-700 font-mono"> ({source.consecutiveFailures} 次失败)</span>
          {/if}
        </dd>
      </div>
      {#if source.lastReason}
        <div class="text-[11px] text-slate-500 break-words">
          说明：{formatGatewayReason(source.lastReason)}
        </div>
      {/if}
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">下次计划</dt>
        <dd class="text-slate-800 font-mono tabular-nums">
          {formatGatewayTimestamp(source.nextRefreshAt)}
        </dd>
      </div>
    </dl>

    <div class="flex flex-wrap gap-2 pt-2 border-t border-slate-100">
      <button
        type="button"
        onclick={() => refreshSource(false)}
        disabled={!isRunning || isBusy || source.inFlight}
        title={isRunning ? undefined : '需在网关运行态刷新'}
        class="btn btn-secondary flex-1"
      >
        <RefreshCw
          size={12}
          class={gatewayStore.actionBusy === 'source' || source.inFlight ? 'animate-spin' : ''}
          aria-hidden="true"
        />
        <span>立即刷新</span>
      </button>
      <button
        type="button"
        onclick={() => refreshSource(true)}
        disabled={!isRunning || isBusy || source.inFlight}
        title={isRunning ? undefined : '需在网关运行态刷新'}
        class="btn btn-secondary"
      >
        <RotateCw
          size={12}
          class={gatewayStore.actionBusy === 'source' || source.inFlight ? 'animate-spin' : ''}
          aria-hidden="true"
        />
        <span>强制刷新</span>
      </button>
    </div>
  </section>

  <!-- CN IP Card -->
  <section
    aria-label="大陆 IP 列表运维"
    class="min-w-0 bg-white border border-slate-200 rounded-lg p-5 flex flex-col gap-4"
  >
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center gap-2 min-w-0">
        <MapPin size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
        <h2 class="text-sm font-semibold text-slate-900">大陆 IP 列表</h2>
      </div>
      <span
        class="text-[11px] px-2 py-0.5 rounded border font-medium {cnIp.enabled
          ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
          : 'bg-slate-100 text-slate-600 border-slate-200'}"
      >
        {cnIp.enabled ? '已启用' : '未启用'}
      </span>
    </div>

    <dl class="space-y-2 text-xs flex-1">
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">CIDR 数量</dt>
        <dd class="text-slate-900 font-semibold font-mono tabular-nums">
          {Number(cnIp.cidrCount || 0).toLocaleString()}
        </dd>
      </div>
      <div class="space-y-0.5">
        <dt class="text-[11px] text-slate-500">当前命中源</dt>
        <dd class="font-mono text-slate-800 break-all">
          <TruncatedText
            text={cnIp.activeSourceUrl || '暂无'}
            className="font-mono text-xs text-slate-800"
          />
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">调度模式</dt>
        <dd class="text-slate-800">
          {formatScheduleMode(cnIp.scheduleMode, cnIp.refreshIntervalSecs)}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">最近尝试 / 触发</dt>
        <dd class="text-slate-800 font-mono tabular-nums text-right">
          {formatGatewayTimestamp(cnIp.lastAttemptAt)} · {formatRefreshTrigger(cnIp.lastTrigger)}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">最近应用</dt>
        <dd class="text-slate-800 font-mono tabular-nums">
          {formatGatewayTimestamp(cnIp.lastAppliedAt)}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">最近结果</dt>
        <dd class="font-medium {cnIpOutcome.className}">
          {cnIpOutcome.label}{#if cnIp.consecutiveFailures > 0}
            <span class="text-rose-700 font-mono"> ({cnIp.consecutiveFailures} 次失败)</span>
          {/if}
        </dd>
      </div>
      {#if cnIp.lastReason}
        <div class="text-[11px] text-slate-500 break-words">
          说明：{formatGatewayReason(cnIp.lastReason)}
        </div>
      {/if}
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">下次计划</dt>
        <dd class="text-slate-800 font-mono tabular-nums">
          {formatGatewayTimestamp(cnIp.nextRefreshAt)}
        </dd>
      </div>
      {#if cnIp.ipv6}
        <div class="pt-2 mt-2 border-t border-slate-100 space-y-1.5">
          <div class="flex items-center justify-between gap-2">
            <dt class="text-slate-600 font-medium">大陆 IPv6 列表</dt>
            <dd
              class="text-[11px] px-1.5 py-0.5 rounded border font-medium {cnIpv6.enabled
                ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
                : 'bg-slate-100 text-slate-600 border-slate-200'}"
            >
              {cnIpv6.enabled ? '已启用' : '未启用'}
            </dd>
          </div>
          {#if cnIpv6.enabled}
            <div class="flex justify-between gap-2">
              <dt class="text-slate-500">IPv6 CIDR 数量</dt>
              <dd class="text-slate-900 font-semibold font-mono tabular-nums">
                {Number(cnIpv6.cidrCount || 0).toLocaleString()}
              </dd>
            </div>
            <div class="flex justify-between gap-2">
              <dt class="text-slate-500">IPv6 最近结果 / 应用</dt>
              <dd class="text-right font-mono tabular-nums">
                <span class="font-sans font-medium {cnIpv6Outcome.className}">
                  {cnIpv6Outcome.label}
                </span>
                · <span class="text-slate-600">{formatGatewayTimestamp(cnIpv6.lastAppliedAt)}</span>
              </dd>
            </div>
            {#if cnIpv6.activeSourceUrl}
              <div class="space-y-0.5">
                <dt class="text-[11px] text-slate-500">IPv6 命中源</dt>
                <dd class="font-mono text-slate-800 break-all">
                  <TruncatedText
                    text={cnIpv6.activeSourceUrl}
                    className="font-mono text-xs text-slate-800"
                  />
                </dd>
              </div>
            {/if}
          {/if}
          {#if cnIpv6.lastReason}
            <div class="text-[11px] text-slate-500 break-words">
              IPv6 说明：{formatGatewayReason(cnIpv6.lastReason)}
            </div>
          {/if}
        </div>
      {/if}
    </dl>

    <div class="flex flex-wrap gap-2 pt-2 border-t border-slate-100">
      <button
        type="button"
        onclick={() => refreshCnIp(false)}
        disabled={!isRunning || !cnIp.enabled || isBusy || cnIp.inFlight}
        title={cnIpRefreshDisabledTitle}
        class="btn btn-secondary flex-1"
      >
        <RefreshCw
          size={12}
          class={gatewayStore.actionBusy === 'cn-ip' || cnIp.inFlight ? 'animate-spin' : ''}
          aria-hidden="true"
        />
        <span>立即刷新</span>
      </button>
      <button
        type="button"
        onclick={() => refreshCnIp(true)}
        disabled={!isRunning || !cnIp.enabled || isBusy || cnIp.inFlight}
        title={cnIpRefreshDisabledTitle}
        class="btn btn-secondary"
      >
        <RotateCw
          size={12}
          class={gatewayStore.actionBusy === 'cn-ip' || cnIp.inFlight ? 'animate-spin' : ''}
          aria-hidden="true"
        />
        <span>强制刷新</span>
      </button>
    </div>
  </section>

  <!-- sing-box Binary Card -->
  <section
    aria-label="sing-box 二进制运维"
    class="min-w-0 bg-white border border-slate-200 rounded-lg p-5 flex flex-col gap-4"
  >
    <div class="flex items-center justify-between gap-2">
      <div class="flex items-center gap-2 min-w-0">
        <Package size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
        <h2 class="text-sm font-semibold text-slate-900">sing-box 二进制</h2>
      </div>
      <span
        class="text-[11px] px-2 py-0.5 rounded border font-medium {singBox.managed
          ? 'bg-brand-50 text-brand-700 border-brand-200'
          : 'bg-slate-100 text-slate-600 border-slate-200'}"
      >
        {singBoxSummary.managedLabel}
      </span>
    </div>

    <dl class="space-y-2 text-xs flex-1">
      <div class="space-y-0.5">
        <dt class="text-[11px] text-slate-500">二进制路径</dt>
        <dd class="font-mono text-slate-800 break-all">
          <TruncatedText
            text={singBox.binaryPath || '--'}
            className="font-mono text-xs text-slate-800"
          />
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">当前版本</dt>
        <dd class="font-mono text-slate-900 font-semibold">{singBoxSummary.versionLabel}</dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">版本约束 / 架构</dt>
        <dd class="font-mono text-slate-800">
          {singBox.versionSpec || '--'} · {singBox.assetTarget || '--'}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">备份状态</dt>
        <dd class="text-slate-800">{singBoxSummary.backupLabel}</dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">最近操作</dt>
        <dd class="text-slate-800">
          {singBoxSummary.lastOperationLabel}
          {#if singBox.lastTargetVersion}
            <span class="font-mono">({singBox.lastTargetVersion})</span>
          {/if}
        </dd>
      </div>
      <div class="flex justify-between gap-2">
        <dt class="text-slate-500">操作时间 / 结果</dt>
        <dd class="font-mono tabular-nums text-right">
          <span class="text-slate-600">{formatGatewayTimestamp(singBox.lastOperationAt)}</span>
          ·
          <span class="font-sans font-medium {singBoxSummary.lastOutcome.className}">
            {singBoxSummary.lastOutcome.label}
          </span>
        </dd>
      </div>
      {#if singBox.lastReason}
        <div class="text-[11px] text-slate-500 break-words">
          说明：{formatGatewayReason(singBox.lastReason)}
        </div>
      {/if}
    </dl>

    {#if gatewayStore.singBoxCheckResult}
      {@const check = gatewayStore.singBoxCheckResult}
      <div
        class="rounded border px-3 py-2 text-[11px] {check.upToDate
          ? 'border-emerald-200 bg-emerald-50 text-emerald-800'
          : 'border-brand-200 bg-brand-50 text-brand-800'}"
      >
        {#if check.upToDate}
          当前版本已符合最新目标（<span class="font-mono">{check.targetVersion}</span>）
        {:else}
          可更新至 <span class="font-mono font-semibold">{check.targetVersion}</span
          >（{check.assetName}）
        {/if}
      </div>
    {/if}

    <div class="space-y-2 pt-2 border-t border-slate-100">
      <div class="flex items-center gap-2">
        <input
          type="text"
          name="targetVersion"
          autocomplete="off"
          spellcheck="false"
          bind:value={targetVersionInput}
          placeholder="可选目标版本（如 1.14.9）"
          aria-label="目标 sing-box 版本"
          class="field flex-1 min-w-0 px-2.5 py-1.5 text-xs font-mono"
        />
        <button
          type="button"
          onclick={handleCheckSingBox}
          disabled={gatewayStore.singBoxChecking || isBusy}
          class="btn btn-secondary shrink-0"
        >
          <Search size={12} aria-hidden="true" />
          <span>{gatewayStore.singBoxChecking ? '检查中…' : '检查新版本'}</span>
        </button>
      </div>

      <div class="flex flex-wrap gap-2">
        <button
          type="button"
          onclick={handleInstallOrUpdate}
          disabled={isBusy || singBox.inFlight}
          class="btn btn-secondary flex-1"
        >
          {#if isBinaryUpdating}
            <RotateCw size={12} class="animate-spin" aria-hidden="true" />
          {:else}
            <Download size={12} aria-hidden="true" />
          {/if}
          <span>{installActionLabel}</span>
        </button>
        <button
          type="button"
          onclick={handleRollback}
          disabled={!isRunning || isBusy || !singBoxSummary.canRollback}
          title={isRunning ? undefined : '需在网关运行态执行回滚'}
          class="btn btn-secondary btn-warning"
        >
          <RotateCcw
            size={12}
            class={isBinaryRollingBack ? 'animate-spin' : ''}
            aria-hidden="true"
          />
          <span>{isBinaryRollingBack ? '回滚中…' : '回滚'}</span>
        </button>
      </div>
    </div>
  </section>
</div>
