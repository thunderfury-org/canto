<script>
  import { onMount, tick } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import {
    ADVANCED_GATEWAY_FIELD_IDS,
    normalizeDiagnosticWarnings,
    validateGatewayDraft,
  } from '../data/gatewayConfigDraft.js';
  import DiagnosticWarningsList from '../components/DiagnosticWarningsList.svelte';
  import GatewaySourceField from '../components/GatewaySourceField.svelte';
  import GatewayCaptureIntentFields from '../components/GatewayCaptureIntentFields.svelte';
  import GatewaySecurityBootstrapSection from '../components/GatewaySecurityBootstrapSection.svelte';
  import SkeletonBlock from '../components/SkeletonBlock.svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Save from 'lucide-svelte/icons/save';
  import Undo2 from 'lucide-svelte/icons/undo-2';

  let advancedOpen = $state(false);
  /** @type {Record<string, string>} */
  let fieldErrors = $state({});
  let testHints = $state(null);
  let lastRolledBack = $state(false);
  let sourceResetEpoch = $state(0);

  let draft = $derived(gatewayStore.gatewayConfigDraft);
  let lifecycle = $derived(gatewayStore.gatewayStatus?.lifecycle || 'uninitialized');
  let isRunning = $derived(lifecycle === 'running');
  let isDirty = $derived(gatewayStore.hasDirtyConfig);
  let warnings = $derived(normalizeDiagnosticWarnings(gatewayStore.gatewayConfigWarnings));
  let showSkeleton = $derived(gatewayStore.gatewayConfigLoading && !draft);

  onMount(() => {
    void gatewayStore.loadGatewayConfig({ preserveDirty: true });
    if (!gatewayStore.gatewayStatus) {
      void gatewayStore.loadGatewayStatus();
    }
  });

  async function handleDiscard() {
    if (!isDirty) return;
    const confirmed = await store.confirm({
      title: '放弃网关配置修改',
      message: '放弃后将丢弃当前未保存的草稿，并恢复为服务器上已保存的网关配置。',
      tone: 'warning',
      confirmText: '确认放弃',
      cancelText: '取消',
    });
    if (!confirmed) return;
    fieldErrors = {};
    lastRolledBack = false;
    testHints = null;
    sourceResetEpoch += 1;
    gatewayStore.discardGatewayConfig();
  }

  const COMMON_FIELD_IDS = {
    source: 'gw-source-input',
    refreshIntervalSecs: 'gw-source-refresh',
    ipv6: 'gw-ipv6-policy',
    customPorts: 'gw-custom-ports',
    cnIpUrls: 'gw-cnip-urls',
    cnIpv6Urls: 'gw-cnipv6-urls',
    cnIpRefreshIntervalSecs: 'gw-cnip-interval',
    clashApiListen: 'gw-clash-listen',
    clashApiUiUrl: 'gw-clash-ui-url',
    apiBaseUrl: 'gw-upd-api-base',
    downloadMirrors: 'gw-upd-mirrors',
  };

  async function focusFirstInvalidField(errs) {
    const keys = Object.keys(errs);
    const hasAdvancedError = keys.some((k) => k in ADVANCED_GATEWAY_FIELD_IDS);
    if (hasAdvancedError && !advancedOpen) {
      advancedOpen = true;
      await tick();
    }
    const firstKey = keys[0];
    const targetId = COMMON_FIELD_IDS[firstKey] || ADVANCED_GATEWAY_FIELD_IDS[firstKey];
    if (targetId && typeof document !== 'undefined') {
      document.getElementById(targetId)?.focus();
    }
  }

  async function handleSave() {
    if (!draft || gatewayStore.gatewayConfigSaving) return;
    lastRolledBack = false;
    const errs = validateGatewayDraft(draft, { requireSource: isRunning });
    fieldErrors = errs;
    const firstErr = Object.values(errs)[0];
    if (firstErr) {
      gatewayStore.gatewayConfigError = firstErr;
      await focusFirstInvalidField(errs);
      return;
    }

    const res = await gatewayStore.saveGatewayConfigWithConfirm(
      (opts) => store.confirm(opts),
      draft,
      { requireSource: isRunning },
    );
    if (res.cancelled) return;
    if (!res.ok) {
      lastRolledBack = Boolean(res.rolledBack);
      store.notify(
        res.rolledBack ? '应用失败，已自动回滚至上一份可用配置' : res.error || '保存网关配置失败',
        'error',
      );
      return;
    }
    fieldErrors = {};
    store.notify(res.data?.message || (isRunning ? '网关配置已保存并应用' : '网关配置已保存'));
  }
