<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import GatewayOverviewView from './GatewayOverviewView.svelte';
  import GatewayLogsView from './GatewayLogsView.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import Activity from 'lucide-svelte/icons/activity';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import ScrollText from 'lucide-svelte/icons/scroll-text';

  let showSubBar = $derived(gatewayStore.navMode === 'hybrid');
  let activeSection = $derived(gatewayStore.section || 'overview');

  const sections = [
    { key: 'overview', label: '概览', href: '#/gateway', icon: Activity },
    { key: 'config', label: '配置', href: '#/gateway/config', icon: SlidersHorizontal },
    { key: 'logs', label: '日志', href: '#/gateway/logs', icon: ScrollText },
  ];
</script>

<div class="space-y-5">
  {#if showSubBar}
    <nav
      aria-label="网关控制台子导航"
      class="inline-flex items-center gap-1 rounded-lg border border-slate-200 bg-white p-1 overflow-x-auto no-scrollbar max-w-full"
    >
      {#each sections as item (item.key)}
        {@const Icon = item.icon}
        <a
          href={item.href}
          onclick={(e) => {
            e.preventDefault();
            store.navigate('gateway', { gatewaySection: item.key });
          }}
          class="flex items-center gap-1.5 px-3 py-1.5 rounded-md text-xs font-medium whitespace-nowrap shrink-0 transition-colors {activeSection ===
          item.key
            ? 'bg-brand-50 text-brand-700 border border-brand-200'
            : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-slate-50'}"
        >
          <Icon size={13} class="shrink-0" aria-hidden="true" />
          <span>{item.label}</span>
        </a>
      {/each}
    </nav>
  {/if}

  {#if activeSection === 'overview'}
    <GatewayOverviewView />
  {:else if activeSection === 'config'}
    <div class="space-y-4">
      <div class="flex items-center justify-between">
        <h1 class="text-lg font-semibold text-slate-900 tracking-tight">网关配置</h1>
      </div>
      <EmptyState
        icon={SlidersHorizontal}
        title="网关配置暂未接入"
        description="网关配置编辑器将在下一阶段接入，当前可先在概览页查看运行态、诊断与执行运维刷新。"
        actionLabel="返回概览"
        actionVariant="secondary"
        onAction={() => store.navigate('gateway', { gatewaySection: 'overview' })}
      />
    </div>
  {:else if activeSection === 'logs'}
    <GatewayLogsView />
  {/if}
</div>
