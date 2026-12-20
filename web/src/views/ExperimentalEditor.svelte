<script>
  import {
    clashModeOptions,
    clashOtherText,
    cacheOtherText,
    disableClashApi,
    enableClashApi,
    logLevelOptions,
    logOtherText,
    parseTopLevelModuleJson,
    sectionJsonText,
    withCacheEnabled,
    withCacheField,
    withCacheOther,
    withClashField,
    withClashOther,
    withExperimentalSection,
    withLogDisabled,
    withLogLevel,
    withLogOther,
    withLogOutput,
    withLogTimestamp,
  } from '../data/experimental.js';
  import ScrollText from 'lucide-svelte/icons/scroll-text';
  import Radio from 'lucide-svelte/icons/radio';
  import ModuleOverrideControl from '../components/ModuleOverrideControl.svelte';

  let {
    log = null,
    experimental = null,
    ntp = null,
    certificate = null,
    services = null,
    isDerived = false,
    overriddenModules = {},
    onToggleOverride = () => {},
    onRestoreInherit = () => {},
    onCommitLog = () => {},
    onCommitExperimental = () => {},
    onCommitTopModule = () => {},
  } = $props();

  let logOverridden = $derived(!!overriddenModules?.log);
  let logReadOnly = $derived(isDerived && !logOverridden);
  let experimentalOverridden = $derived(!!overriddenModules?.experimental);
  let experimentalReadOnly = $derived(isDerived && !experimentalOverridden);

  let logOtherOverride = $state(null);
  let logOtherError = $state('');
  let logOtherOpen = $state(false);
  let clashOtherOverride = $state(null);
  let clashOtherError = $state('');
  let clashOtherOpen = $state(false);
  let cacheOtherOverride = $state(null);
  let cacheOtherError = $state('');
  let cacheOtherOpen = $state(false);
  let outputOverride = $state(null);
  let controllerOverride = $state(null);
  let secretOverride = $state(null);
  let uiOverride = $state(null);
  let downloadOverride = $state(null);
  let downloadDetourOverride = $state(null);
  let allowOriginOverride = $state(null);
  let cachePathOverride = $state(null);
  let cacheIdOverride = $state(null);

  let advancedOpen = $state({
    v2ray_api: false,
    debug: false,
    ntp: false,
    certificate: false,
    services: false,
  });
  let advancedOverrides = $state({});
  let advancedErrors = $state({});

  let seenLogOther = '';
  let seenClashOther = '';
  let seenCacheOther = '';

  $effect(() => {
    log;
    experimental;
    ntp;
    certificate;
    services;
    advancedOverrides = {};
    advancedErrors = {};
    logOtherOverride = null;
    logOtherError = '';
    clashOtherOverride = null;
    clashOtherError = '';
    cacheOtherOverride = null;
    cacheOtherError = '';
  });

  function commitAdvancedSection(kind) {
    const raw =
      advancedOverrides[kind] ??
      (kind === 'v2ray_api' || kind === 'debug'
        ? sectionJsonText(experimental?.[kind], '{}')
        : kind === 'ntp'
          ? sectionJsonText(ntp, '{}')
          : kind === 'certificate'
            ? sectionJsonText(certificate, '{}')
            : sectionJsonText(services, '[]'));
    try {
      if (kind === 'v2ray_api' || kind === 'debug') {
        const next = withExperimentalSection(experimental, kind, raw);
        advancedErrors = { ...advancedErrors, [kind]: '' };
        advancedOverrides = { ...advancedOverrides, [kind]: null };
        commitExperimental(next);
      } else {
        const next = parseTopLevelModuleJson(kind, raw);
        advancedErrors = { ...advancedErrors, [kind]: '' };
        advancedOverrides = { ...advancedOverrides, [kind]: null };
        onCommitTopModule(kind, next);
      }
    } catch (err) {
      advancedErrors = {
        ...advancedErrors,
        [kind]: err instanceof Error ? err.message : 'JSON 不合法',
      };
    }
  }

  let clash = $derived(
    experimental?.clash_api &&
      typeof experimental.clash_api === 'object' &&
      !Array.isArray(experimental.clash_api)
      ? experimental.clash_api
      : null,
  );
  let levels = $derived(logLevelOptions(typeof log?.level === 'string' ? log.level : ''));
  let modes = $derived(
    clashModeOptions(typeof clash?.default_mode === 'string' ? clash.default_mode : ''),
  );

  function sameJson(left, right) {
    return JSON.stringify(left ?? null) === JSON.stringify(right ?? null);
  }

  function commitLog(next) {
    if (sameJson(log, next)) return;
    onCommitLog(next);
  }

  function commitExperimental(next) {
    if (sameJson(experimental, next)) return;
    onCommitExperimental(next);
  }

  function commitText(current, override, clear, apply) {
    const text = override ?? current;
    clear();
    if (String(text).trim() === String(current).trim()) return;
    apply(text);
  }

  function commitOther(kind) {
    const spec = {
      log: {
        text: () => logOtherOverride ?? logOtherText(log),
        canonical: () => logOtherText(log),
        apply: (text) => withLogOther(log, text),
        current: () => log,
        commit: commitLog,
        clear: () => {
          logOtherOverride = null;
        },
        fail: (message) => {
          logOtherError = message;
        },
        ok: () => {
          logOtherError = '';
        },
      },
      clash: {
        text: () => clashOtherOverride ?? clashOtherText(experimental),
        canonical: () => clashOtherText(experimental),
        apply: (text) => withClashOther(experimental, text),
        current: () => experimental,
        commit: commitExperimental,
        clear: () => {
          clashOtherOverride = null;
        },
        fail: (message) => {
          clashOtherError = message;
        },
        ok: () => {
          clashOtherError = '';
        },
      },
      cache: {
        text: () => cacheOtherOverride ?? cacheOtherText(experimental),
        canonical: () => cacheOtherText(experimental),
        apply: (text) => withCacheOther(experimental, text),
        current: () => experimental,
        commit: commitExperimental,
        clear: () => {
          cacheOtherOverride = null;
        },
        fail: (message) => {
          cacheOtherError = message;
        },
        ok: () => {
          cacheOtherError = '';
        },
      },
    }[kind];
    const text = spec.text();
    if (text.trim() === spec.canonical().trim()) {
      spec.clear();
      spec.ok();
      return;
    }
    try {
      const next = spec.apply(text);
      spec.ok();
      spec.clear();
      if (!sameJson(spec.current(), next)) spec.commit(next);
    } catch (err) {
      spec.fail(err instanceof Error ? err.message : '其他字段 JSON 不合法');
    }
  }

  $effect(() => {
    const text = logOtherText(log);
    if (text === seenLogOther) return;
    seenLogOther = text;
    if (text.trim() !== '{}') logOtherOpen = true;
  });

  $effect(() => {
    const text = clashOtherText(experimental);
    if (text === seenClashOther) return;
    seenClashOther = text;
    if (text.trim() !== '{}') clashOtherOpen = true;
  });

  $effect(() => {
    const text = cacheOtherText(experimental);
    if (text === seenCacheOther) return;
    seenCacheOther = text;
    if (text.trim() !== '{}') cacheOtherOpen = true;
  });
