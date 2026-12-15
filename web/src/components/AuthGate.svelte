<script>
  import { store } from '../data/store.svelte.js';
  import { emptyPassword } from '../data/studioAuth.js';

  let password = $state('');
  let submitting = $state(false);

  let blank = $derived(emptyPassword(password));

  async function enter(event) {
    event?.preventDefault();
    if (blank || submitting) return;
    submitting = true;
    const ok = await store.verifyAuth(password);
    submitting = false;
    if (ok) password = '';
  }
</script>

<main id="main-content" tabindex="-1" class="flex flex-1 items-center justify-center px-4 py-12">
  <form onsubmit={enter} class="surface-card w-full max-w-sm px-6 py-7 space-y-5">
    <div class="flex items-start gap-3">
      <div
        class="w-9 h-9 rounded bg-[#181a1c] border border-[#3c3a36] flex items-center justify-center shrink-0 text-[#e6e4df]"
        aria-hidden="true"
      >
        <svg class="w-4 h-4" viewBox="0 0 20 20" fill="none">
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
            stroke-width="1.6"
            stroke-linecap="round"
          />
        </svg>
      </div>
      <div class="space-y-1">
        <div class="flex items-center gap-2">
          <h1 class="text-base font-semibold tracking-tight text-slate-100" translate="no">
            Canto
          </h1>
          <span
            class="px-1.5 py-0.5 text-[10px] font-mono uppercase tracking-wider text-slate-400 bg-[#181a1c] border border-[#2e3033] rounded"
            >Studio</span
          >
        </div>
        <p class="text-xs text-slate-400">输入访问口令，管理节点源、配置模板与订阅</p>
      </div>
    </div>

    <label for="studio-password" class="block space-y-1.5">
      <span class="block text-xs font-medium text-slate-300">访问口令</span>
      <input
        id="studio-password"
        name="password"
        type="password"
        autocomplete="current-password"
        placeholder="输入配置中的 admin_token…"
        bind:value={password}
        class="field w-full rounded px-3 py-2 text-sm font-mono text-slate-100"
      />
    </label>

    {#if store.authStatusMessage}
      <p
        aria-live="polite"
        class="text-xs text-rose-300 bg-rose-950/50 border border-rose-800/60 rounded px-2.5 py-2"
      >
        {store.authStatusMessage}
      </p>
    {/if}

    <button type="submit" class="btn btn-primary w-full py-2" disabled={blank || submitting}>
      {submitting ? '进入中…' : '进入控制台'}
    </button>
  </form>
</main>
