<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import {
    draftToApiConfig,
    normalizeDiagnosticWarnings,
    resolveStudioSubscriptionUrl,
  } from '../data/gatewayConfigDraft.js';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Check from 'lucide-svelte/icons/check';
  import CheckCircle2 from 'lucide-svelte/icons/check-circle-2';
  import Copy from 'lucide-svelte/icons/copy';
  import FlaskConical from 'lucide-svelte/icons/flask-conical';

  let { draft = $bindable(), errors = {}, onTestResult = null } = $props();

  let selectedProfileId = $state('');
  let testing = $state(false);
  let testError = $state('');
  let testResult = $state(null);
  let copiedIndex = $state(-1);

  let isHybrid = $derived(Boolean(gatewayStore.capabilities.studioEnabled));
  let profiles = $derived(Array.isArray(store.profiles) ? store.profiles : []);
  let testWarnings = $derived(normalizeDiagnosticWarnings(testResult?.warnings));

  function applyProfileSource(event) {
    const profileId = event.currentTarget.value;
    selectedProfileId = profileId;
    if (!profileId) return;
    const matched = profiles.find((item) => item.id === profileId);
    if (!matched) return;
    const origin = typeof window !== 'undefined' ? window.location.origin : '';
    const url = resolveStudioSubscriptionUrl(matched, origin);
    if (!url) {
      store.notify('该订阅缺少访问 Token，无法生成地址', 'error');
      return;
    }
    draft.singbox.source = url;
    testError = '';
    testResult = null;
    onTestResult?.(null);
    store.notify(`已填入订阅「${matched.name || matched.id}」的地址`);
  }

  async function runSourceTest() {
    if (testing) return;
    const source = String(draft?.singbox?.source ?? '').trim();
    if (!source) {
      testError = '请先填写源地址（本地路径或 HTTP(S) URL）';
      testResult = null;
      onTestResult?.(null);
      return;
    }
    testing = true;
    testError = '';
    const apiCfg = draftToApiConfig(draft);
    const payload = {
      source,
      binary: apiCfg.singbox.binary || undefined,
      hostsEnabled: apiCfg.singbox.hostsEnabled,
      hostsPaths: apiCfg.singbox.hostsPaths,
      clashApiListen: apiCfg.singbox.clashApiListen,
      network: apiCfg.network,
    };
    const res = await gatewayStore.testGatewaySource(payload);
    testing = false;
    if (!res.ok) {
      testResult = null;
      testError = res.error || res.data?.message || '源地址预检失败';
      onTestResult?.(null);
      return;
    }
    testResult = res.data;
    onTestResult?.(res.data);
  }

  async function copyFixCommand(cmd, idx) {
    const ok = await copyTextToClipboard(cmd);
    if (ok) {
      copiedIndex = idx;
      store.notify('已复制修复命令');
      setTimeout(() => {
        if (copiedIndex === idx) copiedIndex = -1;
      }, 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
  }
</script>

<div class="space-y-3">
  <div class="space-y-1.5">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <label for="gw-source-input" class="text-xs font-medium text-slate-700">
        源地址（本地 JSON 路径或 HTTP(S) URL）
      </label>
      {#if isHybrid}
        <label class="inline-flex items-center gap-1.5 text-xs text-slate-600">
          <span class="shrink-0">快捷引用本机订阅</span>
          <select
            aria-label="快捷引用本机订阅"
            value={selectedProfileId}
            onchange={applyProfileSource}
            disabled={profiles.length === 0}
            class="field rounded px-2 py-1 text-xs text-slate-800 max-w-52"
          >
            <option value="">
              {profiles.length === 0 ? '暂无已发布订阅' : '选择本机订阅填入…'}
            </option>
            {#each profiles as profile (profile.id)}
              <option value={profile.id}>{profile.name || profile.id}</option>
            {/each}
          </select>
        </label>
      {/if}
    </div>

    <div class="flex flex-col sm:flex-row gap-2">
      <input
        id="gw-source-input"
        type="text"
        bind:value={draft.singbox.source}
        oninput={() => {
          testError = '';
          selectedProfileId = '';
        }}
        placeholder="https://studio.example.com/sub/tok_xxx 或 /etc/canto/source.json"
        class="field flex-1 rounded px-3 py-2 text-xs font-mono text-slate-900"
      />
      <button
        type="button"
        onclick={runSourceTest}
        disabled={testing}
        class="btn btn-secondary shrink-0"
      >
        <FlaskConical size={13} aria-hidden="true" />
        <span>{testing ? '校验中…' : '测试拉取并校验'}</span>
      </button>
    </div>

    {#if errors?.source}
      <p class="text-xs text-rose-700">{errors.source}</p>
    {/if}
    <p class="text-[11px] text-slate-500">
      启动或保存时将拉取完整 sing-box 源配置、执行网关覆盖并运行 <span class="font-mono"
        >sing-box check</span
      >。
    </p>
  </div>

  {#if testError}
    <div
      role="alert"
      class="rounded-md border border-rose-200 bg-rose-50 px-3 py-2.5 text-xs text-rose-700 flex items-start gap-2"
    >
      <AlertCircle size={14} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
      <span class="break-words leading-relaxed">{testError}</span>
    </div>
  {/if}

  {#if testResult}
    <div
      class="rounded-md border border-emerald-200 bg-emerald-50/60 px-3.5 py-2.5 text-xs text-emerald-900 space-y-2"
    >
      <div class="flex items-start gap-2">
        <CheckCircle2 size={14} class="text-emerald-600 shrink-0 mt-0.5" aria-hidden="true" />
        <div class="min-w-0 flex-1 space-y-1">
          <div class="font-medium">
            {testResult.message || '源配置拉取、覆盖与 sing-box check 均通过'}
          </div>
          <div class="flex flex-wrap gap-2 text-[11px] text-slate-700">
            <span class="rounded border border-emerald-200 bg-white px-1.5 py-0.5 font-mono">
              FakeIP: {testResult.fakeipIpv4?.length
                ? testResult.fakeipIpv4.join(', ')
                : '未探测到'}
            </span>
            <span class="rounded border border-emerald-200 bg-white px-1.5 py-0.5 font-mono">
              clash_api: {testResult.clashApiPort ?? '未启用'}
            </span>
            <span
              class="rounded border px-1.5 py-0.5 {testResult.hasSniffRule
                ? 'border-emerald-200 bg-white text-emerald-700'
                : 'border-amber-200 bg-amber-50 text-amber-800'}"
            >
              sniff 规则: {testResult.hasSniffRule ? '已配置' : '缺失'}
            </span>
          </div>
        </div>
      </div>

      {#if testWarnings.length > 0}
        <div class="space-y-1.5 pt-1 border-t border-emerald-200/70">
          {#each testWarnings as warning, idx (`${warning.message}-${idx}`)}
            <div class="rounded border border-amber-200 bg-amber-50 px-2.5 py-2 text-amber-900">
              <div class="flex items-start gap-1.5">
                <AlertTriangle
                  size={13}
                  class="text-amber-600 shrink-0 mt-0.5"
                  aria-hidden="true"
                />
                <span class="text-[11px] leading-relaxed break-words">{warning.message}</span>
              </div>
              {#if warning.fixCommand}
                <div
                  class="mt-1.5 flex items-center justify-between gap-2 rounded border border-amber-200 bg-white px-2 py-1"
                >
                  <code class="text-[11px] font-mono text-slate-800 break-all"
                    >{warning.fixCommand}</code
                  >
                  <button
                    type="button"
                    onclick={() => copyFixCommand(warning.fixCommand, idx)}
                    class="btn btn-secondary shrink-0"
                  >
                    {#if copiedIndex === idx}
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
    </div>
  {/if}
</div>
