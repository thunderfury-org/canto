<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import {
    configToDraft,
    createDefaultGatewayDraft,
    isGatewayDraftDirty,
    isSingBoxVersionSupported,
    validateGatewayDraft,
  } from '../data/gatewayConfigDraft.js';
  import { buildDiagnosticWarnings } from '../data/gatewayView.js';
  import GatewaySourceField from './GatewaySourceField.svelte';
  import GatewayCaptureIntentFields from './GatewayCaptureIntentFields.svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Check from 'lucide-svelte/icons/check';
  import Copy from 'lucide-svelte/icons/copy';
  import Download from 'lucide-svelte/icons/download';
  import Play from 'lucide-svelte/icons/play';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import X from 'lucide-svelte/icons/x';

  const STEPS = [
    { id: 1, label: '环境预检' },
    { id: 2, label: '准备 sing-box' },
    { id: 3, label: '源地址与预检' },
    { id: 4, label: '劫持意图与网络' },
    { id: 5, label: '启动网关' },
  ];

  let step = $state(1);
  let loading = $state(true);
  let wizardDraft = $state(createDefaultGatewayDraft());
  let stepErrors = $state({});
  let lastTestResult = $state(null);
  let startError = $state('');
  let launchPhase = $state('');
  let copiedKey = $state('');

  let status = $derived(gatewayStore.gatewayStatus);
  let lifecycle = $derived(status?.lifecycle || 'uninitialized');
  let diagnostics = $derived(status?.diagnostics || null);
  let warnings = $derived(buildDiagnosticWarnings(diagnostics));
  let singBox = $derived(status?.singBox || null);
  let versionSupported = $derived(isSingBoxVersionSupported(singBox?.installedVersion));
  let isBusy = $derived(Boolean(gatewayStore.actionBusy));
  let isRunning = $derived(lifecycle === 'running');

  onMount(async () => {
    const res = await gatewayStore.loadGatewayConfig({ preserveDirty: false });
    if (res.ok && res.data?.config) {
      const next = configToDraft(res.data.config);
      if (!res.data.initialized) {
        next.network.enabled = true;
      }
      wizardDraft = next;
    } else if (!gatewayStore.gatewayConfigInitialized) {
      const next = createDefaultGatewayDraft();
      next.network.enabled = true;
      wizardDraft = next;
    }
    loading = false;
  });

  async function copyCommand(command, key) {
    const ok = await copyTextToClipboard(command);
    if (ok) {
      copiedKey = key;
      store.notify('已复制修复命令');
      setTimeout(() => {
        if (copiedKey === key) copiedKey = '';
      }, 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
  }

  async function handleCheckSingBox() {
    const res = await gatewayStore.checkSingBoxUpdate(wizardDraft.singbox.update.version);
    if (res.ok) {
      store.notify(`已检测到目标版本 ${res.data?.targetVersion || ''}`);
    } else {
      store.notify(res.error || '检查版本失败', 'error');
    }
  }

  async function handleInstallSingBox() {
    if (isRunning) {
      store.notify('网关运行中，请前往概览页执行在线二进制更新', 'error');
      return;
    }
    if (isGatewayDraftDirty(wizardDraft, gatewayStore.gatewayConfigSaved)) {
      const saveRes = await gatewayStore.saveGatewayConfig(wizardDraft, { requireSource: false });
      if (!saveRes.ok) {
        store.notify(saveRes.error || '保存下载参数失败', 'error');
        return;
      }
    }
    const res = await gatewayStore.installOrUpdateSingBox({
      version: wizardDraft.singbox.update.version,
      force: false,
      standby: true,
    });
    if (res.ok) {
      store.notify(res.data?.message || 'sing-box 二进制安装完成');
    } else {
      store.notify(res.error || '安装 sing-box 二进制失败', 'error');
    }
  }

  function nextStep() {
    stepErrors = {};
    startError = '';
    if (step === 3 && !String(wizardDraft.singbox.source ?? '').trim()) {
      stepErrors = { source: '请先填写源地址（本地路径或 HTTP(S) URL）' };
      return;
    }
    if (step === 4) {
      const errs = validateGatewayDraft(wizardDraft, { requireSource: false });
      if (Object.keys(errs).length > 0) {
        stepErrors = errs;
        return;
      }
    }
    if (step < STEPS.length) {
      step += 1;
    }
  }

  function prevStep() {
    stepErrors = {};
    startError = '';
    if (step > 1) step -= 1;
  }

  async function handleSaveAndStart() {
    stepErrors = {};
    startError = '';
    const errs = validateGatewayDraft(wizardDraft, { requireSource: true });
    if (Object.keys(errs).length > 0) {
      stepErrors = errs;
      startError = Object.values(errs)[0];
      return;
    }

    launchPhase = '正在保存 work_dir/gateway.json…';
    const saveRes = await gatewayStore.saveGatewayConfig(wizardDraft, { requireSource: true });
    if (!saveRes.ok) {
      launchPhase = '';
      startError = saveRes.error || '保存网关配置失败';
      return;
    }

    if (isRunning) {
      launchPhase = '';
      store.notify(saveRes.data?.message || '网关配置已保存并应用');
      gatewayStore.closeWizard();
      return;
    }

    launchPhase = '正在启动网关并观察健康窗口…';
    const startRes = await gatewayStore.startGateway();
    launchPhase = '';
    if (!startRes.ok) {
      startError = startRes.error || '启动网关失败，请排查后重试';
      return;
    }

    store.notify(startRes.data?.message || '网关已成功启动');
    gatewayStore.closeWizard();
  }
</script>

<section
  aria-label="网关初始化向导"
  class="bg-white border border-slate-200 rounded-lg overflow-hidden"
>
  <div
    class="px-5 py-4 border-b border-slate-200 flex flex-wrap items-center justify-between gap-3"
  >
    <div class="space-y-0.5">
      <h2 class="text-sm font-semibold text-slate-900">网关初始化向导</h2>
      <p class="text-xs text-slate-500">按步骤完成环境预检、二进制准备、源地址校验与首次启动。</p>
    </div>
    {#if lifecycle !== 'uninitialized'}
      <button type="button" onclick={() => gatewayStore.closeWizard()} class="btn btn-secondary">
        <X size={13} aria-hidden="true" />
        <span>退出向导</span>
      </button>
    {/if}
  </div>

  <!-- Stepper -->
  <ol
    aria-label="初始化步骤"
    class="px-5 py-3 border-b border-slate-200 bg-slate-50/70 flex items-center gap-2 overflow-x-auto no-scrollbar"
  >
    {#each STEPS as item (item.id)}
      <li class="shrink-0">
        <button
          type="button"
          onclick={() => {
            stepErrors = {};
            startError = '';
            step = item.id;
          }}
          class="inline-flex items-center gap-1.5 rounded-md border px-2.5 py-1.5 text-xs font-medium transition-colors {step ===
          item.id
            ? 'border-brand-200 bg-brand-50 text-brand-700'
            : step > item.id
              ? 'border-emerald-200 bg-emerald-50 text-emerald-700'
              : 'border-slate-200 bg-white text-slate-600 hover:bg-slate-50'}"
        >
          <span
            class="inline-flex h-4 w-4 items-center justify-center rounded-full text-[10px] font-mono {step ===
            item.id
              ? 'bg-brand-600 text-white'
              : step > item.id
                ? 'bg-emerald-600 text-white'
                : 'bg-slate-200 text-slate-700'}"
          >
            {item.id}
          </span>
          <span>{item.label}</span>
        </button>
      </li>
    {/each}
  </ol>

  <div class="p-5 space-y-5">
    {#if loading}
      <p class="text-xs text-slate-500">正在加载当前网关配置…</p>
    {:else if step === 1}
      <div class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="space-y-0.5">
            <h3 class="text-sm font-semibold text-slate-900">Step 1 · 环境预检</h3>
            <p class="text-xs text-slate-500">
              仅探测并给出修复命令，不自动篡改宿主机 <span class="font-mono">fw4</span> 或 sysctl 规则。
            </p>
          </div>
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
            <span>重新探测</span>
          </button>
        </div>

        <div class="grid grid-cols-2 lg:grid-cols-4 gap-3 text-xs">
          <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3">
            <div class="text-[11px] text-slate-500">nft 命令</div>
            <div
              class="mt-1 font-medium {diagnostics?.nftAvailable
                ? 'text-emerald-700'
                : 'text-rose-700'}"
            >
              {diagnostics?.nftAvailable ? '可用' : '缺失'}
            </div>
          </div>
          <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3">
            <div class="text-[11px] text-slate-500">ip 命令</div>
            <div
              class="mt-1 font-medium {diagnostics?.ipAvailable
                ? 'text-emerald-700'
                : 'text-rose-700'}"
            >
              {diagnostics?.ipAvailable ? '可用' : '缺失'}
            </div>
          </div>
          <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3">
            <div class="text-[11px] text-slate-500">探测到 LAN CIDR</div>
            <div class="mt-1 font-mono text-[11px] text-slate-800 break-words">
              {diagnostics?.lanIpv4Cidrs?.length ? diagnostics.lanIpv4Cidrs.join(', ') : '未探测到'}
            </div>
          </div>
          <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3">
            <div class="text-[11px] text-slate-500">DNS 绕过 GID</div>
            <div class="mt-1 font-mono text-[11px] text-slate-800">
              {diagnostics?.dnsBypassGids?.length ? diagnostics.dnsBypassGids.join(', ') : '无'}
            </div>
          </div>
        </div>

        {#if warnings.length > 0}
          <div class="space-y-2.5">
            {#each warnings as warning (warning.key)}
              <div class="rounded-md border border-amber-200 bg-amber-50/70 p-3.5 space-y-2">
                <div class="flex items-start gap-2">
                  <AlertTriangle
                    size={15}
                    class="text-amber-600 shrink-0 mt-0.5"
                    aria-hidden="true"
                  />
                  <div class="min-w-0 flex-1">
                    <div class="text-xs font-semibold text-amber-900">{warning.title}</div>
                    <p class="text-xs text-amber-800 mt-0.5 leading-relaxed break-words">
                      {warning.message}
                    </p>
                  </div>
                </div>
                {#if warning.fixCommand}
                  <div
                    class="flex flex-col sm:flex-row sm:items-center justify-between gap-2 rounded border border-amber-200 bg-white px-3 py-2"
                  >
                    <code class="text-[11px] font-mono text-slate-800 break-all"
                      >{warning.fixCommand}</code
                    >
                    <button
                      type="button"
                      onclick={() => copyCommand(warning.fixCommand, warning.key)}
                      class="btn btn-secondary shrink-0"
                    >
                      {#if copiedKey === warning.key}
                        <Check size={12} class="text-emerald-600" aria-hidden="true" />
                        <span>已复制</span>
                      {:else}
                        <Copy size={12} aria-hidden="true" />
                        <span>复制修复命令</span>
                      {/if}
                    </button>
                  </div>
                {/if}
              </div>
            {/each}
          </div>
        {:else}
          <div
            class="rounded-md border border-emerald-200 bg-emerald-50/60 px-3.5 py-2.5 text-xs text-emerald-800 flex items-center gap-2"
          >
            <ShieldCheck size={15} class="text-emerald-600 shrink-0" aria-hidden="true" />
            <span>未检测到 fw4 syn_flood 或 br_netfilter 冲突告警。</span>
          </div>
        {/if}
      </div>
    {:else if step === 2}
      <div class="space-y-4">
        <div class="space-y-0.5">
          <h3 class="text-sm font-semibold text-slate-900">Step 2 · 准备 sing-box 二进制</h3>
          <p class="text-xs text-slate-500">
            需准备 <span class="font-mono">sing-box &gt;= 1.14.0</span>，待机态下载会强制执行 SHA256
            校验。
          </p>
        </div>

        <div class="grid grid-cols-1 sm:grid-cols-3 gap-3 text-xs">
          <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3">
            <div class="text-[11px] text-slate-500">本地探测版本</div>
            <div class="mt-1 flex flex-wrap items-center gap-1.5">
              <span class="font-mono font-semibold text-slate-900">
                {singBox?.installedVersion || '未安装'}
              </span>
              {#if singBox?.installedVersion}
                <span
                  class="rounded border px-1.5 py-0.5 text-[10px] font-medium {versionSupported
                    ? 'border-emerald-200 bg-emerald-50 text-emerald-700'
                    : 'border-rose-200 bg-rose-50 text-rose-700'}"
                >
                  {versionSupported ? '满足 >= 1.14' : '版本过低'}
                </span>
              {/if}
            </div>
          </div>
          <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3">
            <div class="text-[11px] text-slate-500">目标架构</div>
            <div class="mt-1 font-mono text-slate-900">{singBox?.assetTarget || '自动探测'}</div>
          </div>
          <div class="rounded-md border border-slate-200 bg-slate-50/70 p-3">
            <div class="text-[11px] text-slate-500">托管路径</div>
            <div class="mt-1 font-mono text-[11px] text-slate-900 break-all">
              {singBox?.binaryPath || wizardDraft.singbox.binary}
            </div>
          </div>
        </div>

        <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
          <label for="wiz-sb-binary" class="block space-y-1">
            <span class="text-xs font-medium text-slate-700">二进制路径</span>
            <input
              id="wiz-sb-binary"
              type="text"
              bind:value={wizardDraft.singbox.binary}
              class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
            />
          </label>
          <label for="wiz-sb-version" class="block space-y-1">
            <span class="text-xs font-medium text-slate-700">版本频道</span>
            <input
              id="wiz-sb-version"
              type="text"
              bind:value={wizardDraft.singbox.update.version}
              placeholder="1.14 / latest / 1.14.9"
              class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
            />
          </label>
          <label for="wiz-sb-api-base" class="block space-y-1">
            <span class="text-xs font-medium text-slate-700">GitHub API 反代（可选）</span>
            <input
              id="wiz-sb-api-base"
              type="text"
              bind:value={wizardDraft.singbox.update.apiBaseUrl}
              placeholder="https://api.github.com"
              class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
            />
          </label>
          <label for="wiz-sb-mirrors" class="block space-y-1">
            <span class="text-xs font-medium text-slate-700">下载镜像前缀（每行一个，可选）</span>
            <textarea
              id="wiz-sb-mirrors"
              rows="2"
              bind:value={wizardDraft.singbox.update.downloadMirrorsText}
              placeholder="https://ghproxy.example.com"
              class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
            ></textarea>
          </label>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onclick={handleCheckSingBox}
            disabled={gatewayStore.singBoxChecking}
            class="btn btn-secondary"
          >
            <RefreshCw
              size={13}
              class={gatewayStore.singBoxChecking ? 'animate-spin' : ''}
              aria-hidden="true"
            />
            <span>{gatewayStore.singBoxChecking ? '检查中…' : '检查可用版本'}</span>
          </button>
          {#if !isRunning}
            <button
              type="button"
              onclick={handleInstallSingBox}
              disabled={isBusy}
              class="btn btn-secondary"
            >
              <Download size={13} aria-hidden="true" />
              <span>
                {gatewayStore.actionBusy === 'singbox-update'
                  ? '正在下载校验…'
                  : '下载并安装 sing-box'}
              </span>
            </button>
          {:else}
            <span class="text-xs text-slate-500">
              当前网关运行中，如需变更版本请返回概览页执行在线二进制更新。
            </span>
          {/if}
        </div>

        {#if gatewayStore.singBoxCheckResult}
          <div
            class="rounded-md border border-slate-200 bg-slate-50 px-3 py-2 text-xs text-slate-700"
          >
            目标版本：<span class="font-mono font-semibold"
              >{gatewayStore.singBoxCheckResult.targetVersion}</span
            >（{gatewayStore.singBoxCheckResult.upToDate ? '已是最新' : '可下载安装'}）
          </div>
        {/if}

        {#if gatewayStore.actionError}
          <div
            role="alert"
            class="rounded-md border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700 flex items-start gap-2"
          >
            <AlertCircle size={14} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
            <span>{gatewayStore.actionError}</span>
          </div>
        {/if}
      </div>
    {:else if step === 3}
      <div class="space-y-4">
        <div class="space-y-0.5">
          <h3 class="text-sm font-semibold text-slate-900">Step 3 · 配置源地址与预检</h3>
          <p class="text-xs text-slate-500">
            填写本地文件路径或 HTTP(S) URL，并建议先执行一次拉取校验。
          </p>
        </div>
        <GatewaySourceField
          bind:draft={wizardDraft}
          errors={stepErrors}
          onTestResult={(res) => (lastTestResult = res)}
        />
      </div>
    {:else if step === 4}
      <div class="space-y-4">
        <div class="space-y-0.5">
          <h3 class="text-sm font-semibold text-slate-900">Step 4 · 配置劫持意图与网络参数</h3>
          <p class="text-xs text-slate-500">设置代理捕获范围、协议、端口与大陆 IP 绕过参数。</p>
        </div>
        <GatewayCaptureIntentFields
          bind:draft={wizardDraft}
          errors={stepErrors}
          showNetworkEnableToggle={true}
          testHints={lastTestResult}
        />
      </div>
    {:else}
      <div class="space-y-4">
        <div class="space-y-0.5">
          <h3 class="text-sm font-semibold text-slate-900">Step 5 · 确认并启动网关</h3>
          <p class="text-xs text-slate-500">
            保存至 <span class="font-mono">work_dir/gateway.json</span>
            {isRunning ? '并应用变更。' : '后立即启动网关并观察启动健康窗口。'}
          </p>
        </div>

        <dl
          class="rounded-md border border-slate-200 bg-slate-50/70 divide-y divide-slate-200 text-xs"
        >
          <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
            <dt class="text-slate-500">sing-box 二进制</dt>
            <dd class="font-mono text-slate-900 break-all text-right">
              {wizardDraft.singbox.binary}
            </dd>
          </div>
          <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
            <dt class="text-slate-500">源地址</dt>
            <dd class="font-mono text-slate-900 break-all text-right">
              {wizardDraft.singbox.source || '未填写'}
            </dd>
          </div>
          <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
            <dt class="text-slate-500">流量捕获</dt>
            <dd class="text-slate-900 text-right">
              {wizardDraft.network.enabled
                ? `启用（${[wizardDraft.network.lan ? 'LAN' : '', wizardDraft.network.local ? '本机' : '', wizardDraft.network.docker ? 'Docker' : ''].filter(Boolean).join('/')} · ${[wizardDraft.network.tcp ? 'TCP' : '', wizardDraft.network.udp ? 'UDP' : ''].filter(Boolean).join('/')} · ${wizardDraft.network.bypassCn ? '绕过大陆 IP' : '不绕过大陆 IP'}）`
                : '关闭（纯代理模式）'}
            </dd>
          </div>
          <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
            <dt class="text-slate-500">hosts 覆盖</dt>
            <dd class="text-slate-900">{wizardDraft.singbox.hostsEnabled ? '启用' : '关闭'}</dd>
          </div>
        </dl>

        {#if launchPhase}
          <div
            aria-live="polite"
            class="rounded-md border border-brand-200 bg-brand-50 px-3.5 py-2.5 text-xs text-brand-700 flex items-center gap-2"
          >
            <RotateCw size={14} class="animate-spin shrink-0" aria-hidden="true" />
            <span>{launchPhase}</span>
          </div>
        {/if}

        {#if startError}
          <div
            role="alert"
            class="rounded-md border border-rose-200 bg-rose-50 px-3.5 py-2.5 text-xs text-rose-700 space-y-2"
          >
            <div class="flex items-start gap-2">
              <AlertCircle size={15} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
              <span class="break-words leading-relaxed">{startError}</span>
            </div>
            <div class="flex flex-wrap gap-2">
              <button
                type="button"
                onclick={() => {
                  startError = '';
                  step = 3;
                }}
                class="btn btn-secondary"
              >
                返回修改
              </button>
              <button
                type="button"
                onclick={handleSaveAndStart}
                disabled={isBusy || gatewayStore.gatewayConfigSaving}
                class="btn btn-secondary"
              >
                重试启动
              </button>
            </div>
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- Wizard footer navigation -->
  <div
    class="px-5 py-3.5 border-t border-slate-200 bg-slate-50/70 flex items-center justify-between gap-3"
  >
    <button type="button" onclick={prevStep} disabled={step === 1} class="btn btn-secondary">
      上一步
    </button>

    {#if step < STEPS.length}
      <button type="button" onclick={nextStep} disabled={loading} class="btn btn-primary">
        下一步
      </button>
    {:else}
      <button
        type="button"
        onclick={handleSaveAndStart}
        disabled={loading || isBusy || gatewayStore.gatewayConfigSaving}
        class="btn btn-primary"
      >
        <Play size={13} aria-hidden="true" />
        <span>
          {gatewayStore.gatewayConfigSaving || isBusy
            ? '处理中…'
            : isRunning
              ? '保存并应用配置'
              : '保存配置并启动网关'}
        </span>
      </button>
    {/if}
  </div>
</section>
