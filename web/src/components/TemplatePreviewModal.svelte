<script>
  import { untrack } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { baseTemplateOf, isDerivedTemplate } from '../data/templateOverlay.js';
  import X from 'lucide-svelte/icons/x';

  let { open = $bindable(false), templateId = null, isDirty = false } = $props();

  let currentTpl = $derived(store.templates.find((t) => t.id === templateId) || null);
  let baseTpl = $derived(
    isDerivedTemplate(currentTpl) ? baseTemplateOf(currentTpl, store.templates) : null,
  );
  let isBaseDirty = $derived(Boolean(baseTpl && store.isTemplateDirty(baseTpl.id)));

  let dialogEl = $state(null);
  let prevFocus = null;
  let sourceIds = $state([]);
  let check = $state(true);
  let loading = $state(false);
  let error = $state('');
  let result = $state(null);

  let wasOpen = false;

  $effect(() => {
    if (open) {
      if (dialogEl && typeof dialogEl.showModal === 'function' && !dialogEl.open) {
        dialogEl.showModal();
      }
      if (!wasOpen) {
        wasOpen = true;
        untrack(() => {
          prevFocus = document.activeElement;
          const initialSourceIds = store.sources.map((s) => s.id);
          sourceIds = initialSourceIds;
          error = '';
          result = null;
          void runPreview(initialSourceIds);
        });
      }
    } else {
      wasOpen = false;
      if (dialogEl && typeof dialogEl.close === 'function' && dialogEl.open) {
        dialogEl.close();
      }
      untrack(() => {
        if (prevFocus && 'focus' in prevFocus && typeof prevFocus.focus === 'function') {
          try {
            prevFocus.focus();
          } catch {}
          prevFocus = null;
        }
      });
    }
  });

  function toggleSource(id) {
    if (sourceIds.includes(id)) {
      sourceIds = sourceIds.filter((item) => item !== id);
    } else {
      sourceIds = [...sourceIds, id];
    }
  }

  async function runPreview(selectedIds = sourceIds) {
    if (!templateId) return;
    loading = true;
    error = '';
    try {
      result = await store.previewTemplate(templateId, selectedIds, { check });
    } catch (err) {
      error = err.message || String(err);
    } finally {
      loading = false;
    }
  }
</script>

<dialog
  bind:this={dialogEl}
  oncancel={(e) => {
    e.preventDefault();
    open = false;
  }}
  onclick={(e) => {
    if (e.target === dialogEl) open = false;
  }}
  aria-label="预览编译结果"
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-4 text-slate-900 backdrop:bg-slate-900/35 open:flex open:items-center open:justify-center"
>
  {#if open}
    <div
      class="bg-white border border-slate-300 rounded-lg w-full max-w-4xl max-h-[90vh] flex flex-col overflow-hidden"
    >
      <div class="flex items-center justify-between px-4 py-3 border-b border-slate-200">
        <div>
          <h3 class="text-sm font-semibold text-slate-900">预览编译结果</h3>
          <p class="text-[11px] text-slate-500">
            选择参与编译的节点源并执行 sing-box 1.14 展开预览。
          </p>
        </div>
        <button
          type="button"
          onclick={() => (open = false)}
          class="btn btn-secondary text-xs px-2 py-1"
          aria-label="关闭预览"
        >
          <X size={13} aria-hidden="true" />
          <span>关闭</span>
        </button>
      </div>

      <div class="p-4 space-y-3 overflow-y-auto flex-1 text-xs">
        {#if isDirty || isBaseDirty}
          <div class="rounded border border-amber-200 bg-amber-50 px-3 py-2 text-amber-700">
            {#if isBaseDirty && isDirty}
              当前正在预览未保存草稿（含基础模板「{baseTpl?.name ||
                baseTpl?.id}」与本派生模板的未保存修改）；持久化请点击页头「保存」。
            {:else if isBaseDirty}
              当前正在基于基础模板「{baseTpl?.name ||
                baseTpl?.id}」未保存草稿实时预览合成效果；持久化请先保存基础模板。
            {:else}
              当前正在预览未保存草稿内容；如存在本地校验错误请先修复，持久化请点击页头「保存」。
            {/if}
          </div>
        {/if}

        <div class="rounded border border-slate-200 bg-slate-50 p-3 space-y-2">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="font-medium text-slate-700">选择节点源：</span>
            <label class="inline-flex items-center gap-1.5 text-slate-700 cursor-pointer">
              <input
                type="checkbox"
                bind:checked={check}
                class="rounded border-slate-300 bg-white"
              />
              <span>运行 sing-box check</span>
            </label>
          </div>
          <div class="flex flex-wrap gap-2">
            {#each store.sources as src}
              <label
                class="inline-flex items-center gap-1.5 px-2.5 py-1 rounded border border-slate-200 bg-white text-slate-800 cursor-pointer"
              >
                <input
                  type="checkbox"
                  checked={sourceIds.includes(src.id)}
                  onchange={() => toggleSource(src.id)}
                  class="rounded border-slate-300 bg-slate-50"
                />
                <span>{src.name}</span>
              </label>
            {/each}
            {#if store.sources.length === 0}
              <span class="text-slate-500">暂无节点源（将仅展开直连与端点）</span>
            {/if}
          </div>
          <div class="flex justify-end">
            <button
              type="button"
              onclick={() => runPreview()}
              disabled={loading}
              class="btn btn-secondary"
            >
              {loading ? '编译中…' : '重新编译预览'}
            </button>
          </div>
        </div>

        {#if error}
          <div class="rounded border border-rose-200 bg-rose-50 p-3 text-rose-700">
            预览失败：{error}
          </div>
        {/if}

        {#if result}
          {#if result.singBoxCheck}
            {@const checkState = result.singBoxCheck}
            <div
              class="rounded border p-2.5 {checkState.available === false
                ? 'border-slate-300 bg-slate-50 text-slate-700'
                : checkState.ok
                  ? 'border-emerald-200 bg-emerald-50 text-emerald-700'
                  : 'border-rose-200 bg-rose-50 text-rose-700'}"
            >
              {#if checkState.available === false}
                <span>环境未安装 sing-box，已跳过 CLI `sing-box check` 校验。</span>
              {:else if checkState.ok}
                <span>`sing-box check` 校验通过。</span>
              {:else}
                <div class="space-y-1">
                  <div class="font-semibold">`sing-box check` 校验失败：</div>
                  {#if checkState.stderr}
                    <pre
                      class="text-[11px] font-mono whitespace-pre-wrap break-all">{checkState.stderr}</pre>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}

          {#if result.matchedMap && Object.keys(result.matchedMap).length > 0}
            <div class="rounded border border-slate-200 bg-slate-50 p-3 space-y-1.5">
              <div class="font-medium text-slate-700">节点分组命中映射：</div>
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5 font-mono text-[11px]">
                {#each Object.entries(result.matchedMap) as [groupTag, matched]}
                  <div class="rounded border border-slate-200 bg-white px-2.5 py-1.5">
                    <span class="text-slate-800 font-semibold">{groupTag}</span>
                    <span class="text-slate-500"> → {matched.length} 个节点</span>
                  </div>
                {/each}
              </div>
            </div>
          {/if}

          <div class="space-y-1">
            <div class="font-medium text-slate-700">编译输出 JSON：</div>
            <pre
              class="rounded border border-slate-200 bg-slate-50 p-3 font-mono text-[11px] text-slate-800 overflow-x-auto max-h-80">{JSON.stringify(
                result.config,
                null,
                2,
              )}</pre>
          </div>
        {/if}
      </div>
    </div>
  {/if}
</dialog>
