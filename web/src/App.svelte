<script>
  import { onMount } from 'svelte';
  import { store } from './data/store.svelte.js';
  import { AUTH_CHECKING, AUTH_ENTERED } from './data/studioAuth.js';
  import { initRouter, syncHash } from './data/router.js';
  import Navbar from './components/Navbar.svelte';
  import AuthGate from './components/AuthGate.svelte';
  import DashboardView from './views/DashboardView.svelte';
  import TemplateEditor from './views/TemplateEditor.svelte';
  import SourceManager from './views/SourceManager.svelte';
  import ProfileView from './views/ProfileView.svelte';
  import ConfirmModal from './components/ConfirmModal.svelte';

  onMount(() => {
    const cleanup = initRouter(store);
    const onBeforeUnload = (event) => {
      if (!store.hasDirtyTemplates && !store.hasDirtySources && !store.hasDirtySubscription) return;
      event.preventDefault();
      event.returnValue = '';
    };
    window.addEventListener('beforeunload', onBeforeUnload);
    void store.verifyAuth();
    return () => {
      window.removeEventListener('beforeunload', onBeforeUnload);
      cleanup();
    };
  });

  $effect(() => {
    if (typeof window === 'undefined') return;
    if (store.authPhase !== AUTH_ENTERED) return;
    const tab = store.currentTab;
    const tplId = store.selectedTemplateId;
    const subTab = store.templateSubTab;
    const profId = store.selectedProfileId;
    const srcId = store.selectedSourceId;

    if (tab === 'templates') {
      if (tplId) {
        syncHash({ tab, id: tplId, subtab: subTab });
      } else {
        syncHash({ tab });
      }
    } else if (tab === 'sources') {
      if (srcId) {
        syncHash({ tab, id: srcId });
      } else {
        syncHash({ tab });
      }
    } else if (tab === 'profiles') {
      syncHash({
        tab,
        id: store.creatingProfile ? null : profId,
        subtab: store.creatingProfile ? 'new' : null,
      });
    } else {
      syncHash({ tab });
    }
  });
</script>

<div
  class="min-h-screen bg-[#1b1d1f] text-slate-100 flex flex-col font-sans selection:bg-slate-600 selection:text-slate-100"
>
  <a
    href="#main-content"
    class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 btn btn-primary"
  >
    跳到主内容
  </a>
  {#if store.authPhase === AUTH_CHECKING}
    <header class="px-4 py-3">
      <span class="font-semibold tracking-tight text-slate-100" translate="no">Canto</span>
    </header>
    <div id="main-content" tabindex="-1" class="flex-1"></div>
  {:else if store.authPhase !== AUTH_ENTERED}
    <AuthGate />
  {:else}
    <Navbar />

    <main id="main-content" tabindex="-1" class="flex-1 max-w-7xl w-full mx-auto p-4 md:p-6">
      {#if store.currentTab === 'dashboard'}
        <DashboardView />
      {:else if store.currentTab === 'templates'}
        <TemplateEditor />
      {:else if store.currentTab === 'sources'}
        <SourceManager />
      {:else if store.currentTab === 'profiles'}
        <ProfileView />
      {/if}
    </main>
  {/if}
  <ConfirmModal />
</div>
