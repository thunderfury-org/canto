<script>
  import ModuleOverrideControl from './ModuleOverrideControl.svelte';
  import { DNS_FLAGS } from '../data/dns.js';

  let {
    isDerived = false,
    effectiveDns = null,
    strategies = [],
    cacheCapacityError = '',
    overriddenMap = {},
    onBeginScalar = () => {},
    onClearScalar = () => {},
    onCommitScalar = () => {},
  } = $props();
</script>

<div
  class="bg-slate-50 border border-slate-200 rounded-lg px-3.5 py-2.5 flex flex-wrap items-center gap-x-5 gap-y-2.5 text-xs"
>
  <div class="flex flex-wrap items-center gap-2">
    <label class="flex items-center gap-2 text-slate-500">
      <span class="text-slate-500">解析策略</span>
      <select
        name="dnsStrategy"
        disabled={isDerived && !overriddenMap.strategy}
        class="bg-white border border-slate-200 rounded px-2 py-0.5 text-xs font-mono text-slate-800 cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed"
        value={effectiveDns?.strategy || ''}
        onchange={(event) => onCommitScalar('strategy', event.currentTarget.value)}
      >
        <option value="">(未设置)</option>
        {#each strategies as option}
          <option value={option.value}
            >{option.known ? option.label : `${option.label}（未识别）`}</option
          >
        {/each}
      </select>
    </label>
    <ModuleOverrideControl
      part="both"
      scalar
      {isDerived}
      overridden={Boolean(overriddenMap.strategy)}
      moduleKey="strategy"
      onToggleOverride={onBeginScalar}
      onRestoreInherit={onClearScalar}
    />
  </div>

  {#each DNS_FLAGS as flag}
    {@const flagOverridden = Boolean(overriddenMap[flag.key])}
    <div class="flex flex-wrap items-center gap-2">
      <label class="flex items-center gap-2 text-slate-700 cursor-pointer select-none">
        <input
          type="checkbox"
          name="dnsFlag-{flag.key}"
          disabled={isDerived && !flagOverridden}
          class="rounded border-slate-300 bg-white text-slate-700 focus:ring-0 focus:ring-offset-0 cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed"
          checked={effectiveDns?.[flag.key] === true}
          onchange={(event) => onCommitScalar(flag.key, event.currentTarget.checked)}
        />
        <span>{flag.label}</span>
      </label>
      <ModuleOverrideControl
        part="both"
        scalar
        {isDerived}
        overridden={flagOverridden}
        moduleKey={flag.key}
        onToggleOverride={onBeginScalar}
        onRestoreInherit={onClearScalar}
      />
    </div>
  {/each}

  <div class="flex flex-wrap items-center gap-2">
    <label class="flex items-center gap-1.5 text-slate-500">
      <span class="text-slate-500">全局 client_subnet</span>
      <input
        type="text"
        name="dnsGlobalClientSubnet"
        disabled={isDerived && !overriddenMap.client_subnet}
        autocomplete="off"
        spellcheck="false"
        placeholder="可选 IP/CIDR…"
        value={effectiveDns?.client_subnet || ''}
        onchange={(event) => onCommitScalar('client_subnet', event.currentTarget.value)}
        class="field w-32 px-2 py-0.5 text-xs font-mono disabled:opacity-60 disabled:cursor-not-allowed"
      />
    </label>
    <ModuleOverrideControl
      part="both"
      scalar
      {isDerived}
      overridden={Boolean(overriddenMap.client_subnet)}
      moduleKey="client_subnet"
      onToggleOverride={onBeginScalar}
      onRestoreInherit={onClearScalar}
    />
  </div>

  <div class="flex flex-col gap-0.5">
    <div class="flex flex-wrap items-center gap-2">
      <label class="flex items-center gap-1.5 text-slate-500">
        <span class="text-slate-500">cache_capacity</span>
        <input
          type="number"
          name="dnsCacheCapacity"
          disabled={isDerived && !overriddenMap.cache_capacity}
          inputmode="numeric"
          placeholder="默认…"
          value={effectiveDns?.cache_capacity ?? ''}
          onchange={(event) => onCommitScalar('cache_capacity', event.currentTarget.value)}
          class="field w-24 px-2 py-0.5 text-xs font-mono disabled:opacity-60 disabled:cursor-not-allowed {cacheCapacityError
            ? 'border-rose-600'
            : ''}"
        />
      </label>
      <ModuleOverrideControl
        part="both"
        scalar
        {isDerived}
        overridden={Boolean(overriddenMap.cache_capacity)}
        moduleKey="cache_capacity"
        onToggleOverride={onBeginScalar}
        onRestoreInherit={onClearScalar}
      />
    </div>
    {#if cacheCapacityError}
      <span aria-live="polite" class="text-[10px] text-rose-700">{cacheCapacityError}</span>
    {/if}
  </div>
</div>
