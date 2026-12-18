<script>
  import { store } from '../data/store.svelte.js';
  import CheckCircle2 from 'lucide-svelte/icons/check-circle-2';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Info from 'lucide-svelte/icons/info';
  import X from 'lucide-svelte/icons/x';
</script>

{#if store.toasts.length > 0}
  <div
    aria-live="polite"
    aria-label="操作提示"
    class="fixed bottom-4 right-4 z-50 flex flex-col gap-2 w-[calc(100vw-2rem)] max-w-sm pointer-events-none"
  >
    {#each store.toasts as toast (toast.id)}
      <div
        role="status"
        class="pointer-events-auto flex items-start gap-2.5 rounded-lg border px-3.5 py-2.5 text-xs transition-all duration-150 {toast.tone ===
        'error'
          ? 'bg-white border-rose-200 text-rose-800'
          : toast.tone === 'warning'
            ? 'bg-white border-amber-200 text-amber-800'
            : toast.tone === 'info'
              ? 'bg-white border-slate-200 text-slate-800'
              : 'bg-white border-emerald-200 text-slate-900'}"
      >
        {#if toast.tone === 'error'}
          <AlertCircle size={15} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
        {:else if toast.tone === 'warning'}
          <AlertTriangle size={15} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
        {:else if toast.tone === 'info'}
          <Info size={15} class="text-brand-600 shrink-0 mt-0.5" aria-hidden="true" />
        {:else}
          <CheckCircle2 size={15} class="text-emerald-600 shrink-0 mt-0.5" aria-hidden="true" />
        {/if}
        <span class="flex-1 min-w-0 leading-relaxed break-words">{toast.message}</span>
        <button
          type="button"
          onclick={() => store.dismissToast(toast.id)}
          class="text-slate-400 hover:text-slate-700 p-0.5 rounded transition-colors shrink-0 cursor-pointer"
          aria-label="关闭提示"
        >
          <X size={13} aria-hidden="true" />
        </button>
      </div>
    {/each}
  </div>
{/if}
