<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import {
    formatGatewayTimestamp,
    formatGatewayUptime,
    getLifecycleBadge,
    getRecoveryTiming,
    summarizeRecoveryState,
  } from '../data/gatewayView.js';
  import GatewayDiagnosticsPanel from '../components/GatewayDiagnosticsPanel.svelte';
  import GatewayInitWizard from '../components/GatewayInitWizard.svelte';
  import GatewayOpsCards from '../components/GatewayOpsCards.svelte';
  import SkeletonBlock from '../components/SkeletonBlock.svelte';
  import Activity from 'lucide-svelte/icons/activity';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Clock from 'lucide-svelte/icons/clock';
  import ListChecks from 'lucide-svelte/icons/list-checks';
  import Play from 'lucide-svelte/icons/play';
  import Square from 'lucide-svelte/icons/square';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import ShieldOff from 'lucide-svelte/icons/shield-off';

  let nowMs = $state(Date.now());

  onMount(() => {
    void gatewayStore.loadGatewayStatus();

    const handleVisibility = () => {
      if (document.visibilityState === 'visible' && !gatewayStore.actionBusy) {
        void gatewayStore.loadGatewayStatus();
      }
    };
    document.addEventListener('visibilitychange', handleVisibility);

    return () => {
      document.removeEventListener('visibilitychange', handleVisibility);
    };
  });

  let status = $derived(gatewayStore.gatewayStatus);
  let lifecycle = $derived(status?.lifecycle || 'uninitialized');
  let badge = $derived(getLifecycleBadge(lifecycle));
  let recoveryTiming = $derived(getRecoveryTiming(status));
  let recovery = $derived(summarizeRecoveryState(status, nowMs));
  let recoveryPollMs = $derived(recoveryTiming.pollIntervalMs);
  let clockTickMs = $derived(recoveryTiming.clockIntervalMs);
  let isBusy = $derived(Boolean(gatewayStore.actionBusy));
  let showSkeleton = $derived(
    gatewayStore.gatewayStatusLoading && !status && !gatewayStore.gatewayStatusError,
  );
  let showWizard = $derived(Boolean(gatewayStore.wizardActive));

  $effect(() => {
    const intervalMs = recoveryPollMs;
    const pollTimer = setInterval(() => {
      if (
        typeof document !== 'undefined' &&
        document.visibilityState === 'visible' &&
        !gatewayStore.actionBusy &&
        !gatewayStore.gatewayStatusLoading
      ) {
        void gatewayStore.loadGatewayStatus();
      }
    }, intervalMs);
    return () => clearInterval(pollTimer);
  });

  $effect(() => {
    const intervalMs = clockTickMs;
    nowMs = Date.now();
    const clockTimer = setInterval(() => {
      nowMs = Date.now();
    }, intervalMs);
    return () => clearInterval(clockTimer);
  });

  $effect(() => {
    if (
      status?.lifecycle === 'uninitialized' &&
      !gatewayStore.wizardDismissed &&
      !gatewayStore.wizardActive
    ) {
      gatewayStore.wizardActive = true;
    }
  });

  async function handleStart() {
    const res = await gatewayStore.startGateway();
    if (res.ok) {
      store.notify(res.data?.message || '网关已启动');
    } else {
      store.notify(res.error || '启动网关失败', 'error');
    }
  }

  async function handleStop() {
    const title = recovery.isStartupDelay
      ? '取消冷启动延迟并停止网关'
      : recovery.isBackoffRetry
        ? '停止自动恢复并停止网关'
        : '停止网关';
    const message = recovery.isStartupDelay
      ? '取消后会中止当前冷启动延迟倒计时并将网关持久化为已停止（enabled = false），下次重启不会自动拉起。'
      : recovery.isBackoffRetry
        ? '停止后会取消当前自动退避重试并将网关持久化为已停止（enabled = false），需要人工启动或重新配置后才会恢复运行。'
        : '停止后会终止 sing-box 进程并撤销表 inet canto 透明代理规则，当前经网关转发的连接会短暂断开。';
    const confirmed = await store.confirm({
      title,
      message,
      tone: 'danger',
      confirmText: '确认停止',
      cancelText: '取消',
    });
    if (!confirmed) return;
    const res = await gatewayStore.stopGateway();
    if (res.ok) {
      store.notify(res.data?.message || '网关已停止');
    } else {
      store.notify(res.error || '停止网关失败', 'error');
    }
  }

  async function handleRestartSingBox() {
    const confirmed = await store.confirm({
      title: '重启 sing-box',
      message: '仅重启 sing-box 数据面子进程，保留 nftables 规则。重启期间会出现数秒短暂断连。',
      tone: 'warning',
      confirmText: '确认重启',
      cancelText: '取消',
    });
    if (!confirmed) return;
    const res = await gatewayStore.restartSingBox();
    if (res.ok) {
      store.notify(res.data?.message || 'sing-box 已重启');
    } else {
      store.notify(res.error || '重启 sing-box 失败', 'error');
    }
  }
