<script>
  import ActionMenu from './ActionMenu.svelte';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import Radio from 'lucide-svelte/icons/radio';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { createStableKeyResolver } from '../data/listUtils.js';
  import { describeDnsServerDisplay, missingTag, resolverIssue } from '../data/dns.js';

  let {
    servers = [],
    namedServerTags = [],
    duplicatedTags = new Set(),
    outboundTags = [],
    onCreate = () => {},
    onEdit = () => {},
    onRemove = () => {},
  } = $props();

  const getServerKey = createStableKeyResolver('dns_server');
</script>

<div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
  <div class="flex items-center justify-between border-b border-slate-200 pb-3 gap-3">
    <div>
      <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5">
        <Radio size={15} class="text-slate-500" aria-hidden="true" />
        <span>上游 DNS 服务器</span>
      </h3>
      <span class="text-xs text-slate-500">配置协议、上游地址、出站 detour 和域名解析</span>
    </div>
    <button type="button" onclick={() => onCreate()} class="btn btn-secondary shrink-0">
      <Plus size={13} aria-hidden="true" />
      <span>添加 DNS 服务器</span>
    </button>
  </div>

  <div class="border border-slate-200 rounded-lg overflow-hidden bg-slate-50">
    <div
      class="hidden md:flex items-center gap-3 px-3 py-2 bg-slate-50 border-b border-slate-200 text-[11px] text-slate-500"
    >
      <span class="w-36 shrink-0">标签</span>
      <span class="w-28 shrink-0">协议</span>
      <span class="flex-1 min-w-0">地址</span>
      <span class="w-36 shrink-0">Detour</span>
      <span class="w-40 shrink-0">域名解析</span>
      <span class="w-10 shrink-0 text-right">操作</span>
    </div>
    {#if servers.length === 0}
      <div class="py-8 text-center text-xs text-slate-500">还没有 DNS 服务器</div>
    {/if}
    <div class="divide-y divide-slate-200">
      {#each servers as server, index (getServerKey(server, index))}
        {@const resolverState = resolverIssue(server, namedServerTags)}
        {@const detourMissing = missingTag(server?.detour, outboundTags)}
        {@const display = describeDnsServerDisplay(server)}
        {@const invalidServerField = display.invalidServerField}
        {@const displayAddress = display.displayAddress}
        {@const domainResolverLabel = display.domainResolverLabel}
        <div
          class="group flex items-center gap-3 px-3 py-2.5 bg-white hover:bg-slate-50 transition-colors"
        >
          <button
            type="button"
            aria-label="编辑此 DNS 服务器"
            class="flex-1 min-w-0 grid grid-cols-2 md:flex md:items-center gap-x-3 gap-y-1 text-left cursor-pointer bg-transparent border-0 p-0"
            onclick={() => onEdit(index)}
          >
            <span class="w-full md:w-36 md:shrink-0 min-w-0">
              <span
                class="block truncate font-mono text-xs font-semibold text-slate-900 group-hover:text-brand-600 transition-colors"
                >{server?.tag || '未命名'}</span
              >
              {#if server?.tag && duplicatedTags.has(server.tag)}
                <span class="text-[10px] text-amber-700">标签重复</span>
              {/if}
            </span>
            <span class="font-mono text-[11px] text-slate-700 md:w-28 md:shrink-0"
              >{server?.type || 'https'}</span
            >
            <span class="col-span-2 md:col-span-1 md:flex-1 min-w-0">
              <span class="block truncate font-mono text-xs text-slate-700">{displayAddress}</span>
              {#if invalidServerField}
                <span class="text-[10px] text-amber-700">
                  不支持 server 字段（编辑保存后可清理）
                </span>
              {/if}
            </span>
            <span class="min-w-0 md:w-36 md:shrink-0">
              <span class="block truncate font-mono text-xs text-slate-700"
                >{server?.detour || '无'}</span
              >
              {#if detourMissing}
                <span class="text-[10px] text-amber-700">未定义</span>
              {/if}
            </span>
            <span class="min-w-0 md:w-40 md:shrink-0">
              <span class="block truncate font-mono text-xs text-slate-700"
                >{domainResolverLabel || '无'}</span
              >
              {#if resolverState === 'self'}
                <span class="text-[10px] text-amber-700">指向自身</span>
              {:else if resolverState === 'missing'}
                <span class="text-[10px] text-amber-700">未定义</span>
              {/if}
            </span>
          </button>
          <div class="w-10 flex items-center justify-end shrink-0">
            <ActionMenu
              ariaLabel="操作 DNS 服务器 {server?.tag || index + 1}"
              items={[
                {
                  label: '编辑',
                  icon: Pencil,
                  onclick: () => onEdit(index),
                },
                {
                  label: '删除服务器',
                  icon: Trash2,
                  danger: true,
                  dividerBefore: true,
                  onclick: () => onRemove(index),
                },
              ]}
            />
          </div>
        </div>
      {/each}
    </div>
  </div>
</div>
