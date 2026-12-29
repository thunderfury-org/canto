<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { leavePrompt } from '../data/subscriptionDraft.js';
  import LayoutDashboard from 'lucide-svelte/icons/layout-dashboard';
  import FileCode2 from 'lucide-svelte/icons/file-code-2';
  import Network from 'lucide-svelte/icons/network';
  import Boxes from 'lucide-svelte/icons/boxes';
  import Router from 'lucide-svelte/icons/router';
  import Activity from 'lucide-svelte/icons/activity';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import ScrollText from 'lucide-svelte/icons/scroll-text';
  import LogOut from 'lucide-svelte/icons/log-out';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';

  let logoutBusy = $state(false);
  let exitError = $state('');
  let leaveDialogEl = $state(null);
  let cancelLeaveBtn = $state(null);
  let navEl = $state(null);
  let showScrollHint = $state(false);
  let navMode = $derived(gatewayStore.navMode);

  function isPlainLeftClick(e) {
    return !e.metaKey && !e.ctrlKey && !e.shiftKey && !e.altKey && e.button === 0;
  }

  function updateNavScrollHint() {
    if (!navEl) {
      showScrollHint = false;
      return;
    }
    showScrollHint = navEl.scrollWidth - navEl.clientWidth - navEl.scrollLeft > 8;
  }

  $effect(() => {
    void navMode;
    if (!navEl) return;
    updateNavScrollHint();
    const onResize = () => updateNavScrollHint();
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  });

  $effect(() => {
    if (store.leaveOpen) {
      if (leaveDialogEl && typeof leaveDialogEl.showModal === 'function' && !leaveDialogEl.open) {
        leaveDialogEl.showModal();
      }
      const timer = setTimeout(() => cancelLeaveBtn?.focus(), 0);
      return () => clearTimeout(timer);
    }
    if (leaveDialogEl && typeof leaveDialogEl.close === 'function' && leaveDialogEl.open) {
      leaveDialogEl.close();
    }
  });

  async function handleLogout() {
    exitError = '';
    store.askLeave(async () => {
      const ok = await store.logout();
      if (!ok) exitError = store.authStatusMessage;
    });
  }

  async function confirmLogoutSave() {
    logoutBusy = true;
    const ok = await store.confirmLeaveSave();
    logoutBusy = false;
    if (!ok) return;
  }

  function confirmLogoutDiscard() {
    store.confirmLeaveDiscard();
  }
</script>

<header
  class="bg-white/95 backdrop-blur border-b border-slate-200 sticky top-0 z-30 px-4 md:px-6 py-2.5"
