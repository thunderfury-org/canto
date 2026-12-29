<script>
  import { onMount } from 'svelte';
  import { Tooltip } from 'bits-ui';
  import { store } from './data/store.svelte.js';
  import { gatewayStore } from './data/gatewayStore.svelte.js';
  import { AUTH_CHECKING, AUTH_ENTERED } from './data/studioAuth.js';
  import { initRouter, syncHash } from './data/router.js';
  import Navbar from './components/Navbar.svelte';
  import AuthGate from './components/AuthGate.svelte';
  import DashboardView from './views/DashboardView.svelte';
  import GatewayShell from './views/GatewayShell.svelte';
  import TemplateEditor from './views/TemplateEditor.svelte';
  import SourceManager from './views/SourceManager.svelte';
  import ProfileView from './views/ProfileView.svelte';
  import ConfirmModal from './components/ConfirmModal.svelte';
  import ToastContainer from './components/ToastContainer.svelte';
  import SkeletonBlock from './components/SkeletonBlock.svelte';

  onMount(() => {
    const cleanup = initRouter(store);
    const onBeforeUnload = (event) => {
      if (
        !store.hasDirtyTemplates &&
        !store.hasDirtySources &&
        !store.hasDirtySubscription &&
        !gatewayStore.hasDirtyConfig
      )
        return;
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
    } else if (tab === 'gateway') {
      syncHash({ tab, gatewaySection: gatewayStore.section });
    } else {
      syncHash({ tab });
    }
  });
</script>

<Tooltip.Provider delayDuration={250}>
  <div
    class="min-h-screen bg-slate-50 text-slate-900 flex flex-col font-sans selection:bg-brand-100 selection:text-brand-700"
  >
    <a
      href="#main-content"
      class="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-50 btn btn-primary"
    >
      跳到主内容
    </a>
    {#if store.authPhase === AUTH_CHECKING}
      <header class="bg-white border-b border-slate-200 px-4 py-3">
        <div class="max-w-6xl mx-auto">
          <span class="font-semibold tracking-tight text-slate-900" translate="no">Canto</span>
        </div>
      </header>
      <main
        id="main-content"
        tabindex="-1"
        class="flex-1 max-w-6xl w-full mx-auto px-4 py-6 md:px-6 md:py-8"
      >
        <SkeletonBlock variant="page" rows={3} />
      </main>
    {:else if store.authPhase !== AUTH_ENTERED}
      <AuthGate />
    {:else}
      <Navbar />

      <main
        id="main-content"
        tabindex="-1"
        class="flex-1 max-w-6xl w-full mx-auto px-4 py-6 md:px-6 md:py-8"
      >
        {#if store.currentTab === 'gateway'}
          <GatewayShell />
        {:else if store.currentTab === 'dashboard'}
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
    <ToastContainer />
  </div>
</Tooltip.Provider>
