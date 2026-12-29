<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import {
    classifyGatewayConfigChange,
    normalizeDiagnosticWarnings,
    validateGatewayDraft,
  } from '../data/gatewayConfigDraft.js';
  import GatewaySourceField from '../components/GatewaySourceField.svelte';
  import GatewayCaptureIntentFields from '../components/GatewayCaptureIntentFields.svelte';
  import GatewaySecurityBootstrapSection from '../components/GatewaySecurityBootstrapSection.svelte';
  import SkeletonBlock from '../components/SkeletonBlock.svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Check from 'lucide-svelte/icons/check';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Copy from 'lucide-svelte/icons/copy';
  import Save from 'lucide-svelte/icons/save';
  import Undo2 from 'lucide-svelte/icons/undo-2';

  let advancedOpen = $state(false);
  /** @type {Record<string, string>} */
  let fieldErrors = $state({});
  let testHints = $state(null);
  let lastRolledBack = $state(false);
  let copiedWarnIdx = $state(-1);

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
    gatewayStore.discardGatewayConfig();
  }

  async function handleSave() {
    if (!draft || gatewayStore.gatewayConfigSaving) return;
    lastRolledBack = false;
    const errs = validateGatewayDraft(draft, { requireSource: isRunning });
    fieldErrors = errs;
    const firstErr = Object.values(errs)[0];
    if (firstErr) {
      gatewayStore.gatewayConfigError = firstErr;
      return;
    }

    if (isRunning) {
      const impact = classifyGatewayConfigChange(gatewayStore.gatewayConfigSaved, draft);
      if (impact.requiresConfirm) {
        const confirmed = await store.confirm({
          title: impact.affectsSourceOrRuntime
            ? '确认保存并应用（将重启 sing-box）'
            : '确认更新网络规则',
          message: impact.affectsSourceOrRuntime
            ? '保存后将先预检并切换配置，随后重启 sing-box 子进程。健康观察失败会自动回滚。'
            : '保存后将原子更新策略路由与 table inet canto，不会重启 sing-box。',
          tone: impact.affectsSourceOrRuntime ? 'warning' : 'danger',
          confirmText: '保存并应用',
          cancelText: '取消',
          impacts: {
            title: '即将生效的变更',
            items: impact.summaryItems,
          },
        });
        if (!confirmed) return;
      }
    }

    const res = await gatewayStore.saveGatewayConfig(draft, { requireSource: isRunning });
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

  async function copyFixCommand(cmd, idx) {
    const ok = await copyTextToClipboard(cmd);
    if (ok) {
      copiedWarnIdx = idx;
      store.notify('已复制修复命令');
      setTimeout(() => {
        if (copiedWarnIdx === idx) copiedWarnIdx = -1;
      }, 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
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
      {:else}
        <AlertCircle size={15} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
        <span class="break-words leading-relaxed">{gatewayStore.gatewayConfigError}</span>
      {/if}
    </div>
  {/if}

  {#if warnings.length > 0}
    <div class="space-y-2">
      {#each warnings as warning, idx (`${warning.message}-${idx}`)}
        <div
          class="rounded-md border border-amber-200 bg-amber-50/70 px-3.5 py-2.5 text-xs text-amber-900"
        >
          <div class="flex items-start gap-2">
            <AlertTriangle size={14} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
            <span class="break-words leading-relaxed">{warning.message}</span>
          </div>
          {#if warning.fixCommand}
            <div
              class="mt-1.5 flex items-center justify-between gap-2 rounded border border-amber-200 bg-white px-2.5 py-1.5"
            >
              <code class="text-[11px] font-mono text-slate-800 break-all"
                >{warning.fixCommand}</code
              >
              <button
                type="button"
                onclick={() => copyFixCommand(warning.fixCommand, idx)}
                class="btn btn-secondary shrink-0"
              >
                {#if copiedWarnIdx === idx}
                  <Check size={12} class="text-emerald-600" aria-hidden="true" />
                  <span>已复制</span>
                {:else}
                  <Copy size={12} aria-hidden="true" />
                  <span>复制命令</span>
                {/if}
              </button>
            </div>
          {/if}
        </div>
      {/each}
    </div>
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
          onTestResult={(res) => (testHints = res)}
        />

        <div class="grid grid-cols-1 md:grid-cols-3 gap-4 pt-1 border-t border-slate-100">
          <label for="gw-source-refresh" class="block space-y-1.5">
            <span class="text-xs font-medium text-slate-700">源配置刷新周期（秒）</span>
            <input
              id="gw-source-refresh"
              type="number"
              min="0"
              bind:value={gatewayStore.gatewayConfigDraft.singbox.refreshIntervalSecs}
              class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
            />
            <span class="block text-[11px] text-slate-500">URL 源生效，设为 0 关闭周期刷新。</span>
          </label>
        </div>

        <div class="pt-1 border-t border-slate-100">
          <GatewayCaptureIntentFields
            bind:draft={gatewayStore.gatewayConfigDraft}
            errors={fieldErrors}
            showNetworkEnableToggle={false}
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
                type="text"
                bind:value={gatewayStore.gatewayConfigDraft.singbox.update.version}
                placeholder="1.14 / latest / 1.14.9"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              />
            </label>

            <label for="gw-upd-api-base" class="block space-y-1 md:col-span-2">
              <span class="text-xs font-medium text-slate-700">API 基础地址（可选）</span>
              <input
                id="gw-upd-api-base"
                type="text"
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
              rows="2"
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
      <button
        type="button"
        onclick={() => (advancedOpen = !advancedOpen)}
        aria-expanded={advancedOpen}
        class="w-full px-5 py-4 flex items-center justify-between gap-3 text-left hover:bg-slate-50 transition-colors"
      >
        <div>
          <h2 class="text-sm font-semibold text-slate-900">高级配置</h2>
          <p class="text-xs text-slate-500 mt-0.5">
            纯代理模式开关、监听端口、CIDR、路由标记、绕过规则与路径。
          </p>
        </div>
        {#if advancedOpen}
          <ChevronDown size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
        {:else}
          <ChevronRight size={16} class="text-slate-500 shrink-0" aria-hidden="true" />
        {/if}
      </button>

      {#if advancedOpen}
        <div class="px-5 pb-5 pt-4 border-t border-slate-200 space-y-5">
          <label
            class="flex items-start gap-2.5 rounded-md border border-slate-200 bg-slate-50/70 px-3.5 py-2.5 text-xs text-slate-800 cursor-pointer"
          >
            <input
              type="checkbox"
              bind:checked={gatewayStore.gatewayConfigDraft.network.enabled}
              class="mt-0.5 rounded border-slate-300 text-brand-600"
            />
            <span class="space-y-0.5">
              <span class="block font-medium text-slate-900"
                >启用网络流量捕获（<span class="font-mono">network.enabled</span>）</span
              >
              <span class="block text-[11px] text-slate-500">
                关闭即切换为纯代理模式，撤销 <span class="font-mono">table inet canto</span> 与策略路由。
              </span>
            </span>
          </label>

          <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
            <label for="gw-mixed-port" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">mixed_port</span>
              <input
                id="gw-mixed-port"
                type="number"
                min="1"
                max="65535"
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
                type="number"
                min="1"
                max="65535"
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
                type="number"
                min="1"
                max="65535"
                bind:value={gatewayStore.gatewayConfigDraft.network.dnsPort}
                class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
              />
              {#if fieldErrors.dnsPort}
                <span class="block text-xs text-rose-700">{fieldErrors.dnsPort}</span>
              {/if}
            </label>
          </div>

          <div class="grid grid-cols-1 md:grid-cols-3 gap-4">
            <label for="gw-lan-cidrs" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">lan_cidrs（每行一个）</span>
              <textarea
                id="gw-lan-cidrs"
                rows="2"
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
                rows="2"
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
                rows="2"
                bind:value={gatewayStore.gatewayConfigDraft.network.dockerCidrsText}
                placeholder="留空匹配 docker0"
                class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
              ></textarea>
              {#if fieldErrors.dockerCidrs}
                <span class="block text-xs text-rose-700">{fieldErrors.dockerCidrs}</span>
              {/if}
            </label>
          </div>

          <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
            <label for="gw-fwmark" class="block space-y-1">
              <span class="text-xs font-medium text-slate-700">fwmark</span>
              <input
                id="gw-fwmark"
                type="text"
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
                type="text"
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
                type="number"
                min="2"
                max="32765"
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
                rows="2"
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
                type="text"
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
                rows="2"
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
                type="text"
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
                type="text"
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
                type="text"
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
