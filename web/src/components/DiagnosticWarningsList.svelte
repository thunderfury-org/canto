<script>
  import { store } from '../data/store.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Check from 'lucide-svelte/icons/check';
  import Copy from 'lucide-svelte/icons/copy';

  let { warnings = [], copyLabel = '复制命令' } = $props();

  let copiedKey = $state('');

  function keyOf(warning, idx) {
    return `${idx}:${warning?.key || ''}:${warning?.message || ''}:${warning?.fixCommand || ''}`;
  }

  async function copyCommand(command, key) {
    const ok = await copyTextToClipboard(command);
    if (ok) {
      copiedKey = key;
      store.notify('已复制修复命令');
      setTimeout(() => {
        if (copiedKey === key) copiedKey = '';
      }, 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
  }
</script>

{#if warnings?.length > 0}
  <div class="space-y-2">
    {#each warnings as warning, idx (keyOf(warning, idx))}
      {@const key = keyOf(warning, idx)}
      <div class="rounded-md border border-amber-200 bg-amber-50/70 p-3 space-y-2 text-xs">
        <div class="flex items-start gap-2">
          <AlertTriangle size={14} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
          <div class="min-w-0 flex-1">
            {#if warning.title}
              <div class="font-semibold text-amber-900">{warning.title}</div>
            {/if}
            <p class="text-amber-800 leading-relaxed break-words {warning.title ? 'mt-0.5' : ''}">
              {warning.message}
            </p>
          </div>
        </div>
        {#if warning.fixCommand}
          <div
            class="flex flex-col sm:flex-row sm:items-center justify-between gap-2 rounded border border-amber-200 bg-white px-2.5 py-1.5"
          >
            <code class="text-[11px] font-mono text-slate-800 break-all">{warning.fixCommand}</code>
            <button
              type="button"
              onclick={() => copyCommand(warning.fixCommand, key)}
              class="btn btn-secondary shrink-0"
            >
              {#if copiedKey === key}
                <Check size={12} class="text-emerald-600" aria-hidden="true" />
                <span class="text-emerald-700">已复制</span>
              {:else}
                <Copy size={12} aria-hidden="true" />
                <span>{copyLabel}</span>
              {/if}
            </button>
          </div>
        {/if}
      </div>
    {/each}
  </div>
{/if}