</script>

<div class="space-y-6">
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-2.5">
      <h1 class="text-lg font-semibold text-slate-900 tracking-tight">网关控制台</h1>
      {#if status}
        <span
          class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium {badge.badgeClass}"
        >
          <span class="h-1.5 w-1.5 rounded-full {badge.dotClass}" aria-hidden="true"></span>
          <span>{badge.label}</span>
        </span>
      {/if}
    </div>
    <div class="flex flex-wrap items-center gap-2">
      {#if !showWizard}
        <button type="button" onclick={() => gatewayStore.openWizard()} class="btn btn-secondary">
          <ListChecks size={13} aria-hidden="true" />
          <span>初始化向导</span>
        </button>
      {/if}
      <button
        type="button"
        onclick={() => gatewayStore.loadGatewayStatus()}
        disabled={gatewayStore.gatewayStatusLoading}
        class="btn btn-secondary"
      >
        <RefreshCw
          size={13}
          class={gatewayStore.gatewayStatusLoading ? 'animate-spin' : ''}
          aria-hidden="true"
        />
        <span>刷新状态</span>
      </button>
    </div>
  </div>

  {#if gatewayStore.gatewayStatusError}
    <div
      role="alert"
      aria-live="polite"
      class="text-xs text-rose-700 bg-rose-50 border border-rose-200 rounded-lg px-4 py-3 flex items-center justify-between gap-3"
    >
      <div class="flex items-center gap-2 min-w-0">
        <AlertCircle size={15} class="text-rose-600 shrink-0" aria-hidden="true" />
        <span class="break-words">{gatewayStore.gatewayStatusError}</span>
      </div>
      <button
        type="button"
        onclick={() => gatewayStore.loadGatewayStatus()}
        disabled={gatewayStore.gatewayStatusLoading}
        class="btn btn-secondary shrink-0"
      >
        <span>重试</span>
      </button>
    </div>
  {/if}

  {#if gatewayStore.actionError}
    <div
      role="alert"
      aria-live="polite"
      class="text-xs text-rose-700 bg-rose-50 border border-rose-200 rounded-lg px-4 py-3 flex items-center justify-between gap-3"
    >
      <div class="flex items-center gap-2 min-w-0">
        <AlertCircle size={15} class="text-rose-600 shrink-0" aria-hidden="true" />
        <span class="break-words">{gatewayStore.actionError}</span>
      </div>
      <button
        type="button"
        onclick={() => (gatewayStore.actionError = '')}
        class="btn btn-ghost shrink-0"
      >
        忽略
      </button>
    </div>
  {/if}

  {#if showSkeleton}
    <SkeletonBlock variant="stats" />
    <SkeletonBlock variant="list" rows={3} />
  {:else if status && showWizard}
    <GatewayInitWizard />
  {:else if status}
    <!-- Runtime Card -->
    <section
      aria-label="运行态与启停控制"
      class="bg-white border border-slate-200 rounded-lg p-5 space-y-4"
    >
      <div class="flex flex-col md:flex-row md:items-center md:justify-between gap-4">
        <div class="space-y-1.5 min-w-0">
          <div class="flex flex-wrap items-center gap-2">
            <Activity size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
            <h2 class="text-sm font-semibold text-slate-900">网关运行态</h2>
            <span
              class="inline-flex items-center gap-1.5 rounded border px-2 py-0.5 text-[11px] font-medium {status.networkCaptureActive
                ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
                : 'bg-slate-100 text-slate-600 border-slate-200'}"
            >
              {#if status.networkCaptureActive}
                <ShieldCheck size={12} aria-hidden="true" />
                <span>网络捕获已接管</span>
              {:else}
                <ShieldOff size={12} aria-hidden="true" />
                <span>未接管流量</span>
              {/if}
            </span>
          </div>
          <p class="text-xs text-slate-500">
            启动于 <span class="font-mono tabular-nums text-slate-700"
              >{formatGatewayTimestamp(status.startedAt)}</span
            >
          </p>
        </div>

        <div class="flex flex-wrap items-center gap-2 shrink-0">
          {#if lifecycle === 'uninitialized'}
            <a
              href="#/gateway/config"
              onclick={(e) => {
                e.preventDefault();
                store.navigate('gateway', { gatewaySection: 'config' });
              }}
              class="btn btn-primary"
            >
              <SlidersHorizontal size={13} aria-hidden="true" />
              <span>前往配置</span>
            </a>
          {:else if lifecycle === 'stopped' && recovery.isStartupDelay}
            <button type="button" onclick={handleStart} disabled={isBusy} class="btn btn-primary">
              <Play size={13} aria-hidden="true" />
              <span>{gatewayStore.actionBusy === 'start' ? '启动中…' : '立即启动'}</span>
            </button>
            <button
              type="button"
              onclick={handleStop}
              disabled={isBusy}
              class="btn btn-secondary btn-danger"
            >
              <Square size={13} aria-hidden="true" />
              <span>{gatewayStore.actionBusy === 'stop' ? '停止中…' : '停止网关'}</span>
            </button>
          {:else if lifecycle === 'stopped'}
            <button type="button" onclick={handleStart} disabled={isBusy} class="btn btn-primary">
              <Play size={13} aria-hidden="true" />
              <span>{gatewayStore.actionBusy === 'start' ? '启动中…' : '启动网关'}</span>
            </button>
          {:else if lifecycle === 'error'}
            <button type="button" onclick={handleStart} disabled={isBusy} class="btn btn-primary">
              <RotateCw size={13} aria-hidden="true" />
              <span>{gatewayStore.actionBusy === 'start' ? '重试中…' : '重试启动'}</span>
            </button>
            {#if recovery.isBackoffRetry}
              <button
                type="button"
                onclick={handleStop}
                disabled={isBusy}
                class="btn btn-secondary btn-danger"
              >
                <Square size={13} aria-hidden="true" />
                <span>{gatewayStore.actionBusy === 'stop' ? '停止中…' : '停止网关'}</span>
              </button>
            {/if}
          {:else}
            <button
              type="button"
              onclick={handleRestartSingBox}
              disabled={isBusy}
              class="btn btn-secondary btn-warning"
            >
              <RotateCw
                size={13}
                class={gatewayStore.actionBusy === 'restart' ? 'animate-spin' : ''}
                aria-hidden="true"
              />
              <span>{gatewayStore.actionBusy === 'restart' ? '重启中…' : '重启 sing-box'}</span>
            </button>
            <button
              type="button"
              onclick={handleStop}
              disabled={isBusy}
              class="btn btn-secondary btn-danger"
            >
              <Square size={13} aria-hidden="true" />
              <span>{gatewayStore.actionBusy === 'stop' ? '停止中…' : '停止网关'}</span>
            </button>
          {/if}
        </div>
      </div>

      {#if lifecycle === 'uninitialized'}
        <div
          class="rounded-md border border-amber-200 bg-amber-50 px-3.5 py-2.5 text-xs text-amber-800 flex items-start gap-2"
        >
          <AlertTriangle size={15} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
          <div class="leading-relaxed">
            尚未完成网关初始化配置。请先准备 <span class="font-mono">sing-box 二进制</span
            >、源地址与劫持意图，再启动网关。
          </div>
        </div>
      {:else if lifecycle === 'stopped' && recovery.isStartupDelay}
        <div
          class="rounded-md border border-brand-200 bg-brand-50 px-3.5 py-2.5 text-xs text-slate-900 flex items-start gap-2"
        >
          <Clock size={15} class="text-brand-600 shrink-0 mt-0.5" aria-hidden="true" />
          <div class="space-y-0.5 leading-relaxed min-w-0">
            <div class="font-medium">
              {#if recovery.inFlight}
                正在尝试冷启动拉起 sing-box…
              {:else}
                冷启动延迟等待中（{recovery.startupDelaySecs}s）
              {/if}
            </div>
            {#if !recovery.inFlight}
              <div>
                计划启动时间：<span class="font-mono tabular-nums">{recovery.nextAttemptLabel}</span
                >{#if recovery.countdownLabel}
                  （剩余 <span class="font-mono tabular-nums">{recovery.countdownLabel}</span>）
                {/if}
              </div>
              <div class="text-slate-700">
                可点击「立即启动」跳过等待，或点击「停止网关」取消本次自动启动。
              </div>
            {/if}
          </div>
        </div>
      {:else if lifecycle === 'running' && recovery.active && recovery.inFlight}
        <div
          class="rounded-md border border-brand-200 bg-brand-50 px-3.5 py-2.5 text-xs text-slate-900 flex items-start gap-2"
        >
          <Clock size={15} class="text-brand-600 shrink-0 mt-0.5" aria-hidden="true" />
          <div class="leading-relaxed">
            {recovery.isStartupDelay
              ? '冷启动拉起中，正在通过健康观察窗口校验…'
              : '自动重试拉起中，正在通过健康观察窗口校验…'}
          </div>
        </div>
      {:else if lifecycle === 'error' && (status.lastError || recovery.isBackoffRetry)}
        <div
          class="rounded-md border border-rose-200 bg-rose-50 px-3.5 py-2.5 text-xs text-rose-800 flex items-start gap-2"
        >
          <AlertCircle size={15} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
          <div class="space-y-1 min-w-0">
            {#if status.lastError}
              <div class="font-medium">最近异常原因</div>
              <div class="font-mono break-all">{status.lastError}</div>
            {/if}
            {#if recovery.isBackoffRetry}
              <div class="pt-1 border-t border-rose-200/70 space-y-0.5 text-rose-900">
                <div class="font-medium">
                  自动退避恢复中（连续失败 <span class="font-mono tabular-nums"
                    >{recovery.consecutiveFailures}</span
                  >
                  次 · 触发：{recovery.triggerLabel}）
                </div>
                {#if recovery.inFlight}
                  <div>正在自动重试拉起 sing-box…</div>
                {:else}
                  <div>
                    下次重试：<span class="font-mono tabular-nums">{recovery.nextAttemptLabel}</span
                    >{#if recovery.countdownLabel}
                      （倒计时 <span class="font-mono tabular-nums">{recovery.countdownLabel}</span
                      >）
                    {/if}
                  </div>
                {/if}
                <div class="text-rose-700">
                  上次尝试：<span class="font-mono tabular-nums">{recovery.lastAttemptLabel}</span>
                </div>
              </div>
            {/if}
          </div>
        </div>
      {/if}

      <div class="grid grid-cols-2 lg:grid-cols-4 gap-3 pt-1">
        <div class="rounded-md border border-slate-200 bg-slate-50 px-3.5 py-2.5">
          <div class="text-[11px] font-medium text-slate-500">网关进程 PID</div>
          <div class="text-base font-semibold text-slate-900 font-mono tabular-nums mt-1">
            {status.gatewayPid ?? '--'}
          </div>
        </div>
        <div class="rounded-md border border-slate-200 bg-slate-50 px-3.5 py-2.5">
          <div class="text-[11px] font-medium text-slate-500">sing-box PID</div>
          <div class="text-base font-semibold text-slate-900 font-mono tabular-nums mt-1">
            {status.singBoxPid ?? '--'}
          </div>
        </div>
        <div class="rounded-md border border-slate-200 bg-slate-50 px-3.5 py-2.5">
          <div class="text-[11px] font-medium text-slate-500">运行时长</div>
          <div class="text-base font-semibold text-slate-900 font-mono tabular-nums mt-1">
            {formatGatewayUptime(status.startedAt, nowMs)}
          </div>
        </div>
        <div class="rounded-md border border-slate-200 bg-slate-50 px-3.5 py-2.5">
          <div class="text-[11px] font-medium text-slate-500">捕获接管状态</div>
          <div class="text-base font-semibold text-slate-900 mt-1">
            {status.networkCaptureActive ? '已接管' : '未接管'}
          </div>
        </div>
      </div>
    </section>

    <!-- 3 Ops Cards -->
    <GatewayOpsCards {status} />

    <!-- Diagnostics Panel -->
    <GatewayDiagnosticsPanel
      diagnostics={status.diagnostics}
      network={status.network}
      lifecycle={status.lifecycle}
      clashApiUiUrl={status.clashApiUiUrl}
    />
  {/if}
</div>