>
  <div
    class="max-w-6xl mx-auto flex flex-col md:flex-row md:items-center md:justify-between gap-2.5 md:gap-4"
  >
    <div class="flex items-center justify-between w-full md:w-auto gap-3">
      <span class="font-semibold tracking-tight text-slate-900 text-sm md:text-base" translate="no"
        >Canto</span
      >
      <button
        type="button"
        onclick={handleLogout}
        class="btn btn-ghost btn-icon md:hidden"
        aria-label="退出"
      >
        <LogOut size={14} aria-hidden="true" />
      </button>
    </div>

    <!-- Navigation Tabs -->
    <div class="relative w-full md:w-auto min-w-0">
      <nav
        bind:this={navEl}
        onscroll={updateNavScrollHint}
        aria-label="主导航"
        class="flex items-center bg-slate-100/80 p-1 rounded-lg border border-slate-200 text-xs sm:text-sm overflow-x-auto no-scrollbar w-full md:w-auto justify-between sm:justify-start gap-1"
      >
        {#if navMode === 'gateway'}
          <a
            href="#/gateway"
            aria-current={store.currentTab === 'gateway' && gatewayStore.section === 'overview'
              ? 'page'
              : undefined}
            onclick={(e) => {
              if (!isPlainLeftClick(e)) return;
              e.preventDefault();
              store.navigate('gateway', { gatewaySection: 'overview' });
            }}
            class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
              'gateway' && gatewayStore.section === 'overview'
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
          >
            <Activity size={14} class="shrink-0" aria-hidden="true" />
            <span>概览</span>
          </a>

          <a
            href="#/gateway/config"
            aria-current={store.currentTab === 'gateway' && gatewayStore.section === 'config'
              ? 'page'
              : undefined}
            onclick={(e) => {
              if (!isPlainLeftClick(e)) return;
              e.preventDefault();
              store.navigate('gateway', { gatewaySection: 'config' });
            }}
            class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
              'gateway' && gatewayStore.section === 'config'
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
          >
            <SlidersHorizontal size={14} class="shrink-0" aria-hidden="true" />
            <span>网关配置</span>
            {#if gatewayStore.hasDirtyConfig}
              <span
                class="h-1.5 w-1.5 rounded-full bg-amber-500 shrink-0"
                title="有未保存的网关配置草稿"
                aria-hidden="true"
              ></span>
              <span class="sr-only">（有未保存修改）</span>
            {/if}
          </a>

          <a
            href="#/gateway/logs"
            aria-current={store.currentTab === 'gateway' && gatewayStore.section === 'logs'
              ? 'page'
              : undefined}
            onclick={(e) => {
              if (!isPlainLeftClick(e)) return;
              e.preventDefault();
              store.navigate('gateway', { gatewaySection: 'logs' });
            }}
            class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
              'gateway' && gatewayStore.section === 'logs'
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
          >
            <ScrollText size={14} class="shrink-0" aria-hidden="true" />
            <span>日志</span>
          </a>
        {:else}
          {#if navMode === 'hybrid'}
            <a
              href="#/gateway"
              aria-current={store.currentTab === 'gateway' ? 'page' : undefined}
              onclick={(e) => {
                if (!isPlainLeftClick(e)) return;
                e.preventDefault();
                store.navigate('gateway', { gatewaySection: gatewayStore.section || 'overview' });
              }}
              class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
              'gateway'
                ? 'bg-white text-brand-700 border border-brand-200'
                : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
            >
              <Router size={14} class="shrink-0" aria-hidden="true" />
              <span>网关</span>
              {#if gatewayStore.hasDirtyConfig}
                <span
                  class="h-1.5 w-1.5 rounded-full bg-amber-500 shrink-0"
                  title="有未保存的网关配置草稿"
                  aria-hidden="true"
                ></span>
                <span class="sr-only">（有未保存修改）</span>
              {/if}
            </a>
          {/if}

          <a
            href="#/dashboard"
            aria-current={store.currentTab === 'dashboard' ? 'page' : undefined}
            onclick={(e) => {
              if (!isPlainLeftClick(e)) return;
              e.preventDefault();
              store.navigate('dashboard');
            }}
            class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
            'dashboard'
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
          >
            <LayoutDashboard size={14} class="shrink-0" aria-hidden="true" />
            <span>仪表盘</span>
          </a>

          <a
            href="#/sources"
            aria-current={store.currentTab === 'sources' ? 'page' : undefined}
            onclick={(e) => {
              if (!isPlainLeftClick(e)) return;
              e.preventDefault();
              store.navigate('sources', {});
            }}
            class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
            'sources'
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
          >
            <Network size={14} class="shrink-0" aria-hidden="true" />
            <span>节点源</span>
            {#if store.hasDirtySources}
              <span
                class="h-1.5 w-1.5 rounded-full bg-amber-500 shrink-0"
                title="有未保存的节点源草稿"
                aria-hidden="true"
              ></span>
              <span class="sr-only">（有未保存修改）</span>
            {/if}
            <span
              class="text-[10px] sm:text-xs px-1.5 rounded border font-mono tabular-nums whitespace-nowrap {store.currentTab ===
              'sources'
                ? 'bg-brand-50 text-brand-700 border-brand-200'
                : 'bg-white text-slate-500 border-slate-200'}"
            >
              {store.sources.length}
            </span>
          </a>

          <a
            href="#/templates"
            aria-current={store.currentTab === 'templates' ? 'page' : undefined}
            onclick={(e) => {
              if (!isPlainLeftClick(e)) return;
              e.preventDefault();
              store.navigate('templates', {});
            }}
            class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
            'templates'
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
          >
            <FileCode2 size={14} class="shrink-0" aria-hidden="true" />
            <span>配置模板</span>
            {#if store.hasDirtyTemplates}
              <span
                class="h-1.5 w-1.5 rounded-full bg-amber-500 shrink-0"
                title="有未保存的配置模板草稿"
                aria-hidden="true"
              ></span>
              <span class="sr-only">（有未保存修改）</span>
            {/if}
            <span
              class="text-[10px] sm:text-xs px-1.5 rounded border font-mono tabular-nums whitespace-nowrap {store.currentTab ===
              'templates'
                ? 'bg-brand-50 text-brand-700 border-brand-200'
                : 'bg-white text-slate-500 border-slate-200'}"
            >
              {store.templates.length}
            </span>
          </a>

          <a
            href="#/profiles"
            aria-current={store.currentTab === 'profiles' ? 'page' : undefined}
            onclick={(e) => {
              if (!isPlainLeftClick(e)) return;
              e.preventDefault();
              store.navigate('profiles', {});
            }}
            class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-md transition-colors duration-150 font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
            'profiles'
              ? 'bg-white text-brand-700 border border-brand-200'
              : 'text-slate-600 border border-transparent hover:text-slate-900 hover:bg-white/60'}"
          >
            <Boxes size={14} class="shrink-0" aria-hidden="true" />
            <span>订阅</span>
            {#if store.hasDirtySubscription}
              <span
                class="h-1.5 w-1.5 rounded-full bg-amber-500 shrink-0"
                title="有未保存的订阅草稿"
                aria-hidden="true"
              ></span>
              <span class="sr-only">（有未保存修改）</span>
            {/if}
            <span
              class="text-[10px] sm:text-xs px-1.5 rounded border font-mono tabular-nums whitespace-nowrap {store.currentTab ===
              'profiles'
                ? 'bg-brand-50 text-brand-700 border-brand-200'
                : 'bg-white text-slate-500 border-slate-200'}"
            >
              {store.profiles.length}
            </span>
          </a>
        {/if}
      </nav>
      {#if showScrollHint}
        <button
          type="button"
          onclick={() => navEl?.scrollBy({ left: 140, behavior: 'smooth' })}
          aria-label="向右查看更多导航项"
          class="absolute inset-y-1 right-1 px-1 rounded-r-md border-l border-slate-200 bg-slate-100/95 text-slate-500 hover:text-slate-700 flex items-center md:hidden cursor-pointer"
        >
          <ChevronRight size={14} aria-hidden="true" />
        </button>
      {/if}
    </div>

    <button
      type="button"
      onclick={handleLogout}
      class="btn btn-ghost btn-icon hidden md:inline-flex"
      aria-label="退出"
      title="退出登录"
    >
      <LogOut size={14} aria-hidden="true" />
    </button>
  </div>
</header>

{#if exitError}
  <p aria-live="polite" class="max-w-6xl mx-auto px-4 md:px-6 pt-2 text-xs text-rose-700">
    {exitError}
  </p>
{/if}

<!-- Logout / Navigation with unsaved drafts -->
<dialog
  bind:this={leaveDialogEl}
  oncancel={(e) => {
    e.preventDefault();
    if (!logoutBusy) store.cancelLeave();
  }}
  onclick={(e) => {
    if (e.target === leaveDialogEl && !logoutBusy) store.cancelLeave();
  }}
  aria-labelledby="leave-modal-title"
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-4 text-slate-900 backdrop:bg-slate-900/35 open:flex open:items-center open:justify-center"
>
  {#if store.leaveOpen}
    <div class="bg-white border border-slate-200 rounded-lg max-w-md w-full p-6 text-slate-900">
      <h2 id="leave-modal-title" class="text-sm font-semibold text-slate-900">
        {leavePrompt(store.pendingKind())?.title || ''}
      </h2>
      <p class="mt-2 text-xs text-slate-500 leading-relaxed">
        {leavePrompt(store.pendingKind())?.body || ''}
      </p>
      {#if store.profileSaveError || store.templateSaveError || store.sourceSaveError || gatewayStore.gatewayConfigError}
        <p aria-live="polite" class="mt-3 text-xs text-rose-700">
          {store.profileSaveError ||
            store.templateSaveError ||
            store.sourceSaveError ||
            gatewayStore.gatewayConfigError}
        </p>
      {/if}
      <div class="mt-5 flex flex-wrap justify-end gap-2">
        <button
          type="button"
          bind:this={cancelLeaveBtn}
          onclick={() => store.cancelLeave()}
          disabled={logoutBusy}
          class="btn btn-secondary"
        >
          取消
        </button>
        <button
          type="button"
          onclick={confirmLogoutDiscard}
          disabled={logoutBusy}
          class="btn btn-secondary btn-warning"
        >
          放弃
        </button>
        <button
          type="button"
          onclick={confirmLogoutSave}
          disabled={logoutBusy}
          class="btn btn-primary"
        >
          {logoutBusy ? '保存中…' : '保存'}
        </button>
      </div>
    </div>
  {/if}
</dialog>