</script>

<div class="space-y-4">
  <section class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5 flex-wrap">
        <ScrollText size={15} class="text-slate-500" aria-hidden="true" />
        <span>日志</span>
        <ModuleOverrideControl part="badge" {isDerived} overridden={logOverridden} />
      </h3>
      <ModuleOverrideControl
        part="button"
        {isDerived}
        overridden={logOverridden}
        moduleKey="log"
        {onToggleOverride}
        {onRestoreInherit}
      />
    </div>
    <fieldset disabled={logReadOnly} class="contents">
      <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <label class="block space-y-1">
          <span class="text-xs text-slate-500">日志级别</span>
          <select
            name="logLevel"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            value={typeof log?.level === 'string' ? log.level : ''}
            onchange={(event) => commitLog(withLogLevel(log, event.currentTarget.value))}
          >
            <option value="">（未设置）</option>
            {#each levels as option}
              <option value={option.value}
                >{option.known ? option.value : `${option.value}（未识别）`}</option
              >
            {/each}
          </select>
        </label>
        <label class="block space-y-1">
          <span class="text-xs text-slate-500">日志文件</span>
          <input
            type="text"
            name="logOutput"
            autocomplete="off"
            spellcheck="false"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            value={outputOverride ?? (typeof log?.output === 'string' ? log.output : '')}
            oninput={(event) => {
              outputOverride = event.currentTarget.value;
            }}
            onblur={() =>
              commitText(
                typeof log?.output === 'string' ? log.output : '',
                outputOverride,
                () => {
                  outputOverride = null;
                },
                (value) => commitLog(withLogOutput(log, value)),
              )}
          />
        </label>
      </div>
      <div class="flex flex-wrap items-center gap-5">
        <label class="flex items-center gap-2 text-xs text-slate-700 cursor-pointer select-none">
          <input
            type="checkbox"
            name="logTimestamp"
            class="rounded border-slate-300 bg-white text-slate-700 focus:ring-0 focus:ring-offset-0 cursor-pointer"
            checked={log?.timestamp === true}
            onchange={(event) => commitLog(withLogTimestamp(log, event.currentTarget.checked))}
          />
          <span>时间戳</span>
        </label>
        <label class="flex items-center gap-2 text-xs text-slate-700 cursor-pointer select-none">
          <input
            type="checkbox"
            name="logDisabled"
            class="rounded border-slate-300 bg-white text-slate-700 focus:ring-0 focus:ring-offset-0 cursor-pointer"
            checked={log?.disabled === true}
            onchange={(event) => commitLog(withLogDisabled(log, event.currentTarget.checked))}
          />
          <span>禁用日志 (disabled)</span>
        </label>
      </div>
    </fieldset>
    <div class="space-y-2">
      <button
        type="button"
        class="btn btn-secondary text-xs px-2.5 py-1"
        aria-expanded={logOtherOpen}
        onclick={() => {
          logOtherOpen = !logOtherOpen;
        }}
      >
        其他字段
      </button>
      {#if logOtherOpen}
        <textarea
          name="logOther"
          aria-label="日志其他字段 JSON"
          spellcheck="false"
          disabled={logReadOnly}
          readonly={logReadOnly}
          class="field w-full h-28 px-3 py-2 text-xs font-mono"
          value={logOtherOverride ?? logOtherText(log)}
          oninput={(event) => {
            logOtherOverride = event.currentTarget.value;
            logOtherError = '';
          }}
          onblur={() => {
            if (!logReadOnly) commitOther('log');
          }}
        ></textarea>
        {#if logOtherError}
          <p aria-live="polite" class="text-[11px] text-rose-700">{logOtherError}</p>
        {/if}
      {/if}
    </div>
  </section>

  <section class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5 flex-wrap">
        <Radio size={15} class="text-slate-500" aria-hidden="true" />
        <span>Clash API</span>
        <ModuleOverrideControl
          part="badge"
          {isDerived}
          overridden={experimentalOverridden}
          qualifier="experimental"
        />
      </h3>
      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <ModuleOverrideControl
          part="button"
          {isDerived}
          overridden={experimentalOverridden}
          moduleKey="experimental"
          {onToggleOverride}
          {onRestoreInherit}
        />
        {#if clash}
          <button
            type="button"
            disabled={experimentalReadOnly}
            onclick={() => commitExperimental(disableClashApi(experimental))}
            class="btn btn-secondary"
          >
            停用
          </button>
        {:else}
          <button
            type="button"
            disabled={experimentalReadOnly}
            onclick={() => commitExperimental(enableClashApi(experimental))}
            class="btn btn-secondary"
          >
            启用
          </button>
        {/if}
      </div>
    </div>
    {#if !clash}
      <p class="text-xs text-slate-500">未启用</p>
    {:else}
      <fieldset disabled={experimentalReadOnly} class="contents">
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">控制器监听地址</span>
            <input
              type="text"
              name="clashExternalController"
              autocomplete="off"
              spellcheck="false"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={controllerOverride ??
                (typeof clash.external_controller === 'string' ? clash.external_controller : '')}
              oninput={(event) => {
                controllerOverride = event.currentTarget.value;
              }}
              onblur={() =>
                commitText(
                  typeof clash.external_controller === 'string' ? clash.external_controller : '',
                  controllerOverride,
                  () => {
                    controllerOverride = null;
                  },
                  (value) =>
                    commitExperimental(withClashField(experimental, 'external_controller', value)),
                )}
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">密钥</span>
            <input
              type="password"
              name="clashSecret"
              autocomplete="off"
              spellcheck="false"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={secretOverride ?? (typeof clash.secret === 'string' ? clash.secret : '')}
              oninput={(event) => {
                secretOverride = event.currentTarget.value;
              }}
              onblur={() =>
                commitText(
                  typeof clash.secret === 'string' ? clash.secret : '',
                  secretOverride,
                  () => {
                    secretOverride = null;
                  },
                  (value) => commitExperimental(withClashField(experimental, 'secret', value)),
                )}
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">默认模式</span>
            <select
              name="clashDefaultMode"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={clash.default_mode || ''}
              onchange={(event) =>
                commitExperimental(
                  withClashField(experimental, 'default_mode', event.currentTarget.value),
                )}
            >
              <option value="">（未设置）</option>
              {#each modes as option}
                <option value={option.value}
                  >{option.known ? option.label : `${option.value}（未识别）`}</option
                >
              {/each}
            </select>
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">外部面板</span>
            <input
              type="text"
              name="clashExternalUi"
              autocomplete="off"
              spellcheck="false"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={uiOverride ?? (typeof clash.external_ui === 'string' ? clash.external_ui : '')}
              oninput={(event) => {
                uiOverride = event.currentTarget.value;
              }}
              onblur={() =>
                commitText(
                  typeof clash.external_ui === 'string' ? clash.external_ui : '',
                  uiOverride,
                  () => {
                    uiOverride = null;
                  },
                  (value) => commitExperimental(withClashField(experimental, 'external_ui', value)),
                )}
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">面板下载地址</span>
            <input
              type="url"
              name="clashExternalUiDownloadUrl"
              autocomplete="off"
              spellcheck="false"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={downloadOverride ??
                (typeof clash.external_ui_download_url === 'string'
                  ? clash.external_ui_download_url
                  : '')}
              oninput={(event) => {
                downloadOverride = event.currentTarget.value;
              }}
              onblur={() =>
                commitText(
                  typeof clash.external_ui_download_url === 'string'
                    ? clash.external_ui_download_url
                    : '',
                  downloadOverride,
                  () => {
                    downloadOverride = null;
                  },
                  (value) =>
                    commitExperimental(
                      withClashField(experimental, 'external_ui_download_url', value),
                    ),
                )}
            />
          </label>
          <label class="block space-y-1">
            <span class="text-xs text-slate-500">下载 Detour (external_ui_download_detour)</span>
            <input
              type="text"
              name="clashExternalUiDownloadDetour"
              autocomplete="off"
              spellcheck="false"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={downloadDetourOverride ??
                (typeof clash.external_ui_download_detour === 'string'
                  ? clash.external_ui_download_detour
                  : '')}
              oninput={(event) => {
                downloadDetourOverride = event.currentTarget.value;
              }}
              onblur={() =>
                commitText(
                  typeof clash.external_ui_download_detour === 'string'
                    ? clash.external_ui_download_detour
                    : '',
                  downloadDetourOverride,
                  () => {
                    downloadDetourOverride = null;
                  },
                  (value) =>
                    commitExperimental(
                      withClashField(experimental, 'external_ui_download_detour', value),
                    ),
                )}
            />
          </label>
          <label class="block space-y-1 sm:col-span-2">
            <span class="text-xs text-slate-500"
              >CORS 允许来源 (access_control_allow_origin，逗号/空格分隔)</span
            >
            <input
              type="text"
              name="clashAllowOrigin"
              autocomplete="off"
              spellcheck="false"
              placeholder="如 * 或 http://127.0.0.1:9090…"
              class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
              value={allowOriginOverride ??
                (Array.isArray(clash.access_control_allow_origin)
                  ? clash.access_control_allow_origin.join(', ')
                  : '')}
              oninput={(event) => {
                allowOriginOverride = event.currentTarget.value;
              }}
              onblur={() => {
                const raw = allowOriginOverride;
                allowOriginOverride = null;
                if (raw == null) return;
                commitExperimental(
                  withClashField(experimental, 'access_control_allow_origin', raw),
                );
              }}
            />
          </label>
          <label
            class="flex items-center gap-2 text-xs text-slate-700 cursor-pointer sm:col-span-2"
          >
            <input
              type="checkbox"
              name="clashAllowPrivateNetwork"
              class="rounded border-slate-300 bg-white"
              checked={clash.access_control_allow_private_network === true}
              onchange={(event) =>
                commitExperimental(
                  withClashField(
                    experimental,
                    'access_control_allow_private_network',
                    event.currentTarget.checked,
                  ),
                )}
            />
            <span>允许私有网络访问 (access_control_allow_private_network)</span>
          </label>
        </div>
      </fieldset>
      <div class="space-y-2">
        <button
          type="button"
          class="btn btn-secondary text-xs px-2.5 py-1"
          aria-expanded={clashOtherOpen}
          onclick={() => {
            clashOtherOpen = !clashOtherOpen;
          }}
        >
          其他字段
        </button>
        {#if clashOtherOpen}
          <textarea
            name="clashOther"
            aria-label="Clash API 其他字段 JSON"
            spellcheck="false"
            disabled={experimentalReadOnly}
            readonly={experimentalReadOnly}
            class="field w-full h-28 px-3 py-2 text-xs font-mono"
            value={clashOtherOverride ?? clashOtherText(experimental)}
            oninput={(event) => {
              clashOtherOverride = event.currentTarget.value;
              clashOtherError = '';
            }}
            onblur={() => {
              if (!experimentalReadOnly) commitOther('clash');
            }}
          ></textarea>
          {#if clashOtherError}
            <p aria-live="polite" class="text-[11px] text-rose-700">{clashOtherError}</p>
          {/if}
        {/if}
      </div>
    {/if}
  </section>

  <section class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5 flex-wrap">
        <span>缓存文件</span>
        <ModuleOverrideControl
          part="badge"
          {isDerived}
          overridden={experimentalOverridden}
          qualifier="experimental"
        />
      </h3>
      <ModuleOverrideControl
        part="button"
        {isDerived}
        overridden={experimentalOverridden}
        moduleKey="experimental"
        {onToggleOverride}
        {onRestoreInherit}
      />
    </div>
    <fieldset disabled={experimentalReadOnly} class="contents">
      <div class="flex flex-wrap items-center gap-5">
        <label class="flex items-center gap-2 text-xs text-slate-700 cursor-pointer select-none">
          <input
            type="checkbox"
            name="cacheFileEnabled"
            class="rounded border-slate-300 bg-white text-slate-700 focus:ring-0 focus:ring-offset-0 cursor-pointer"
            checked={experimental?.cache_file?.enabled === true}
            onchange={(event) =>
              commitExperimental(withCacheEnabled(experimental, event.currentTarget.checked))}
          />
          <span>启用</span>
        </label>
        <label class="flex items-center gap-2 text-xs text-slate-700 cursor-pointer select-none">
          <input
            type="checkbox"
            name="cacheStoreFakeip"
            class="rounded border-slate-300 bg-white"
            checked={experimental?.cache_file?.store_fakeip === true}
            onchange={(event) =>
              commitExperimental(
                withCacheField(experimental, 'store_fakeip', event.currentTarget.checked),
              )}
          />
          <span>持久化 FakeIP (store_fakeip)</span>
        </label>
        <label class="flex items-center gap-2 text-xs text-slate-700 cursor-pointer select-none">
          <input
            type="checkbox"
            name="cacheStoreDns"
            class="rounded border-slate-300 bg-white"
            checked={experimental?.cache_file?.store_dns === true}
            onchange={(event) =>
              commitExperimental(
                withCacheField(experimental, 'store_dns', event.currentTarget.checked),
              )}
          />
          <span>持久化 DNS 缓存 (store_dns)</span>
        </label>
      </div>
      <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <label class="block space-y-1">
          <span class="text-xs text-slate-500">缓存文件路径 (path)</span>
          <input
            type="text"
            name="cachePath"
            autocomplete="off"
            spellcheck="false"
            placeholder="cache.db…"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            value={cachePathOverride ??
              (typeof experimental?.cache_file?.path === 'string'
                ? experimental.cache_file.path
                : '')}
            oninput={(e) => {
              cachePathOverride = e.currentTarget.value;
            }}
            onblur={() =>
              commitText(
                typeof experimental?.cache_file?.path === 'string'
                  ? experimental.cache_file.path
                  : '',
                cachePathOverride,
                () => {
                  cachePathOverride = null;
                },
                (v) => commitExperimental(withCacheField(experimental, 'path', v)),
              )}
          />
        </label>
        <label class="block space-y-1">
          <span class="text-xs text-slate-500">缓存实例 ID (cache_id)</span>
          <input
            type="text"
            name="cacheId"
            autocomplete="off"
            spellcheck="false"
            placeholder="可选…"
            class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
            value={cacheIdOverride ??
              (typeof experimental?.cache_file?.cache_id === 'string'
                ? experimental.cache_file.cache_id
                : '')}
            oninput={(e) => {
              cacheIdOverride = e.currentTarget.value;
            }}
            onblur={() =>
              commitText(
                typeof experimental?.cache_file?.cache_id === 'string'
                  ? experimental.cache_file.cache_id
                  : '',
                cacheIdOverride,
                () => {
                  cacheIdOverride = null;
                },
                (v) => commitExperimental(withCacheField(experimental, 'cache_id', v)),
              )}
          />
        </label>
      </div>
    </fieldset>
    <div class="space-y-2">
      <button
        type="button"
        class="btn btn-secondary text-xs px-2.5 py-1"
        aria-expanded={cacheOtherOpen}
        onclick={() => {
          cacheOtherOpen = !cacheOtherOpen;
        }}
      >
        其他字段
      </button>
      {#if cacheOtherOpen}
        <textarea
          name="cacheOther"
          aria-label="缓存文件其他字段 JSON"
          spellcheck="false"
          disabled={experimentalReadOnly}
          readonly={experimentalReadOnly}
          class="field w-full h-28 px-3 py-2 text-xs font-mono"
          value={cacheOtherOverride ?? cacheOtherText(experimental)}
          oninput={(event) => {
            cacheOtherOverride = event.currentTarget.value;
            cacheOtherError = '';
          }}
          onblur={() => {
            if (!experimentalReadOnly) commitOther('cache');
          }}
        ></textarea>
        {#if cacheOtherError}
          <p aria-live="polite" class="text-[11px] text-rose-700">{cacheOtherError}</p>
        {/if}
      {/if}
    </div>
  </section>

  <!-- 高级实验分区与 1.14 顶层扩展模块 (JSON 兜底卡) -->
  <section class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
    <div>
      <h3 class="text-sm font-semibold text-slate-800">高级实验与顶层扩展模块 (JSON)</h3>
      <p class="text-xs text-slate-500 mt-0.5">
        用于按需配置 <code>experimental.v2ray_api</code>、<code>experimental.debug</code> 及顶层
        <code>ntp</code>、<code>certificate</code>、<code>services</code> 模块。
      </p>
    </div>

    <div class="space-y-2.5">
      {#each [{ key: 'v2ray_api', overrideKey: 'experimental', label: 'experimental.v2ray_api', empty: '{}', value: experimental?.v2ray_api }, { key: 'debug', overrideKey: 'experimental', label: 'experimental.debug', empty: '{}', value: experimental?.debug }, { key: 'ntp', overrideKey: 'ntp', label: 'ntp (时间同步)', empty: '{}', value: ntp }, { key: 'certificate', overrideKey: 'certificate', label: 'certificate (自定义证书)', empty: '{}', value: certificate }, { key: 'services', overrideKey: 'services', label: 'services (内置服务数组)', empty: '[]', value: services }] as mod}
        {@const isOpen = advancedOpen[mod.key]}
        {@const isModOverridden = !!overriddenModules?.[mod.overrideKey]}
        {@const isModReadOnly = isDerived && !isModOverridden}
        {@const hasData =
          mod.value != null &&
          (Array.isArray(mod.value) ? mod.value.length > 0 : Object.keys(mod.value).length > 0)}
        <div class="rounded border border-slate-200 bg-slate-50 p-2.5 space-y-2">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex flex-wrap items-center gap-2 text-xs">
              <span class="font-mono font-semibold text-slate-800">{mod.label}</span>
              <ModuleOverrideControl
                part="badge"
                {isDerived}
                overridden={isModOverridden}
                qualifier={mod.overrideKey === 'experimental' && mod.key !== 'experimental'
                  ? 'experimental'
                  : ''}
              />
              {#if hasData}
                <span
                  class="px-1.5 py-0.5 rounded bg-emerald-50 border border-emerald-200 text-emerald-700 text-[10px]"
                  >已配置</span
                >
              {/if}
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <ModuleOverrideControl
                part="button"
                {isDerived}
                overridden={isModOverridden}
                moduleKey={mod.overrideKey}
                compact
                {onToggleOverride}
                {onRestoreInherit}
              />
              <button
                type="button"
                class="btn btn-secondary text-xs px-2.5 py-1"
                aria-expanded={isOpen}
                onclick={() => {
                  advancedOpen = { ...advancedOpen, [mod.key]: !isOpen };
                }}
              >
                {isOpen ? '收起' : '展开编辑'}
              </button>
            </div>
          </div>
          {#if isOpen}
            <textarea
              name="advanced-{mod.key}"
              aria-label="{mod.label} JSON"
              spellcheck="false"
              disabled={isModReadOnly}
              readonly={isModReadOnly}
              class="field w-full h-32 px-3 py-2 text-xs font-mono"
              value={advancedOverrides[mod.key] ?? sectionJsonText(mod.value, mod.empty)}
              oninput={(e) => {
                advancedOverrides = { ...advancedOverrides, [mod.key]: e.currentTarget.value };
                advancedErrors = { ...advancedErrors, [mod.key]: '' };
              }}
              onblur={() => {
                if (!isModReadOnly) commitAdvancedSection(mod.key);
              }}
            ></textarea>
            {#if advancedErrors[mod.key]}
              <p aria-live="polite" class="text-[11px] text-rose-700">{advancedErrors[mod.key]}</p>
            {/if}
          {/if}
        </div>
      {/each}
    </div>
  </section>
</div>
