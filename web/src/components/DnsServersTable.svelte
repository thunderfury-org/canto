<script>
  import ActionMenu from './ActionMenu.svelte';
  import StaleSuppressionsBanner from './StaleSuppressionsBanner.svelte';
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import GitBranchPlus from 'lucide-svelte/icons/git-branch-plus';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Plus from 'lucide-svelte/icons/plus';
  import Radio from 'lucide-svelte/icons/radio';
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Undo2 from 'lucide-svelte/icons/undo-2';
  import { createStableKeyResolver } from '../data/listUtils.js';
  import { describeDnsServerDisplay, missingTag, resolverIssue } from '../data/dns.js';

  let {
    isDerived = false,
    servers = [],
    rows = [],
    namedServerTags = [],
    duplicatedTags = new Set(),
    outboundTags = [],
    staleServerOverlays = { suppress: [], patch: [] },
    onCreate = () => {},
    onEdit = () => {},
    onRemove = () => {},
    onPatch = () => {},
    onClearPatch = () => {},
    onSuppress = () => {},
    onUnsuppress = () => {},
    onEditAdded = () => {},
    onRemoveAdded = () => {},
    onClearStaleServers = () => {},
  } = $props();

  const getServerKey = createStableKeyResolver('dns_server');

  let displayRows = $derived(
    isDerived
      ? rows
      : servers.map((server, index) => ({
          rowKey: getServerKey(server, index),
          zone: 'standalone',
          index,
          server,
          status: 'standalone',
          suppressed: false,
        })),
  );

  let staleBannerItems = $derived(
    isDerived
      ? [
          ...(staleServerOverlays?.suppress || []).map((tag) => `屏蔽：${tag}`),
          ...(staleServerOverlays?.patch || []).map((tag) => `局部覆写：${tag}`),
        ]
      : [],
  );
</script>

