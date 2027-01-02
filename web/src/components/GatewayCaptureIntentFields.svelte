<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import {
    draftToApiConfig,
    normalizeDiagnosticWarnings,
    parseListenPort,
    validateGatewayDraft,
  } from '../data/gatewayConfigDraft.js';
  import DiagnosticWarningsList from './DiagnosticWarningsList.svelte';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import Check from 'lucide-svelte/icons/check';
  import Copy from 'lucide-svelte/icons/copy';
  import Eye from 'lucide-svelte/icons/eye';

  let {
    draft = $bindable(),
    errors = {},
    showNetworkEnableToggle = false,
    showCnIpRefreshInterval = false,
    testHints = null,
  } = $props();

  let previewing = $state(false);
  let previewError = $state('');
  let previewRuleset = $state('');
  let previewWarnings = $state([]);
  let copiedRules = $state(false);

  async function runNftPreview() {
    if (previewing) return;
    const errs = validateGatewayDraft(draft, { requireSource: false });
    const previewKeys = [
      'ipv6',
      'captureScope',
      'captureProtocol',
      'customPorts',
      'mixedPort',
      'tproxyPort',
      'dnsPort',
      'rulePriority',
      'fwmark',
      'routingMark',
      'lanCidrs',
      'lanIpv6Cidrs',
      'dockerCidrs',
      'dockerIpv6Cidrs',
      'bypassMarks',
      'dnsBypassGids',
      'cnIpUrls',
      'cnIpv6Urls',
      'cnIpRefreshIntervalSecs',
      'clashApiListen',
    ];
    for (const key of previewKeys) {
      if (errs[key]) {
        previewError = errs[key];
        return;
      }
    }

    previewing = true;
    previewError = '';
    const apiNet = draftToApiConfig(draft).network;
    const payload = { network: apiNet };
    if (Array.isArray(testHints?.fakeipIpv4)) {
      payload.fakeipIpv4 = testHints.fakeipIpv4;
    }
    if (Array.isArray(testHints?.fakeipIpv6)) {
      payload.fakeipIpv6 = testHints.fakeipIpv6;
    }
    const draftListenPort = parseListenPort(draft?.singbox?.clashApiListen);
    if (draftListenPort !== null) {
      payload.clashApiPort = draftListenPort;
    } else if (typeof testHints?.clashApiPort === 'number') {
      payload.clashApiPort = testHints.clashApiPort;
    }
    const res = await gatewayStore.previewGatewayNft(payload);
    previewing = false;
    if (!res.ok) {
      previewError = res.error || '预览 nftables 规则失败';
      return;
    }
    previewRuleset = String(res.data?.ruleset ?? '');
    previewWarnings = normalizeDiagnosticWarnings(res.data?.warnings);
  }

  async function copyRuleset() {
    const ok = await copyTextToClipboard(previewRuleset);
    if (ok) {
      copiedRules = true;
      store.notify('已复制 nftables 规则');
      setTimeout(() => (copiedRules = false), 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
  }
</script>

<div class="space-y-4">
  {#if showNetworkEnableToggle}
    <label
      class="flex items-start gap-2.5 rounded-md border border-slate-200 bg-slate-50/70 px-3.5 py-2.5 text-xs text-slate-800 cursor-pointer"
    >
      <input
        type="checkbox"
        bind:checked={draft.network.enabled}
        class="mt-0.5 rounded border-slate-300 text-brand-600 focus:ring-brand-600"
      />
      <span class="space-y-0.5">
        <span class="block font-medium text-slate-900"
          >启用透明代理流量捕获（tproxy + nftables）</span
        >
        <span class="block text-[11px] text-slate-500">
          关闭后仅代理（未启用捕获），不安装 <span class="font-mono">table inet canto</span> 与策略路由。
        </span>
      </span>
    </label>
  {/if}

  <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
    <fieldset class="space-y-2">
      <legend class="text-xs font-medium text-slate-700">劫持范围</legend>
      <div class="flex flex-wrap gap-3 text-xs text-slate-700">
        <label class="inline-flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            bind:checked={draft.network.lan}
            class="rounded border-slate-300 text-brand-600"
          />
          <span>局域网 (LAN)</span>
        </label>
        <label class="inline-flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            bind:checked={draft.network.local}
            class="rounded border-slate-300 text-brand-600"
          />
          <span>本机进程</span>
        </label>
        <label class="inline-flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            bind:checked={draft.network.docker}
            class="rounded border-slate-300 text-brand-600"
          />
          <span>Docker 容器</span>
        </label>
      </div>
      {#if errors?.captureScope}
        <p class="text-xs text-rose-700">{errors.captureScope}</p>
      {/if}
    </fieldset>

    <fieldset class="space-y-2">
      <legend class="text-xs font-medium text-slate-700">劫持协议</legend>
      <div class="flex flex-wrap gap-3 text-xs text-slate-700">
        <label class="inline-flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            bind:checked={draft.network.tcp}
            class="rounded border-slate-300 text-brand-600"
          />
          <span>TCP</span>
        </label>
        <label class="inline-flex items-center gap-1.5 cursor-pointer">
          <input
            type="checkbox"
            bind:checked={draft.network.udp}
            class="rounded border-slate-300 text-brand-600"
          />
          <span>UDP</span>
        </label>
      </div>
      {#if errors?.captureProtocol}
        <p class="text-xs text-rose-700">{errors.captureProtocol}</p>
      {/if}
    </fieldset>
  </div>

  <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
    <div class="space-y-1.5">
      <label for="gw-ipv6-policy" class="text-xs font-medium text-slate-700">IPv6 策略</label>
      <select
        id="gw-ipv6-policy"
        name="ipv6"
        bind:value={draft.network.ipv6}
        class="field w-full rounded px-3 py-2 text-xs text-slate-900"
      >
        <option value="passthrough">直通（仅劫持 IPv6 DNS，默认）</option>
        <option value="tproxy">tproxy 捕获（透明代理 IPv6 流量）</option>
        <option value="block">防泄漏拦截（拦截非大陆/非私网 IPv6）</option>
      </select>
      {#if errors?.ipv6}
        <p class="text-xs text-rose-700">{errors.ipv6}</p>
      {/if}
      <p class="text-[11px] text-slate-500">
        {#if draft.network.ipv6 === 'tproxy'}
          经 <span class="font-mono">tproxy-in</span> 与 IPv6
          <span class="font-mono">table 167</span>
          捕获 IPv6 流量，自动强制捕获 FakeIPv6 并绕过保留地址、LAN 前缀与大陆 IPv6。
        {:else if draft.network.ipv6 === 'block'}
          放行 ICMPv6、DNS、保留地址、LAN 前缀与大陆 IPv6，对其余公网 IPv6 执行
          <span class="font-mono">reject</span> 促使客户端快速回落 IPv4。
        {:else}
          仅保留 IPv6 DNS 防泄漏劫持，不捕获或拦截 IPv6 数据流量，零加载
          <span class="font-mono">cn_ipv6.txt</span>。
        {/if}
      </p>
    </div>

    <div class="space-y-1.5">
      <label for="gw-ports-mode" class="text-xs font-medium text-slate-700">端口范围</label>
      <select
        id="gw-ports-mode"
        bind:value={draft.network.portsMode}
        class="field w-full rounded px-3 py-2 text-xs text-slate-900"
      >
        <option value="common">常用端口（推荐）</option>
        <option value="all">全部端口</option>
        <option value="custom">自定义端口列表</option>
      </select>
    </div>

    {#if draft.network.portsMode === 'custom'}
      <div class="space-y-1.5 md:col-span-2">
        <label for="gw-custom-ports" class="text-xs font-medium text-slate-700">自定义端口</label>
        <input
          id="gw-custom-ports"
          name="customPorts"
          type="text"
          autocomplete="off"
          spellcheck="false"
          bind:value={draft.network.customPortsText}
          placeholder="80, 443, 8443"
          class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
        />
        {#if errors?.customPorts}
          <p class="text-xs text-rose-700">{errors.customPorts}</p>
        {/if}
      </div>
    {/if}
  </div>

  <div class="space-y-2.5 pt-1 border-t border-slate-100">
    <label class="inline-flex items-center gap-2 text-xs text-slate-800 cursor-pointer">
      <input
        type="checkbox"
        bind:checked={draft.network.bypassCn}
        class="rounded border-slate-300 text-brand-600"
      />
      <span class="font-medium">启用大陆 IP 绕过（<span class="font-mono">@cnip</span>）</span>
    </label>

    <div class="grid grid-cols-1 md:grid-cols-3 gap-4">
      <div class="space-y-1.5 {showCnIpRefreshInterval ? 'md:col-span-2' : 'md:col-span-3'}">
        <label for="gw-cnip-urls" class="text-xs font-medium text-slate-700">
          大陆 IP 列表 URL（每行一个，留空使用内置三源有序回退）
        </label>
        <textarea
          id="gw-cnip-urls"
          name="cnIpUrls"
          rows="2"
          spellcheck="false"
          bind:value={draft.network.cnIpUrlsText}
          placeholder="https://example.com/cn_ip.txt"
          class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
        ></textarea>
        {#if errors?.cnIpUrls}
          <p class="text-xs text-rose-700">{errors.cnIpUrls}</p>
        {/if}
      </div>

      {#if showCnIpRefreshInterval}
        <div class="space-y-1.5">
          <label for="gw-cnip-interval" class="text-xs font-medium text-slate-700">
            大陆 IP 刷新周期（秒）
          </label>
          <input
            id="gw-cnip-interval"
            name="cnIpRefreshIntervalSecs"
            type="number"
            min="0"
            step="1"
            bind:value={draft.network.cnIpRefreshIntervalSecs}
            class="field w-full rounded px-3 py-2 text-xs font-mono tabular-nums text-slate-900"
          />
          {#if errors?.cnIpRefreshIntervalSecs}
            <p class="text-xs text-rose-700">{errors.cnIpRefreshIntervalSecs}</p>
          {/if}
          <p class="text-[11px] text-slate-500">设为 0 关闭周期刷新。</p>
        </div>
      {/if}
    </div>

    {#if draft.network.bypassCn && draft.network.ipv6 !== 'passthrough'}
      <div class="space-y-1.5">
        <label for="gw-cnipv6-urls" class="text-xs font-medium text-slate-700">
          大陆 IPv6 列表 URL（每行一个，留空使用内置三源有序回退）
        </label>
        <textarea
          id="gw-cnipv6-urls"
          name="cnIpv6Urls"
          rows="2"
          spellcheck="false"
          bind:value={draft.network.cnIpv6UrlsText}
          placeholder="https://example.com/cn_ipv6.txt"
          class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
        ></textarea>
        {#if errors?.cnIpv6Urls}
          <p class="text-xs text-rose-700">{errors.cnIpv6Urls}</p>
        {/if}
      </div>
    {/if}
  </div>

  <div class="grid grid-cols-1 md:grid-cols-2 gap-4 pt-1 border-t border-slate-100">
    <div class="space-y-2 md:col-span-2">
      <label class="inline-flex items-center gap-2 text-xs text-slate-800 cursor-pointer">
        <input
          type="checkbox"
          bind:checked={draft.singbox.hostsEnabled}
          class="rounded border-slate-300 text-brand-600"
        />
        <span class="font-medium"
          >启用宿主 hosts 覆盖（注入 <span class="font-mono">canto-hosts</span> DNS）</span
        >
      </label>
    </div>

    <div class="space-y-1.5">
      <label for="gw-clash-listen" class="text-xs font-medium text-slate-700">
        clash_api 监听覆盖（可选）
      </label>
      <input
        id="gw-clash-listen"
        name="clashApiListen"
        type="text"
        autocomplete="off"
        spellcheck="false"
        bind:value={draft.singbox.clashApiListen}
        placeholder="0.0.0.0:9090"
        class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
      />
      {#if errors?.clashApiListen}
        <p class="text-xs text-rose-700">{errors.clashApiListen}</p>
      {/if}
      <p class="text-[11px] text-slate-500">
        留空则保留源配置原样；探测到的端口会自动受防火墙保护。
      </p>
    </div>

    <div class="space-y-1.5">
      <label for="gw-clash-ui-url" class="text-xs font-medium text-slate-700">
        外部 clash_api 面板地址（可选外链）
      </label>
      <input
        id="gw-clash-ui-url"
        name="clashApiUiUrl"
        type="text"
        autocomplete="off"
        spellcheck="false"
        bind:value={draft.clashApiUiUrl}
        placeholder="http://192.168.1.1:9090/ui"
        class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
      />
      {#if errors?.clashApiUiUrl}
        <p class="text-xs text-rose-700">{errors.clashApiUiUrl}</p>
      {/if}
    </div>
  </div>

  <!-- Read-only nftables preview -->
  <div class="pt-2 border-t border-slate-100 space-y-2.5">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <span class="text-xs text-slate-600"
        >只读预览将要下发的 <span class="font-mono">table inet canto</span> 规则集。</span
      >
      <button type="button" onclick={runNftPreview} disabled={previewing} class="btn btn-secondary">
        <Eye size={13} aria-hidden="true" />
        <span>{previewing ? '生成中…' : '预览 nftables 规则'}</span>
      </button>
    </div>

    {#if previewError}
      <div
        role="alert"
        class="rounded-md border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700 flex items-start gap-2"
      >
        <AlertCircle size={14} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
        <span class="break-words">{previewError}</span>
      </div>
    {/if}

    {#if previewWarnings.length > 0}
      <DiagnosticWarningsList warnings={previewWarnings} copyLabel="复制命令" />
    {/if}

    {#if previewRuleset}
      <div class="rounded-md border border-slate-200 bg-slate-50 overflow-hidden">
        <div
          class="flex items-center justify-between gap-2 border-b border-slate-200 bg-white px-3 py-1.5"
        >
          <span class="text-[11px] font-medium text-slate-600 font-mono">table inet canto</span>
          <button type="button" onclick={copyRuleset} class="btn btn-secondary">
            {#if copiedRules}
              <Check size={12} class="text-emerald-600" aria-hidden="true" />
              <span>已复制</span>
            {:else}
              <Copy size={12} aria-hidden="true" />
              <span>复制规则</span>
            {/if}
          </button>
        </div>
        <pre
          class="max-h-72 overflow-auto p-3 text-[11px] leading-relaxed font-mono text-slate-800">{previewRuleset}</pre>
      </div>
    {/if}
  </div>
</div>
