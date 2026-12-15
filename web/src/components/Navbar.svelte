<script>
  import { store } from '../data/store.svelte.js';
  import { leavePrompt } from '../data/subscriptionDraft.js';
  import LayoutDashboard from 'lucide-svelte/icons/layout-dashboard';
  import FileCode2 from 'lucide-svelte/icons/file-code-2';
  import Network from 'lucide-svelte/icons/network';
  import Boxes from 'lucide-svelte/icons/boxes';
  import LogOut from 'lucide-svelte/icons/log-out';

  let logoutBusy = $state(false);
  let exitError = $state('');
  let leaveDialogEl = $state(null);
  let cancelLeaveBtn = $state(null);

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
  class="bg-[#1e2022]/95 backdrop-blur border-b border-[#34322e] sticky top-0 z-30 px-3 md:px-6 py-2"
>
  <div
    class="max-w-7xl mx-auto flex flex-col md:flex-row md:items-center md:justify-between gap-2 md:gap-4"
  >
    <div class="flex items-center justify-between w-full md:w-auto gap-3">
      <a
        href="#/dashboard"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('dashboard');
        }}
        class="inline-flex items-center gap-2 text-slate-100 hover:text-slate-50 transition-colors"
      >
        <span
          class="w-6 h-6 rounded bg-[#2a2c2f] border border-[#3c3a36] flex items-center justify-center text-slate-100"
          aria-hidden="true"
        >
          <svg class="w-3.5 h-3.5" viewBox="0 0 20 20" fill="none">
            <rect
              x="2.5"
              y="2.5"
              width="6"
              height="6"
              rx="1"
              stroke="currentColor"
              stroke-width="1.6"
            />
            <rect
              x="11.5"
              y="2.5"
              width="6"
              height="6"
              rx="1"
              stroke="currentColor"
              stroke-width="1.6"
            />
            <rect
              x="2.5"
              y="11.5"
              width="6"
              height="6"
              rx="1"
              stroke="currentColor"
              stroke-width="1.6"
            />
            <path
              d="M14.5 11.5V17.5M11.5 14.5H17.5"
              stroke="#a39e96"
              stroke-width="1.7"
              stroke-linecap="round"
            />
          </svg>
        </span>
        <span class="font-semibold tracking-tight text-sm md:text-base" translate="no">Canto</span>
      </a>
      <button
        type="button"
        onclick={handleLogout}
        class="btn btn-ghost btn-icon md:hidden"
        aria-label="退出"
        title="退出控制台"
      >
        <LogOut size={14} aria-hidden="true" />
      </button>
    </div>

    <!-- Navigation Tabs -->
    <nav
      aria-label="主导航"
      class="flex items-center text-xs sm:text-[13px] overflow-x-auto no-scrollbar w-full md:w-auto justify-between sm:justify-start gap-1"
    >
      <a
        href="#/dashboard"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('dashboard');
        }}
        class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial border {store.currentTab ===
        'dashboard'
          ? 'bg-[#2a2c2f] text-slate-50 border-[#3c3a36]'
          : 'border-transparent text-slate-400 hover:text-slate-100 hover:bg-[#242628]'}"
      >
        <LayoutDashboard size={14} class="shrink-0" aria-hidden="true" />
        <span>仪表盘</span>
      </a>

      <a
        href="#/sources"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('sources', {});
        }}
        class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial border {store.currentTab ===
        'sources'
          ? 'bg-[#2a2c2f] text-slate-50 border-[#3c3a36]'
          : 'border-transparent text-slate-400 hover:text-slate-100 hover:bg-[#242628]'}"
      >
        <Network size={14} class="shrink-0" aria-hidden="true" />
        <span>节点源</span>
        {#if store.hasDirtySources}
          <span
            class="h-1.5 w-1.5 rounded-full bg-amber-400 shrink-0"
            title="有未保存的节点源草稿"
            aria-hidden="true"
          ></span>
          <span class="sr-only">（有未保存修改）</span>
        {/if}
        <span
          class="text-[11px] px-1.5 py-0.2 rounded font-mono tabular-nums whitespace-nowrap {store.currentTab ===
          'sources'
            ? 'bg-[#181a1c] text-slate-200 border border-[#3c3a36]'
            : 'bg-[#242628] text-slate-400'}"
        >
          {store.sources.length}
        </span>
      </a>

      <a
        href="#/templates"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('templates', {});
        }}
        class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial border {store.currentTab ===
        'templates'
          ? 'bg-[#2a2c2f] text-slate-50 border-[#3c3a36]'
          : 'border-transparent text-slate-400 hover:text-slate-100 hover:bg-[#242628]'}"
      >
        <FileCode2 size={14} class="shrink-0" aria-hidden="true" />
        <span>配置模板</span>
        {#if store.hasDirtyTemplates}
          <span
            class="h-1.5 w-1.5 rounded-full bg-amber-400 shrink-0"
            title="有未保存的配置模板草稿"
            aria-hidden="true"
          ></span>
          <span class="sr-only">（有未保存修改）</span>
        {/if}
        <span
          class="text-[11px] px-1.5 py-0.2 rounded font-mono tabular-nums whitespace-nowrap {store.currentTab ===
          'templates'
            ? 'bg-[#181a1c] text-slate-200 border border-[#3c3a36]'
            : 'bg-[#242628] text-slate-400'}"
        >
          {store.templates.length}
        </span>
      </a>

      <a
        href="#/profiles"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('profiles', {});
        }}
        class="flex items-center justify-center gap-1.5 px-3 py-1.5 rounded transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial border {store.currentTab ===
        'profiles'
          ? 'bg-[#2a2c2f] text-slate-50 border-[#3c3a36]'
          : 'border-transparent text-slate-400 hover:text-slate-100 hover:bg-[#242628]'}"
      >
        <Boxes size={14} class="shrink-0" aria-hidden="true" />
        <span>订阅</span>
        {#if store.hasDirtySubscription}
          <span
            class="h-1.5 w-1.5 rounded-full bg-amber-400 shrink-0"
            title="有未保存的订阅草稿"
            aria-hidden="true"
          ></span>
          <span class="sr-only">（有未保存修改）</span>
        {/if}
        <span
          class="text-[11px] px-1.5 py-0.2 rounded font-mono tabular-nums whitespace-nowrap {store.currentTab ===
          'profiles'
            ? 'bg-[#181a1c] text-slate-200 border border-[#3c3a36]'
            : 'bg-[#242628] text-slate-400'}"
        >
          {store.profiles.length}
        </span>
      </a>
    </nav>

    <button
      type="button"
      onclick={handleLogout}
      class="btn btn-ghost btn-icon hidden md:inline-flex"
      aria-label="退出"
      title="退出控制台"
    >
      <LogOut size={14} aria-hidden="true" />
    </button>
  </div>
</header>

{#if exitError}
  <p aria-live="polite" class="max-w-7xl mx-auto px-4 pt-2 text-xs text-rose-400">{exitError}</p>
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
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-4 text-slate-100 backdrop:bg-black/70 open:flex open:items-center open:justify-center"
>
  {#if store.leaveOpen}
    <div class="bg-slate-900 border border-slate-700 rounded max-w-md w-full p-5 text-slate-100">
      <h2 id="leave-modal-title" class="text-sm font-semibold text-slate-100">
        {leavePrompt(store.pendingKind())?.title || ''}
      </h2>
      <p class="mt-2 text-xs text-slate-400">{leavePrompt(store.pendingKind())?.body || ''}</p>
      {#if store.profileSaveError || store.templateSaveError || store.sourceSaveError}
        <p aria-live="polite" class="mt-3 text-xs text-rose-400">
          {store.profileSaveError || store.templateSaveError || store.sourceSaveError}
        </p>
      {/if}
      <div class="mt-4 flex flex-wrap justify-end gap-2">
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