</script>

<div class="space-y-6">
  <!-- Header -->
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex flex-wrap items-center gap-2.5">
      <h1 class="text-lg font-semibold text-slate-900 tracking-tight">网关配置</h1>
      {#if isDirty}
        <span
          class="inline-flex items-center gap-1.5 rounded-full border border-amber-200 bg-amber-50 px-2.5 py-0.5 text-xs font-medium text-amber-800"
        >
          <span class="h-1.5 w-1.5 rounded-full bg-amber-500" aria-hidden="true"></span>
          <span>有未保存修改</span>
        </span>
      {:else if !gatewayStore.gatewayConfigInitialized && draft}
        <span
          class="inline-flex items-center rounded-full border border-slate-200 bg-slate-100 px-2.5 py-0.5 text-xs font-medium text-slate-600"
        >
          尚未初始化写入
        </span>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <button
        type="button"
        onclick={handleDiscard}
        disabled={!isDirty || gatewayStore.gatewayConfigSaving}
        class="btn btn-secondary"
      >
        <Undo2 size={13} aria-hidden="true" />
        <span>放弃修改</span>
      </button>
      <button
        type="button"
        onclick={handleSave}
        disabled={!draft || gatewayStore.gatewayConfigSaving}
        class="btn btn-primary"
      >
        <Save size={13} aria-hidden="true" />
        <span>
          {gatewayStore.gatewayConfigSaving ? '保存中…' : isRunning ? '保存并应用' : '保存配置'}
        </span>
      </button>
    </div>
  </div>

  {#if gatewayStore.gatewayConfigError}
    <div
      role="alert"
      aria-live="polite"
      class="rounded-lg border px-4 py-3 text-xs flex items-start gap-2.5 {lastRolledBack
        ? 'border-amber-200 bg-amber-50 text-amber-900'
        : 'border-rose-200 bg-rose-50 text-rose-700'}"
    >
      {#if lastRolledBack}
        <AlertTriangle size={15} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
        <div class="space-y-0.5 min-w-0">
          <div class="font-semibold">已自动回滚至变更前配置</div>
          <div class="break-words">{gatewayStore.gatewayConfigError}</div>
        </div>
      {:else if gatewayStore.gatewayConfigLoadError}
        <AlertCircle size={15} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
        <div class="space-y-0.5 min-w-0">
          <div class="font-semibold">当前 gateway.json 损坏或无法解析（已加载默认恢复表单）</div>
          <div class="break-words leading-relaxed">{gatewayStore.gatewayConfigError}</div>
          <div class="text-[11px] text-rose-600">
            请修正下方字段并点击「保存配置」以覆写修复 <span class="font-mono"
              >work_dir/gateway.json</span
            >。
          </div>
        </div>
      {:else}
        <AlertCircle size={15} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
        <span class="break-words leading-relaxed">{gatewayStore.gatewayConfigError}</span>
      {/if}
    </div>
  {/if}

  {#if warnings.length > 0}
    <DiagnosticWarningsList {warnings} copyLabel="复制命令" />
  {/if}

  {#if showSkeleton}
    <SkeletonBlock variant="list" rows={4} />
  {:else if draft}
    <!-- Common Section (expanded by default) -->
    <section
      aria-label="常用配置"
      class="bg-white border border-slate-200 rounded-lg overflow-hidden"
    >
      <div class="px-5 py-4 border-b border-slate-200">
        <h2 class="text-sm font-semibold text-slate-900">常用配置</h2>
        <p class="text-xs text-slate-500 mt-0.5">
          托管于 <span class="font-mono">work_dir/gateway.json</span>，保存时按最小影响面生效。
        </p>
      </div>

      <div class="p-5 space-y-5">
        <GatewaySourceField
          bind:draft={gatewayStore.gatewayConfigDraft}
          errors={fieldErrors}
          resetEpoch={sourceResetEpoch}
          onTestResult={(res) => (testHints = res)}
        />

        <div class="grid grid-cols-1 md:grid-cols-3 gap-4 pt-1 border-t border-slate-100">
          <label for="gw-source-refresh" class="block space-y-1.5">
            <span class="text-xs font-medium text-slate-700">源配置刷新周期（秒）</span>
            <input
              id="gw-source-refresh"
              name="refreshIntervalSecs"
              type="number"
              min="0"
              step="1"
              bind:value={gatewayStore.gatewayConfigDraft.singbox.refreshIntervalSecs}
              class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
            />
            {#if fieldErrors.refreshIntervalSecs}
              <span class="block text-xs text-rose-700">{fieldErrors.refreshIntervalSecs}</span>
            {/if}
            <span class="block text-[11px] text-slate-500">URL 源生效，设为 0 关闭周期刷新。</span>
          </label>
        </div>

        <div class="pt-1 border-t border-slate-100 space-y-3">
          {#if !gatewayStore.gatewayConfigDraft.network.enabled}
            <div
              class="rounded-md border border-amber-200 bg-amber-50/70 px-3.5 py-2.5 text-xs text-amber-900 flex items-start gap-2"
            >
              <AlertTriangle size={14} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
              <span>
                当前为<strong>仅代理（未启用捕获）</strong>，不会安装
                <span class="font-mono">table inet canto</span> 与策略路由；如需透明代理请勾选下方流量捕获开关。
              </span>
            </div>
          {/if}
          <GatewayCaptureIntentFields
            bind:draft={gatewayStore.gatewayConfigDraft}
            errors={fieldErrors}
            showNetworkEnableToggle={true}
            showCnIpRefreshInterval={true}
            {testHints}
          />
        </div>

        <!-- singbox.update -->
        <div class="pt-3 border-t border-slate-100 space-y-3">
          <h3 class="text-xs font-semibold text-slate-900">sing-box 二进制更新策略</h3>
          <div class="grid grid-cols-1 md:grid-cols-3 gap-4">
            <label for="gw-upd-version" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">版本频道</span>
              <input
                id="gw-upd-version"
                name="updateVersion"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.singbox.update.version}
                placeholder="1.14 / latest / 1.14.9"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
            </label>

            <label for="gw-upd-api-base" class="block space-y-1 md:col-span-2">
              <span class="text-xs font-medium text-slate-700">API 基础地址（可选）</span>
              <input
                id="gw-upd-api-base"
                name="apiBaseUrl"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.singbox.update.apiBaseUrl}
                placeholder="https://api.github.com"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
              {#if fieldErrors.apiBaseUrl}
                <span class="block text-xs text-rose-700">{fieldErrors.apiBaseUrl}</span>
              {/if}
            </label>
          </div>

          <label for="gw-upd-mirrors" class="block space-y-1">
            <span class="text-xs font-medium text-slate-700">下载镜像前缀（每行一个）</span>
            <textarea
              id="gw-upd-mirrors"
              name="downloadMirrors"
              rows="2"
              spellcheck="false"
              bind:value={gatewayStore.gatewayConfigDraft.singbox.update.downloadMirrorsText}
              placeholder="https://ghproxy.example.com"
              class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
            ></textarea>
            {#if fieldErrors.downloadMirrors}
              <span class="block text-xs text-rose-700">{fieldErrors.downloadMirrors}</span>
            {/if}
          </label>

          <div class="flex flex-wrap gap-5 text-xs text-slate-700">
            <label class="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                bind:checked={gatewayStore.gatewayConfigDraft.singbox.update.autoDownload}
                class="rounded border-slate-300 text-brand-600"
              />
              <span>启动缺失时自动下载（<span class="font-mono">auto_download</span>）</span>
            </label>
            <label class="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                bind:checked={gatewayStore.gatewayConfigDraft.singbox.update.keepBackup}
                class="rounded border-slate-300 text-brand-600"
              />
              <span
                >保留 <span class="font-mono">.prev</span> 备份（<span class="font-mono"
                  >keep_backup</span
                >）</span
              >
            </label>
          </div>
        </div>
      </div>
    </section>

    <!-- Advanced Section (collapsed by default) -->
    <section
      aria-label="高级配置"
      class="bg-white border border-slate-200 rounded-lg overflow-hidden"
    >
      <h2>
        <button
          type="button"
          onclick={() => (advancedOpen = !advancedOpen)}
          aria-expanded={advancedOpen}
          aria-controls="gw-advanced-panel"
          class="w-full px-5 py-4 flex items-center justify-between gap-3 text-left hover:bg-slate-50 transition-colors"
        >
          <span>
            <span class="block text-sm font-semibold text-slate-900">高级配置</span>
            <span class="block text-xs font-normal text-slate-500 mt-0.5">
              监听端口、CIDR、路由标记、绕过规则与路径。
            </span>
          </span>
          {#if advancedOpen}
            <ChevronDown size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
          {:else}
            <ChevronRight size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
          {/if}
        </button>
      </h2>

      {#if advancedOpen}
        <div id="gw-advanced-panel" class="px-5 pb-5 pt-4 border-t border-slate-200 space-y-5">
          <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
            <label for="gw-startup-delay-secs" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">冷启动延迟（秒）</span>
              <input
                id="gw-startup-delay-secs"
                name="startupDelaySecs"
                type="number"
                min="0"
                max="3600"
                step="1"
                bind:value={gatewayStore.gatewayConfigDraft.startupDelaySecs}
                class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
              />
              {#if fieldErrors.startupDelaySecs}
                <span class="block text-xs text-rose-700">{fieldErrors.startupDelaySecs}</span>
              {/if}
              <span class="block text-[11px] text-slate-500">
                0–3600 秒，仅冷启动生效，不重启 sing-box。
              </span>
            </label>
          </div>

          <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
            <label for="gw-mixed-port" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">mixed_port</span>
              <input
                id="gw-mixed-port"
                name="mixedPort"
                type="number"
                min="1"
                max="65535"
                step="1"
                bind:value={gatewayStore.gatewayConfigDraft.network.mixedPort}
                class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
              />
              {#if fieldErrors.mixedPort}
                <span class="block text-xs text-rose-700">{fieldErrors.mixedPort}</span>
              {/if}
            </label>
            <label for="gw-tproxy-port" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">tproxy_port</span>
              <input
                id="gw-tproxy-port"
                name="tproxyPort"
                type="number"
                min="1"
                max="65535"
                step="1"
                bind:value={gatewayStore.gatewayConfigDraft.network.tproxyPort}
                class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
              />
              {#if fieldErrors.tproxyPort}
                <span class="block text-xs text-rose-700">{fieldErrors.tproxyPort}</span>
              {/if}
            </label>
            <label for="gw-dns-port" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">dns_port</span>
              <input
                id="gw-dns-port"
                name="dnsPort"
                type="number"
                min="1"
                max="65535"
                step="1"
                bind:value={gatewayStore.gatewayConfigDraft.network.dnsPort}
                class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
              />
              {#if fieldErrors.dnsPort}
                <span class="block text-xs text-rose-700">{fieldErrors.dnsPort}</span>
              {/if}
            </label>
          </div>

          <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
            <label for="gw-lan-cidrs" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">lan_cidrs（每行一个）</span>
              <textarea
                id="gw-lan-cidrs"
                name="lanCidrs"
                rows="2"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.lanCidrsText}
                placeholder="留空自动探测"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              ></textarea>
              {#if fieldErrors.lanCidrs}
                <span class="block text-xs text-rose-700">{fieldErrors.lanCidrs}</span>
              {/if}
            </label>
            <label for="gw-lan-ipv6-cidrs" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">lan_ipv6_cidrs（每行一个）</span>
              <textarea
                id="gw-lan-ipv6-cidrs"
                name="lanIpv6Cidrs"
                rows="2"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.lanIpv6CidrsText}
                placeholder="留空自动探测"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              ></textarea>
              {#if fieldErrors.lanIpv6Cidrs}
                <span class="block text-xs text-rose-700">{fieldErrors.lanIpv6Cidrs}</span>
              {/if}
            </label>
            <label for="gw-docker-cidrs" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">docker_cidrs（每行一个）</span>
              <textarea
                id="gw-docker-cidrs"
                name="dockerCidrs"
                rows="2"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.dockerCidrsText}
                placeholder="留空匹配 docker0"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              ></textarea>
              {#if fieldErrors.dockerCidrs}
                <span class="block text-xs text-rose-700">{fieldErrors.dockerCidrs}</span>
              {/if}
            </label>
            <label for="gw-docker-ipv6-cidrs" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">docker_ipv6_cidrs（每行一个）</span>
              <textarea
                id="gw-docker-ipv6-cidrs"
                name="dockerIpv6Cidrs"
                rows="2"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.dockerIpv6CidrsText}
                placeholder="留空沿用 docker0（需 docker_cidrs 为空）"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              ></textarea>
              {#if fieldErrors.dockerIpv6Cidrs}
                <span class="block text-xs text-rose-700">{fieldErrors.dockerIpv6Cidrs}</span>
              {/if}
            </label>
          </div>

          <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
            <label for="gw-fwmark" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">fwmark</span>
              <input
                id="gw-fwmark"
                name="fwmark"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.fwmark}
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
              {#if fieldErrors.fwmark}
                <span class="block text-xs text-rose-700">{fieldErrors.fwmark}</span>
              {/if}
            </label>
            <label for="gw-routing-mark" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">routing_mark</span>
              <input
                id="gw-routing-mark"
                name="routingMark"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.routingMark}
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
              {#if fieldErrors.routingMark}
                <span class="block text-xs text-rose-700">{fieldErrors.routingMark}</span>
              {/if}
            </label>
            <label for="gw-rule-priority" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">rule_priority</span>
              <input
                id="gw-rule-priority"
                name="rulePriority"
                type="number"
                min="2"
                max="32765"
                step="1"
                bind:value={gatewayStore.gatewayConfigDraft.network.rulePriority}
                class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
              />
              {#if fieldErrors.rulePriority}
                <span class="block text-xs text-rose-700">{fieldErrors.rulePriority}</span>
              {/if}
            </label>
          </div>

          <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
            <label for="gw-bypass-marks" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700"
                >bypass_marks（每行一个，如 0x80000/0xff0000）</span
              >
              <textarea
                id="gw-bypass-marks"
                name="bypassMarks"
                rows="2"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.bypassMarksText}
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              ></textarea>
              {#if fieldErrors.bypassMarks}
                <span class="block text-xs text-rose-700">{fieldErrors.bypassMarks}</span>
              {/if}
            </label>
            <label for="gw-dns-gids" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700"
                >dns_bypass_gids（逗号或空格分隔）</span
              >
              <input
                id="gw-dns-gids"
                name="dnsBypassGids"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.network.dnsBypassGidsText}
                placeholder="453"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
              {#if fieldErrors.dnsBypassGids}
                <span class="block text-xs text-rose-700">{fieldErrors.dnsBypassGids}</span>
              {/if}
            </label>
          </div>

          <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
            <label for="gw-hosts-paths" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">hosts_paths（每行一个）</span>
              <textarea
                id="gw-hosts-paths"
                name="hostsPaths"
                rows="2"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.singbox.hostsPathsText}
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              ></textarea>
            </label>
            <label for="gw-upd-target" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700"
                >singbox.update.target（可选覆盖）</span
              >
              <input
                id="gw-upd-target"
                name="updateTarget"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.singbox.update.target}
                placeholder="留空自动探测（如 linux-amd64-musl）"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
            </label>
          </div>

          <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
            <label for="gw-binary" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">binary（sing-box 二进制路径）</span>
              <input
                id="gw-binary"
                name="binary"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.singbox.binary}
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
              {#if fieldErrors.binary}
                <span class="block text-xs text-rose-700">{fieldErrors.binary}</span>
              {/if}
            </label>
            <label for="gw-config-path" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">config_path（运行时输出路径）</span>
              <input
                id="gw-config-path"
                name="configPath"
                type="text"
                autocomplete="off"
                spellcheck="false"
                bind:value={gatewayStore.gatewayConfigDraft.singbox.configPath}
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
              {#if fieldErrors.configPath}
                <span class="block text-xs text-rose-700">{fieldErrors.configPath}</span>
              {/if}
            </label>
          </div>
        </div>
      {/if}
    </section>
  {/if}

  <!-- Security & Read-only Bootstrap Info -->
  <GatewaySecurityBootstrapSection />
</div>
