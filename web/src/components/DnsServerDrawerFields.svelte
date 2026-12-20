<script>
  import {
    ADDRESS_REQUIRED_SERVER_TYPES,
    resolverOptions,
    selectServerType,
    serverTypeOptions,
    tagOptions,
  } from '../data/dns.js';

  const TYPE_LABEL = {
    https: 'https (DoH)',
    h3: 'h3 (HTTP/3)',
    tls: 'tls (DoT)',
    quic: 'quic (DoQ)',
    tcp: 'tcp',
    udp: 'udp',
    local: 'local (本地)',
    hosts: 'hosts (静态表)',
    dhcp: 'dhcp',
    fakeip: 'fakeip',
    tailscale: 'tailscale',
    resolved: 'resolved',
  };

  let { draft = $bindable(), lockTag = false, outboundTags = [], namedServerTags = [] } = $props();

  function cloneData(value) {
    return $state.snapshot(value);
  }

  function typeLabel(type) {
    return TYPE_LABEL[type] || type || 'https';
  }
</script>

<label class="block space-y-1">
  <span class="text-xs text-slate-700">标签</span>
  <input
    type="text"
    name="dnsServerTag"
    disabled={lockTag}
    autocomplete="off"
    spellcheck="false"
    bind:value={draft.tag}
    class="field w-full px-2 py-1.5 text-xs font-mono text-slate-900 disabled:opacity-60 disabled:cursor-not-allowed"
  />
  {#if lockTag}
    <span class="block text-[11px] text-slate-500">
      局部覆写按 Tag 锚定基础服务器；如需更换 Tag 请屏蔽原服务器并新增
    </span>
  {/if}
</label>
<label class="block space-y-1">
  <span class="text-xs text-slate-700">协议</span>
  <select
    name="dnsServerType"
    value={draft.type}
    onchange={(event) => {
      draft = selectServerType(cloneData(draft), event.currentTarget.value);
    }}
    class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
  >
    {#each serverTypeOptions(draft.type) as option}
      <option value={option.value}
        >{option.known ? typeLabel(option.value) : `${option.value}（未识别）`}</option
      >
    {/each}
  </select>
</label>
{#if ADDRESS_REQUIRED_SERVER_TYPES.has(draft.type)}
  <div class="grid grid-cols-1 sm:grid-cols-3 gap-2.5">
    <label class="block space-y-1 sm:col-span-2">
      <span class="text-xs text-slate-700">服务器地址 (server)</span>
      <input
        type="text"
        name="dnsServerAddress"
        autocomplete="off"
        spellcheck="false"
        bind:value={draft.server}
        placeholder="如 1.1.1.1 或 dns.google…"
        class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
      />
    </label>
    <label class="block space-y-1">
      <span class="text-xs text-slate-700">端口 (可选)</span>
      <input
        type="text"
        name="dnsServerPort"
        inputmode="numeric"
        autocomplete="off"
        bind:value={draft.serverPort}
        placeholder="默认…"
        class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
      />
    </label>
  </div>
{/if}
{#if draft.type === 'https' || draft.type === 'h3'}
  <label class="block space-y-1">
    <span class="text-xs text-slate-700">DoH 路径 (path，可选)</span>
    <input
      type="text"
      name="dnsServerPath"
      autocomplete="off"
      spellcheck="false"
      bind:value={draft.path}
      placeholder="/dns-query…"
      class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
    />
  </label>
{:else if draft.type === 'dhcp'}
  <label class="block space-y-1">
    <span class="text-xs text-slate-700">网络接口 (interface，可选)</span>
    <input
      type="text"
      name="dnsServerInterface"
      autocomplete="off"
      spellcheck="false"
      bind:value={draft.interfaceName}
      placeholder="留空自动检测…"
      class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
    />
  </label>
{:else if draft.type === 'fakeip'}
  <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
    <label class="block space-y-1">
      <span class="text-xs text-slate-700">IPv4 网段 (inet4_range)</span>
      <input
        type="text"
        name="dnsServerInet4Range"
        autocomplete="off"
        spellcheck="false"
        bind:value={draft.inet4Range}
        placeholder="198.18.0.0/15…"
        class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
      />
    </label>
    <label class="block space-y-1">
      <span class="text-xs text-slate-700">IPv6 网段 (inet6_range)</span>
      <input
        type="text"
        name="dnsServerInet6Range"
        autocomplete="off"
        spellcheck="false"
        bind:value={draft.inet6Range}
        placeholder="fc00::/18…"
        class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
      />
    </label>
  </div>
{/if}
<label class="block space-y-1">
  <span class="text-xs text-slate-700">Detour</span>
  <select
    name="dnsServerDetour"
    bind:value={draft.detour}
    class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
  >
    <option value="">(无)</option>
    {#each tagOptions(outboundTags, draft.detour) as option}
      <option value={option.value}
        >{option.defined ? option.value : `${option.value}（未定义）`}</option
      >
    {/each}
  </select>
</label>
<label class="block space-y-1">
  <span class="text-xs text-slate-700">域名解析</span>
  <select
    name="dnsServerDomainResolver"
    bind:value={draft.domainResolver}
    class="field w-full px-2 py-1.5 text-xs font-mono text-slate-800"
  >
    <option value="">(无)</option>
    {#each resolverOptions(namedServerTags, draft.tag, draft.domainResolver) as option}
      <option value={option.value}>
        {option.self
          ? `${option.value}（指向自身）`
          : option.defined
            ? option.value
            : `${option.value}（未定义）`}
      </option>
    {/each}
  </select>
</label>
