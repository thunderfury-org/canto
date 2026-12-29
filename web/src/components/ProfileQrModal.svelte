<script>
  import { store } from '../data/store.svelte.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import {
    buildQrSvgModel,
    buildSingBoxImportUrl,
    classifySubscriptionUrlReachability,
    resolveStudioSubscriptionUrl,
  } from '../data/profileShare.js';
  import AlertTriangle from 'lucide-svelte/icons/alert-triangle';
  import Check from 'lucide-svelte/icons/check';
  import Copy from 'lucide-svelte/icons/copy';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import Info from 'lucide-svelte/icons/info';
  import X from 'lucide-svelte/icons/x';

  /** @type {{ open?: boolean, profile?: { id?: string, name?: string, token?: string, publicUrl?: string } | null, isDirty?: boolean, onclose?: () => void }} */
  let { open = false, profile = null, isDirty = false, onclose = () => {} } = $props();

  let dialogEl = $state(null);
  let prevFocus = null;
  let copiedKind = $state('');
  let copyTimer = null;

  let origin = $derived(typeof window !== 'undefined' ? window.location.origin : '');
  let subscriptionUrl = $derived(profile ? resolveStudioSubscriptionUrl(profile, origin) : '');
  let importUrl = $derived(
    subscriptionUrl ? buildSingBoxImportUrl(subscriptionUrl, profile?.name) : '',
  );
  let reachability = $derived(
    subscriptionUrl ? classifySubscriptionUrlReachability(subscriptionUrl) : null,
  );
  let qrModel = $derived(importUrl ? buildQrSvgModel(importUrl, { ecc: 'M', border: 4 }) : null);
  let profileDisplayName = $derived(String(profile?.name ?? '').trim() || '未命名订阅');

  function clearCopyFeedback() {
    copiedKind = '';
    if (copyTimer) {
      clearTimeout(copyTimer);
      copyTimer = null;
    }
  }

  $effect(() => {
    if (open) {
      prevFocus = document.activeElement;
      if (dialogEl && typeof dialogEl.showModal === 'function' && !dialogEl.open) {
        dialogEl.showModal();
      }
      return () => {
        clearCopyFeedback();
      };
    }
    clearCopyFeedback();
    if (dialogEl && typeof dialogEl.close === 'function' && dialogEl.open) {
      dialogEl.close();
    }
    if (prevFocus && 'focus' in prevFocus && typeof prevFocus.focus === 'function') {
      try {
        prevFocus.focus();
      } catch {}
      prevFocus = null;
    }
  });

  function handleCancel(event) {
    event.preventDefault();
    event.stopPropagation();
    onclose();
  }

  function handleBackdropClick(event) {
    if (event.target === dialogEl) {
      onclose();
    }
  }

  async function copyLink(kind, value, successMessage) {
    if (!value) return;
    const ok = await copyTextToClipboard(value);
    if (ok) {
      clearCopyFeedback();
      copiedKind = kind;
      store.notify(successMessage);
      copyTimer = setTimeout(() => {
        if (copiedKind === kind) copiedKind = '';
        copyTimer = null;
      }, 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
  }
</script>

<dialog
  bind:this={dialogEl}
  oncancel={handleCancel}
  onclick={handleBackdropClick}
  aria-labelledby="profile-qr-modal-title"
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-4 text-slate-900 backdrop:bg-slate-900/35 open:flex open:items-center open:justify-center"
>
  {#if open}
    <div
      class="w-full max-w-md max-h-[90vh] flex flex-col overflow-hidden rounded-lg border border-slate-200 bg-white text-slate-900"
    >
      <div class="flex items-start justify-between gap-3 border-b border-slate-200 px-5 py-4">
        <div class="min-w-0">
          <h2 id="profile-qr-modal-title" class="text-sm font-semibold text-slate-900">
            扫码导入 sing-box
          </h2>
          <p class="mt-0.5 truncate text-xs text-slate-500" title={profileDisplayName}>
            {profileDisplayName}
          </p>
        </div>
        <button
          type="button"
          onclick={() => onclose()}
          class="btn btn-secondary shrink-0"
          aria-label="关闭"
        >
          <X size={13} aria-hidden="true" />
          <span>关闭</span>
        </button>
      </div>

      <div class="flex-1 overflow-y-auto px-5 py-5 space-y-4">
        {#if !qrModel}
          <div
            class="rounded-md border border-amber-200 bg-amber-50 px-3.5 py-3 text-xs text-amber-800"
          >
            该订阅缺少有效地址，请保存或刷新后重试。
          </div>
        {:else}
          {#if isDirty}
            <div
              class="flex items-start gap-2 rounded-md border border-amber-200 bg-amber-50 px-3 py-2 text-xs text-amber-800"
            >
              <AlertTriangle size={14} class="mt-0.5 shrink-0 text-amber-700" aria-hidden="true" />
              <span class="leading-relaxed">
                当前二维码对应已保存版本，未保存的修改需保存后生效。
              </span>
            </div>
          {/if}

          <div class="flex flex-col items-center gap-2">
            <div class="rounded-lg border border-slate-200 bg-white p-3">
              <svg
                viewBox="0 0 {qrModel.size} {qrModel.size}"
                shape-rendering="crispEdges"
                role="img"
                aria-label="sing-box 导入链接二维码：{profileDisplayName}"
                class="h-56 w-56 max-w-full"
              >
                <rect width={qrModel.size} height={qrModel.size} fill="#ffffff" />
                <path d={qrModel.path} fill="#0f172a" />
              </svg>
            </div>
            <p class="text-[11px] text-slate-500 text-center">
              使用系统相机或 sing-box 客户端扫码即可添加远程配置
            </p>
          </div>

          {#if reachability?.level === 'warning'}
            <div
              class="flex items-start gap-2 rounded-md border border-amber-200 bg-amber-50 px-3 py-2.5 text-xs text-amber-800"
            >
              <AlertTriangle size={14} class="mt-0.5 shrink-0 text-amber-700" aria-hidden="true" />
              <span class="leading-relaxed">{reachability.message}</span>
            </div>
          {:else if reachability?.level === 'info'}
            <div
              class="flex items-start gap-2 rounded-md border border-slate-200 bg-slate-50 px-3 py-2.5 text-xs text-slate-600"
            >
              <Info size={14} class="mt-0.5 shrink-0 text-slate-500" aria-hidden="true" />
              <span class="leading-relaxed">{reachability.message}</span>
            </div>
          {/if}

          <div class="space-y-1.5">
            <div class="text-[11px] font-medium text-slate-500">订阅地址</div>
            <div
              class="rounded-md border border-slate-200 bg-slate-50 px-3 py-2 font-mono text-[11px] text-slate-700 break-all select-all"
            >
              {subscriptionUrl}
            </div>
          </div>

          <div class="flex flex-wrap gap-2 pt-1">
            <a href={importUrl} class="btn btn-secondary">
              <ExternalLink size={13} aria-hidden="true" />
              <span>在 sing-box 中打开</span>
            </a>
            <button
              type="button"
              onclick={() => copyLink('import', importUrl, '已复制导入链接')}
              class="btn btn-secondary"
            >
              {#if copiedKind === 'import'}
                <Check size={13} class="text-emerald-600" aria-hidden="true" />
                <span class="text-emerald-700" aria-live="polite">已复制导入链接</span>
              {:else}
                <Copy size={13} aria-hidden="true" />
                <span>复制导入链接</span>
              {/if}
            </button>
            <button
              type="button"
              onclick={() => copyLink('raw', subscriptionUrl, '已复制订阅地址')}
              class="btn btn-secondary"
            >
              {#if copiedKind === 'raw'}
                <Check size={13} class="text-emerald-600" aria-hidden="true" />
                <span class="text-emerald-700" aria-live="polite">已复制原始链接</span>
              {:else}
                <Copy size={13} aria-hidden="true" />
                <span>复制原始链接</span>
              {/if}
            </button>
          </div>
        {/if}
      </div>
    </div>
  {/if}
</dialog>
