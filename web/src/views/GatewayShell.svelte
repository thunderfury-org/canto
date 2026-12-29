<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import GatewayOverviewView from './GatewayOverviewView.svelte';
  import GatewayConfigView from './GatewayConfigView.svelte';
  import GatewayLogsView from './GatewayLogsView.svelte';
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
          aria-current={activeSection === item.key ? 'page' : undefined}
          onclick={(e) => {
            if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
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
          {#if item.key === 'config' && gatewayStore.hasDirtyConfig}
            <span
              class="h-1.5 w-1.5 rounded-full bg-amber-500 shrink-0"
              title="有未保存的网关配置草稿"
              aria-hidden="true"
            ></span>
            <span class="sr-only">（有未保存修改）</span>
          {/if}
        </a>
      {/each}
    </nav>
  {/if}

  {#if activeSection === 'overview'}
    <GatewayOverviewView />
  {:else if activeSection === 'config'}
    <GatewayConfigView />
  {:else if activeSection === 'logs'}
    <GatewayLogsView />
  {/if}
</div>
