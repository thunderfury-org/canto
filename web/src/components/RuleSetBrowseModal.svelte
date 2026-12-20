<script>
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import Search from 'lucide-svelte/icons/search';
  import Square from 'lucide-svelte/icons/square';
  import CheckSquare from 'lucide-svelte/icons/check-square';
  import X from 'lucide-svelte/icons/x';
  import { finalRuleTag, isRuleTagSelected, ruleTagList } from '../data/templateDocument.js';

  const ALPHABET_LIST = 'ALL,A,B,C,D,E,F,G,H,I,J,K,L,M,N,O,P,Q,R,S,T,U,V,W,X,Y,Z,#'.split(',');

  let {
    open = $bindable(false),
    provider = null,
    providerIdx = -1,
    rules = [],
    readonly = false,
    referencedRuleTagSet = new Set(),
    onToggleTag = () => {},
    onClearTags = () => {},
  } = $props();

  let dialogEl = $state(null);
  let previousFocusEl = null;
  let search = $state('');
  let letterFilter = $state('ALL');
  let displayLimit = $state(240);

  export function resetFilters() {
    search = '';
    letterFilter = 'ALL';
    displayLimit = 240;
  }

  $effect(() => {
    if (open) {
      previousFocusEl = document.activeElement;
      if (dialogEl && typeof dialogEl.showModal === 'function' && !dialogEl.open) {
        dialogEl.showModal();
      }
      return;
    }
    if (dialogEl && typeof dialogEl.close === 'function' && dialogEl.open) {
      dialogEl.close();
    }
    if (
      previousFocusEl &&
      'focus' in previousFocusEl &&
      typeof previousFocusEl.focus === 'function'
    ) {
      try {
        previousFocusEl.focus();
      } catch {}
      previousFocusEl = null;
    }
  });

  function close() {
    open = false;
  }
</script>

