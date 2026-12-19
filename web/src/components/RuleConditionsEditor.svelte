<script>
  import MultiSelect from './MultiSelect.svelte';
  import X from 'lucide-svelte/icons/x';

  let {
    conditions = $bindable([]),
    availableFields = [],
    ruleTags = [],
    onAddCondition = null,
    onRemoveCondition = null,
    pushTokens = defaultPushTokens,
  } = $props();

  let conditionPicker = $state('');

  function defaultPushTokens(cond, raw) {
    const parts = String(raw)
      .split(/[,，、\n]/)
      .map((part) => part.trim())
      .filter(Boolean);
    if (parts.length === 0) return;
    cond.tokens = [...(cond.tokens || []), ...parts];
  }

  function handleAdd(field) {
    if (!field) return;
    if (onAddCondition) {
      onAddCondition(field);
    }
    conditionPicker = '';
  }

  function handleRemove(field) {
    if (onRemoveCondition) {
      onRemoveCondition(field);
    } else {
      conditions = conditions.filter((c) => c.field !== field);
    }
  }
</script>

<section class="space-y-2.5">
  <div class="flex items-center justify-between gap-2">
    <h5 class="text-xs font-medium text-slate-700">条件</h5>
    <select
      name="condition-field"
      aria-label="选择匹配条件字段"
      disabled={availableFields.every((field) =>
        conditions.some((cond) => cond.field === field.field),
      )}
      class="field w-40 shrink-0 px-2.5 py-1 text-xs font-mono text-slate-800 cursor-pointer"
      bind:value={conditionPicker}
      onchange={(event) => handleAdd(event.currentTarget.value)}
    >
      <option value="">添加条件…</option>
      {#each availableFields as field}
        {#if !conditions.some((cond) => cond.field === field.field)}
          <option value={field.field}>{field.field}</option>
        {/if}
      {/each}
    </select>
  </div>

  {#if conditions.length === 0}
    <div
      class="rounded-lg border border-slate-200 bg-slate-50 px-3 py-4 text-center text-[11px] text-slate-500"
    >
      暂无匹配条件，可从右上角添加
    </div>
  {/if}

  <div class="space-y-2">
    {#each conditions as cond (cond.field)}
      {#if cond.kind === 'boolean'}
        <div
          class="rounded-lg border border-slate-200 bg-slate-50 px-2.5 py-2 flex items-center justify-between gap-2"
        >
          <label class="flex items-center gap-2 text-xs text-slate-800 cursor-pointer min-w-0">
            <input
              type="checkbox"
              name="cond-{cond.field}"
              checked={cond.bool === true}
              onchange={(event) => {
                cond.bool = event.currentTarget.checked;
              }}
            />
            <span class="font-mono text-xs text-slate-800 truncate">{cond.field}</span>
            <span class="text-[11px] text-slate-500 shrink-0">{cond.bool ? '是' : '否'}</span>
          </label>
          <button
            type="button"
            title="删除条件 {cond.field}"
            aria-label="删除条件 {cond.field}"
            onclick={() => handleRemove(cond.field)}
            class="btn btn-ghost btn-icon w-6 h-6 min-h-6 text-slate-400 hover:text-rose-600 shrink-0"
          >
            <X size={13} aria-hidden="true" />
          </button>
        </div>
      {:else}
        <div class="rounded-lg border border-slate-200 bg-slate-50 p-2.5 space-y-1.5">
          <div class="flex items-center justify-between gap-2">
            {#if cond.field !== 'rule_set'}
              <label
                for="cond-input-{cond.field}"
                class="font-mono text-xs text-slate-800 truncate"
              >
                {cond.field}
              </label>
            {:else}
              <span class="font-mono text-xs text-slate-800 truncate">{cond.field}</span>
            {/if}
            <button
              type="button"
              title="删除条件 {cond.field}"
              aria-label="删除条件 {cond.field}"
              onclick={() => handleRemove(cond.field)}
              class="btn btn-ghost btn-icon w-6 h-6 min-h-6 text-slate-400 hover:text-rose-600 shrink-0"
            >
              <X size={13} aria-hidden="true" />
            </button>
          </div>

          {#if cond.field === 'rule_set'}
            {@const missing = (cond.tokens || []).filter((tag) => tag && !ruleTags.includes(tag))}
            <MultiSelect
              options={ruleTags}
              selected={cond.tokens || []}
              onChange={(next) => {
                cond.tokens = next;
              }}
              placeholder="选择规则集…"
              ariaLabel="rule_set 规则集"
            />
            {#if missing.length > 0}
              <p class="text-[11px] text-amber-700" aria-live="polite">
                未定义规则集：{missing.join('、')}
              </p>
            {/if}
          {:else}
            <div class="field-group flex flex-wrap items-center gap-1.5 min-h-[38px] px-2.5 py-1.5">
              {#each cond.tokens || [] as token, tokenIndex}
                <button
                  type="button"
                  aria-label="移除 {token}"
                  class="inline-flex items-center gap-1.5 px-2 py-0.5 rounded bg-slate-100 border border-slate-200 font-mono text-[11px] text-slate-800 hover:border-slate-300 hover:text-slate-900 transition-colors cursor-pointer"
                  onclick={() => {
                    cond.tokens = cond.tokens.filter((_, i) => i !== tokenIndex);
                  }}
                >
                  <span class="break-all text-left">{token}</span>
                  <span class="text-slate-500 leading-none" aria-hidden="true">×</span>
                </button>
              {/each}
              <input
                id="cond-input-{cond.field}"
                name="cond-{cond.field}"
                type="text"
                autocomplete="off"
                spellcheck="false"
                aria-label="{cond.field} 匹配值"
                placeholder="输入后回车或逗号添加…"
                class="flex-1 min-w-28 bg-transparent focus:outline-none text-xs font-mono text-slate-800 placeholder:text-slate-400 py-0.5"
                onkeydown={(event) => {
                  if (event.key === 'Enter' || event.key === ',' || event.key === '、') {
                    event.preventDefault();
                    pushTokens(cond, event.currentTarget.value);
                    event.currentTarget.value = '';
                  }
                }}
                onblur={(event) => {
                  pushTokens(cond, event.currentTarget.value);
                  event.currentTarget.value = '';
                }}
              />
            </div>
          {/if}
        </div>
      {/if}
    {/each}
  </div>
</section>
