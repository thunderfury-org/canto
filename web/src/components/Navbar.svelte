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
  class="bg-slate-900/90 backdrop-blur border-b border-slate-800 sticky top-0 z-30 px-3 md:px-4 py-2 md:py-2.5"
>
  <div
    class="max-w-7xl mx-auto flex flex-col md:flex-row md:items-center md:justify-between gap-2 md:gap-4"
  >
    <div class="flex items-center justify-between w-full md:w-auto gap-3">
      <span class="font-semibold tracking-tight text-slate-100 text-sm md:text-base" translate="no"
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
    <nav
      aria-label="主导航"
      class="flex items-center bg-slate-950/70 p-1 rounded-lg border border-slate-800 text-xs sm:text-sm overflow-x-auto no-scrollbar w-full md:w-auto justify-between sm:justify-start gap-1"
    >
      <a
        href="#/dashboard"
        onclick={(e) => {
          e.preventDefault();
          store.navigate('dashboard');
        }}
        class="flex items-center justify-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-md transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
        'dashboard'
          ? 'bg-slate-800 text-slate-300 border border-slate-700/60'
          : 'text-slate-400 hover:text-slate-200'}"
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
        class="flex items-center justify-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-md transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
        'sources'
          ? 'bg-slate-800 text-slate-300 border border-slate-700/60'
          : 'text-slate-400 hover:text-slate-200'}"
      >
        <Network size={14} class="shrink-0" aria-hidden="true" />
        <span>节点源</span>
        {#if store.hasDirtySources}
          <span
            class="h-1.5 w-1.5 rounded-sm bg-amber-400 shrink-0"
            title="有未保存的节点源草稿"
            aria-hidden="true"
          ></span>
          <span class="sr-only">（有未保存修改）</span>
        {/if}
        <span
          class="text-[10px] sm:text-xs bg-slate-900 text-slate-400 px-1.5 rounded border border-slate-800 font-mono tabular-nums whitespace-nowrap"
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
        class="flex items-center justify-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-md transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
        'templates'
          ? 'bg-slate-800 text-slate-300 border border-slate-700/60'
          : 'text-slate-400 hover:text-slate-200'}"
      >
        <FileCode2 size={14} class="shrink-0" aria-hidden="true" />
        <span>配置模板</span>
        {#if store.hasDirtyTemplates}
          <span
            class="h-1.5 w-1.5 rounded-sm bg-amber-400 shrink-0"
            title="有未保存的配置模板草稿"
            aria-hidden="true"
          ></span>
          <span class="sr-only">（有未保存修改）</span>
        {/if}
        <span
          class="text-[10px] sm:text-xs bg-slate-900 text-slate-400 px-1.5 rounded border border-slate-800 font-mono tabular-nums whitespace-nowrap"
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
        class="flex items-center justify-center gap-1.5 px-2.5 sm:px-3 py-1.5 rounded-md transition-colors font-medium whitespace-nowrap shrink-0 flex-1 sm:flex-initial {store.currentTab ===
        'profiles'
          ? 'bg-slate-800 text-slate-300 border border-slate-700/60'
          : 'text-slate-400 hover:text-slate-200'}"
      >
        <Boxes size={14} class="shrink-0" aria-hidden="true" />
        <span>订阅</span>
        {#if store.hasDirtySubscription}
          <span
            class="h-1.5 w-1.5 rounded-sm bg-amber-400 shrink-0"
            title="有未保存的订阅草稿"
            aria-hidden="true"
          ></span>
          <span class="sr-only">（有未保存修改）</span>
        {/if}
        <span
          class="text-[10px] sm:text-xs bg-slate-900 text-slate-400 px-1.5 rounded border border-slate-800 font-mono tabular-nums whitespace-nowrap"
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
