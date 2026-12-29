<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { emptyPassword } from '../data/studioAuth.js';
  import InitialSetupCard from './InitialSetupCard.svelte';

  let password = $state('');
  let submitting = $state(false);

  let blank = $derived(emptyPassword(password));
  let needsInitialSetup = $derived(
    Boolean(gatewayStore.capabilities.gatewayEnabled && gatewayStore.capabilities.setupRequired),
  );
  let subtitle = $derived(
    gatewayStore.capabilities.gatewayEnabled && !gatewayStore.capabilities.studioEnabled
      ? '进入后管理网关运行态、网关配置与实时日志'
      : gatewayStore.capabilities.gatewayEnabled && gatewayStore.capabilities.studioEnabled
        ? '进入后管理网关控制台、配置模板、节点源和订阅'
        : '进入后管理配置模板、节点源和订阅',
  );

  async function enter(event) {
    event?.preventDefault();
    if (blank || submitting) return;
    submitting = true;
    const ok = await store.verifyAuth(password);
    submitting = false;
    if (ok) password = '';
  }
</script>

<main id="main-content" tabindex="-1" class="flex flex-1 items-center justify-center px-4 py-8">
  {#if needsInitialSetup}
    <InitialSetupCard />
  {:else}
    <form
      onsubmit={enter}
      class="w-full max-w-sm rounded border border-slate-200 bg-white px-5 py-6 space-y-4"
    >
      <div class="space-y-1.5">
        <h1 class="text-base font-semibold tracking-tight text-slate-900" translate="no">Canto</h1>
        <p class="text-xs text-slate-500">{subtitle}</p>
      </div>

      <label for="studio-password" class="block space-y-1.5">
        <span class="text-xs text-slate-700">密码</span>
        <input
          id="studio-password"
          name="password"
          type="password"
          autocomplete="current-password"
          bind:value={password}
          class="field w-full rounded px-3 py-2 text-sm font-mono text-slate-900"
        />
      </label>

      {#if store.authStatusMessage}
        <p aria-live="polite" class="text-xs text-rose-700">{store.authStatusMessage}</p>
      {/if}

      <button type="submit" class="btn btn-primary w-full" disabled={blank || submitting}>
        {submitting ? '进入中…' : '进入'}
      </button>
    </form>
  {/if}
</main>