<div class="bg-white border border-slate-200 rounded-lg p-4 space-y-3">
  <div class="flex items-center justify-between border-b border-slate-200 pb-3 gap-3">
    <div>
      <h3 class="text-sm font-semibold text-slate-800 flex items-center gap-1.5">
        <Radio size={15} class="text-slate-500" aria-hidden="true" />
        <span>上游 DNS 服务器</span>
      </h3>
      <span class="text-xs text-slate-500">
        {isDerived
          ? '按 Tag 局部合并：支持对基础服务器「局部覆写」字段级改写、「屏蔽」，以及「+ 新增服务器」'
          : '配置协议、上游地址、出站 detour 和域名解析'}
      </span>
    </div>
    <button type="button" onclick={() => onCreate()} class="btn btn-secondary shrink-0">
      <Plus size={13} aria-hidden="true" />
      <span>{isDerived ? '新增服务器' : '添加 DNS 服务器'}</span>
    </button>
  </div>

  {#if isDerived}
    <StaleSuppressionsBanner
      items={staleBannerItems}
      titleText="失效服务器 Overlay：基础模板已移除以下 DNS 服务器 Tag"
      clearLabel="一键清理失效服务器 Overlay"
      onClear={onClearStaleServers}
    />
  {/if}

  <div class="border border-slate-200 rounded-lg overflow-hidden bg-slate-50">
    <div
      class="hidden md:flex items-center gap-3 px-3 py-2 bg-slate-50 border-b border-slate-200 text-[11px] text-slate-500"
    >
      <span class="{isDerived ? 'w-40' : 'w-36'} shrink-0"
        >{isDerived ? '标签 / 来源' : '标签'}</span
      >
      <span class="{isDerived ? 'w-24' : 'w-28'} shrink-0">协议</span>
      <span class="flex-1 min-w-0">地址</span>
      <span class="{isDerived ? 'w-32' : 'w-36'} shrink-0">Detour</span>
      <span class="{isDerived ? 'w-36' : 'w-40'} shrink-0">域名解析</span>
      <span class="{isDerived ? 'w-56' : 'w-10'} shrink-0 text-right">操作</span>
    </div>
    {#if displayRows.length === 0}
      <div class="py-8 text-center text-xs text-slate-500">
        {isDerived ? '还没有 DNS 服务器，可点击上方「+ 新增服务器」添加' : '还没有 DNS 服务器'}
      </div>
    {/if}
    <div class="divide-y divide-slate-200" role={isDerived ? 'list' : undefined}>
      {#each displayRows as row (row.rowKey)}
        {@const server = row.server}
        {@const tag = String(server?.tag || '').trim()}
        {@const isBaseRow = isDerived && row.zone === 'base'}
        {@const resolverState = row.suppressed ? '' : resolverIssue(server, namedServerTags)}
        {@const detourMissing = row.suppressed ? '' : missingTag(server?.detour, outboundTags)}
        {@const display = describeDnsServerDisplay(server)}
        {@const invalidServerField = display.invalidServerField}
        {@const displayAddress = display.displayAddress}
        {@const domainResolverLabel = display.domainResolverLabel}
        <div
          role={isDerived ? 'listitem' : undefined}
          data-dns-server-status={isDerived ? row.status : undefined}
          class="group flex {isDerived
            ? 'flex-col md:flex-row md:items-center gap-2 md:gap-3'
            : 'items-center gap-3'} px-3 py-2.5 transition-colors {isBaseRow
            ? row.suppressed
              ? 'bg-slate-50/80'
              : 'bg-slate-50/40'
            : 'bg-white hover:bg-slate-50'}"
        >
          <button
            type="button"
            disabled={row.suppressed}
            aria-label={isDerived
              ? isBaseRow
                ? `局部覆写 DNS 服务器 ${tag}`
                : `编辑新增 DNS 服务器 ${tag}`
              : '编辑此 DNS 服务器'}
            class="flex-1 min-w-0 grid grid-cols-2 md:flex md:items-center gap-x-3 gap-y-1 text-left bg-transparent border-0 p-0 {row.suppressed
              ? 'opacity-60 cursor-default'
              : 'cursor-pointer'}"
            onclick={() =>
              isDerived
                ? isBaseRow
                  ? onPatch(row)
                  : onEditAdded(row.addIndex)
                : onEdit(row.index)}
          >
            <span class="w-full {isDerived ? 'md:w-40 space-y-1' : 'md:w-36'} md:shrink-0 min-w-0">
              {#if isDerived}
                <span class="flex flex-wrap items-center gap-1">
                  <span
                    class="text-[10px] font-medium px-1.5 py-0.5 rounded border {isBaseRow
                      ? 'bg-slate-100 border-slate-200 text-slate-600'
                      : 'bg-brand-50 border-brand-200 text-brand-700'}"
                  >
                    {isBaseRow ? '继承' : '本端新增'}
                  </span>
                  {#if row.status === 'patched'}
                    <span
                      class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-brand-50 border-brand-200 text-brand-700"
                    >
                      局部覆写
                    </span>
                  {:else if row.status === 'suppressed'}
                    <span
                      class="text-[10px] font-medium px-1.5 py-0.5 rounded border bg-amber-50 border-amber-200 text-amber-700"
                    >
                      已屏蔽
                    </span>
                  {/if}
                </span>
              {/if}
              <span
                class="block truncate font-mono text-xs font-semibold text-slate-900 {row.suppressed
                  ? 'line-through'
                  : 'group-hover:text-brand-600 transition-colors'}"
              >
                {server?.tag || '未命名'}
              </span>
              {#if !row.suppressed && tag && duplicatedTags.has(tag)}
                <span class="text-[10px] text-amber-700">标签重复</span>
              {/if}
            </span>

            <span
              class="font-mono text-[11px] text-slate-700 {isDerived
                ? 'md:w-24'
                : 'md:w-28'} md:shrink-0"
            >
              {display.serverType}
            </span>

            <span class="col-span-2 md:col-span-1 md:flex-1 min-w-0">
              <span
                class="block truncate font-mono text-xs text-slate-700 {row.suppressed
                  ? 'line-through'
                  : ''}"
              >
                {displayAddress}
              </span>
              {#if !row.suppressed && invalidServerField}
                <span class="text-[10px] text-amber-700">
                  {isDerived
                    ? '不支持 server 字段（覆写或编辑后可清理）'
                    : '不支持 server 字段（编辑保存后可清理）'}
                </span>
              {/if}
            </span>

            <span class="min-w-0 {isDerived ? 'md:w-32' : 'md:w-36'} md:shrink-0">
              <span class="block truncate font-mono text-xs text-slate-700">
                {server?.detour || '无'}
              </span>
              {#if detourMissing}
                <span class="text-[10px] text-amber-700">未定义</span>
              {/if}
            </span>

            <span class="min-w-0 {isDerived ? 'md:w-36' : 'md:w-40'} md:shrink-0">
              <span class="block truncate font-mono text-xs text-slate-700">
                {domainResolverLabel || '无'}
              </span>
              {#if resolverState === 'self'}
                <span class="text-[10px] text-amber-700">指向自身</span>
              {:else if resolverState === 'missing'}
                <span class="text-[10px] text-amber-700">未定义</span>
              {/if}
            </span>
          </button>

          <div
            class="{isDerived
              ? 'md:w-56 flex items-center justify-end gap-1.5'
              : 'w-10 flex items-center justify-end'} shrink-0"
          >
            {#if !isDerived}
              <ActionMenu
                ariaLabel="操作 DNS 服务器 {server?.tag || row.index + 1}"
                items={[
                  {
                    label: '编辑',
                    icon: Pencil,
                    onclick: () => onEdit(row.index),
                  },
                  {
                    label: '删除服务器',
                    icon: Trash2,
                    danger: true,
                    dividerBefore: true,
                    onclick: () => onRemove(row.index),
                  },
                ]}
              />
            {:else if row.status === 'suppressed'}
              <button
                type="button"
                onclick={() => onUnsuppress(tag)}
                class="btn btn-secondary text-[11px] px-2 py-1"
              >
                <RotateCcw size={12} aria-hidden="true" />
                <span>取消屏蔽</span>
              </button>
            {:else if row.status === 'patched'}
              <button
                type="button"
                onclick={() => onPatch(row)}
                class="btn btn-secondary text-[11px] px-2 py-1"
              >
                <GitBranchPlus size={12} aria-hidden="true" />
                <span>局部覆写</span>
              </button>
              <button
                type="button"
                onclick={() => onClearPatch(tag)}
                class="btn btn-secondary text-[11px] px-2 py-1"
              >
                <Undo2 size={12} aria-hidden="true" />
                <span>恢复继承</span>
              </button>
              <button
                type="button"
                onclick={() => onSuppress(tag)}
                class="btn btn-secondary text-[11px] px-2 py-1"
              >
                <EyeOff size={12} aria-hidden="true" />
                <span>屏蔽</span>
              </button>
            {:else if row.status === 'inherited'}
              <button
                type="button"
                onclick={() => onPatch(row)}
                class="btn btn-secondary text-[11px] px-2 py-1"
              >
                <GitBranchPlus size={12} aria-hidden="true" />
                <span>局部覆写</span>
              </button>
              <button
                type="button"
                onclick={() => onSuppress(tag)}
                class="btn btn-secondary text-[11px] px-2 py-1"
              >
                <EyeOff size={12} aria-hidden="true" />
                <span>屏蔽</span>
              </button>
            {:else}
              <ActionMenu
                ariaLabel="操作新增 DNS 服务器 {tag || row.addIndex + 1}"
                items={[
                  {
                    label: '编辑',
                    icon: Pencil,
                    onclick: () => onEditAdded(row.addIndex),
                  },
                  {
                    label: '删除服务器',
                    icon: Trash2,
                    danger: true,
                    dividerBefore: true,
                    onclick: () => onRemoveAdded(row.addIndex),
                  },
                ]}
              />
            {/if}
          </div>
        </div>
      {/each}
    </div>
  </div>
</div>
