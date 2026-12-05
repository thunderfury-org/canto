<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import X from 'lucide-svelte/icons/x';

  let {
    title = '',
    widthClass = 'w-full sm:w-[28rem] sm:max-w-[calc(100vw-1rem)]',
    bodyClass = 'space-y-5',
    problem = '',
    hint = '',
    confirmText = '确定',
    cancelText = '取消',
    confirmDisabled = false,
    dirty = false,
    discardTitle = '放弃未保存的修改？',
    discardMessage = '当前抽屉有未保存的修改，确定放弃吗？',
    onclose = () => {},
    onconfirm = null,
    children = null,
    footer = null,
  } = $props();

  let dialogEl = $state(null);
  let panelEl = $state(null);
  let previousActiveElement = null;

  async function requestClose() {
    if (dirty) {
      const ok = await store.confirm({
        title: discardTitle,
        message: discardMessage,
        tone: 'warning',
        confirmText: '放弃',
        cancelText: '继续编辑',
      });
      if (!ok) return;
    }
    onclose();
  }

  function handleCancel(event) {
    event.preventDefault();
    if (store.confirmState.open || store.leaveOpen) return;
    void requestClose();
  }

  function handleBackdropClick(event) {
    if (event.target === dialogEl) {
      void requestClose();
    }
  }

  onMount(() => {
    previousActiveElement = document.activeElement;
    if (dialogEl && typeof dialogEl.showModal === 'function' && !dialogEl.open) {
      dialogEl.showModal();
    }
    panelEl?.focus();
    return () => {
      if (dialogEl && typeof dialogEl.close === 'function' && dialogEl.open) {
        dialogEl.close();
      }
      if (
        previousActiveElement &&
        'focus' in previousActiveElement &&
        typeof previousActiveElement.focus === 'function'
      ) {
        try {
          previousActiveElement.focus();
        } catch {}
      }
    };
  });
</script>

<dialog
  bind:this={dialogEl}
  oncancel={handleCancel}
  onclick={handleBackdropClick}
  aria-label={title}
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-0 text-slate-100 backdrop:bg-slate-950/70 open:flex open:justify-end"
>
  <div
    bind:this={panelEl}
    tabindex="-1"
    class="{widthClass} h-full bg-slate-900 border-l border-slate-800 flex flex-col focus-visible:outline-2 focus-visible:outline-[#e08a2c] focus-visible:outline-offset-[-2px]"
  >
    <div class="flex items-center justify-between px-4 py-3 border-b border-slate-800 shrink-0">
      <h2 class="text-sm font-semibold text-slate-100">{title}</h2>
      <button
        type="button"
        title="取消"
        aria-label="取消"
        onclick={requestClose}
        class="btn btn-ghost btn-icon"
      >
        <X size={16} aria-hidden="true" />
      </button>
    </div>

    <div class="flex-1 overflow-y-auto overscroll-contain px-4 py-4 {bodyClass}">
      {@render children?.()}
    </div>

    {#if footer}
      {@render footer()}
    {:else if onconfirm}
      <div
        class="px-4 py-3 border-t border-slate-800 flex items-center justify-between gap-3 shrink-0"
      >
        <div class="text-[11px] min-w-0" aria-live="polite">
          {#if problem}
            <span class="text-rose-300">{problem}</span>
          {:else if hint}
            <span class="text-amber-300">{hint}</span>
          {/if}
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <button type="button" onclick={requestClose} class="btn btn-secondary">
            {cancelText}
          </button>
          <button
            type="button"
            disabled={confirmDisabled || !!problem}
            onclick={onconfirm}
            class="btn btn-primary"
          >
            {confirmText}
          </button>
        </div>
      </div>
    {/if}
  </div>
</dialog>