<dialog
  bind:this={dialogEl}
  oncancel={(e) => {
    e.preventDefault();
    close();
  }}
  onclick={(e) => {
    if (e.target === dialogEl) close();
  }}
  aria-labelledby="ruleset-browse-title"
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-3 sm:p-5 text-slate-900 backdrop:bg-slate-900/35 open:flex open:items-center open:justify-center"
>
  {#if open && providerIdx !== -1}
    {@const searchQ = search.toLowerCase().trim()}
    {@const filteredByLetter = rules.filter((r) => {
      if (letterFilter === 'ALL') return true;
      if (letterFilter === '#') return !/^[A-Za-z]/.test(r.tag);
      return r.tag.toUpperCase().startsWith(letterFilter);
    })}
    {@const modalFilteredRules = filteredByLetter.filter(
      (r) => !searchQ || r.tag.toLowerCase().includes(searchQ),
    )}

    <div
      class="bg-white border border-slate-300 rounded-lg max-w-4xl w-full max-h-[85vh] flex flex-col overflow-hidden text-xs"
    >
      <div
        class="p-3.5 bg-slate-50 border-b border-slate-200 flex items-center justify-between gap-2"
      >
        <div class="flex items-center gap-2">
          <Bookmark size={16} class="text-slate-500" aria-hidden="true" />
          <div>
            <h4
              id="ruleset-browse-title"
              class="text-sm font-bold text-slate-900 font-sans tabular-nums"
            >
              规则全库 — {provider?.name || '规则源'} (共 {rules.length} 条)
            </h4>
            <p class="text-[11px] text-slate-500 font-sans">
              当前源 Tag 前缀为 <span class="text-amber-700 font-mono font-bold"
                >"{provider?.tag_prefix || '(无)'}"</span
              >
            </p>
          </div>
        </div>

        <button
          type="button"
          onclick={close}
          class="btn btn-secondary text-xs px-2 py-1"
          aria-label="关闭"
          title="关闭"
        >
          <X size={13} aria-hidden="true" />
          <span>关闭</span>
        </button>
      </div>

      <div class="p-3 bg-slate-50 border-b border-slate-200 space-y-2">
        <div class="flex flex-col sm:flex-row items-center gap-2">
          <div class="relative flex-1 w-full">
            <Search size={13} aria-hidden="true" class="absolute left-2.5 top-2.5 text-slate-500" />
            <input
              type="text"
              name="browseModalSearch"
              autocomplete="off"
              spellcheck="false"
              bind:value={search}
              aria-label="按规则名模糊检索"
              oninput={() => {
                displayLimit = 240;
              }}
              placeholder="按规则名模糊检索…"
              class="field w-full rounded py-1.5 pl-8 pr-3 text-xs font-mono"
            />
          </div>
          <div class="flex items-center gap-1.5 shrink-0 self-end sm:self-auto">
            <button
              type="button"
              disabled={readonly}
              onclick={() => {
                for (const r of modalFilteredRules) {
                  if (!isRuleTagSelected(provider, r.tag)) {
                    onToggleTag(providerIdx, r.tag);
                  }
                }
              }}
              class="btn btn-secondary tabular-nums"
            >
              全选当前过滤 ({modalFilteredRules.length})
            </button>
            <button
              type="button"
              disabled={readonly}
              onclick={() => onClearTags(providerIdx)}
              class="btn btn-secondary"
            >
              清空本源已选
            </button>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-1 text-[11px] font-mono pt-1">
          {#each ALPHABET_LIST as letter}
            <button
              type="button"
              aria-pressed={letterFilter === letter}
              onclick={() => {
                letterFilter = letter;
                displayLimit = 240;
              }}
              class="px-1.5 py-0.5 rounded transition-colors {letterFilter === letter
                ? 'bg-slate-200 text-slate-950 font-semibold'
                : 'text-slate-500 hover:text-slate-800 hover:bg-slate-100'}"
            >
              {letter}
            </button>
          {/each}
        </div>
      </div>

      <div class="flex-1 overflow-y-auto overscroll-contain p-3.5 space-y-2">
        {#if modalFilteredRules.length === 0}
          <div class="py-12 text-center text-slate-500 font-mono text-xs">
            没有找到匹配的规则条目
          </div>
        {:else}
          {@const visibleModalRules = modalFilteredRules.slice(0, displayLimit)}
          <div class="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-2">
            {#each visibleModalRules as r (r.tag)}
              {@const isChecked = isRuleTagSelected(provider, r.tag)}
              {@const isRef = referencedRuleTagSet.has(finalRuleTag(provider?.tag_prefix, r.tag))}
              <button
                type="button"
                aria-pressed={isChecked}
                disabled={readonly}
                onclick={() => onToggleTag(providerIdx, r.tag)}
                class="px-2.5 py-2 rounded-lg border text-left transition-colors [content-visibility:auto] flex items-center justify-between gap-1.5 {readonly
                  ? 'cursor-default opacity-80'
                  : 'cursor-pointer'} {isChecked
                  ? 'bg-emerald-50 border-emerald-500/70 text-emerald-700'
                  : 'bg-slate-50 border-slate-200 text-slate-700 hover:border-slate-300'}"
              >
                <div class="truncate">
                  <span class="font-mono font-bold"
                    >{finalRuleTag(provider?.tag_prefix, r.tag)}</span
                  >
                  {#if r.raw_name && r.raw_name !== r.tag}
                    <span class="text-[10px] text-slate-500 block truncate">{r.raw_name}</span>
                  {/if}
                </div>

                <div class="flex items-center gap-1.5 shrink-0">
                  {#if isRef}
                    <span
                      class="px-1 py-0.5 rounded bg-slate-100 text-slate-800 border border-slate-300 text-[10px]"
                      title="已在当前模板路由或 DNS 中被引用">已引用</span
                    >
                  {/if}
                  {#if isChecked}
                    <CheckSquare size={14} class="text-emerald-700" aria-hidden="true" />
                  {:else}
                    <Square size={14} class="text-slate-400" aria-hidden="true" />
                  {/if}
                </div>
              </button>
            {/each}
          </div>

          {#if modalFilteredRules.length > displayLimit}
            <div class="pt-3 pb-1 text-center flex items-center justify-center gap-2">
              <button
                type="button"
                onclick={() => {
                  displayLimit += 240;
                }}
                class="btn btn-secondary font-mono tabular-nums"
              >
                加载更多 (+240 条，已显示 {visibleModalRules.length} / {modalFilteredRules.length})
              </button>
              <button
                type="button"
                onclick={() => {
                  displayLimit = modalFilteredRules.length;
                }}
                class="btn btn-secondary"
              >
                全部显示
              </button>
            </div>
          {/if}
        {/if}
      </div>

      <div class="p-3 bg-slate-50 border-t border-slate-200 flex items-center justify-between">
        <span class="text-slate-700 font-mono tabular-nums">
          当前规则源已启用 <span class="text-emerald-700 font-bold"
            >{ruleTagList(provider?.tag).length}</span
          > 条规则
        </span>
        <button type="button" onclick={close} class="btn btn-secondary"> 完成 </button>
      </div>
    </div>
  {/if}
</dialog>
