<script>
  import { createListKeyTracker } from '../data/listUtils.js';
  import MultiSelect from '../components/MultiSelect.svelte';
  import TagRenameInput from '../components/TagRenameInput.svelte';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import Lock from 'lucide-svelte/icons/lock';
  import Plus from 'lucide-svelte/icons/plus';
  import Shield from 'lucide-svelte/icons/shield';
  import Trash2 from 'lucide-svelte/icons/trash-2';

  let {
    directOutbounds = [],
    userPolicyGroups = [],
    policyCandidateOptions = [],
    collidingTags = [],
    onAdd = () => {},
    onMove = () => {},
    onRemove = () => {},
    onRemoveDirect = null,
    onOutboundsChange = () => {},
    onUpdateField = () => {},
    validateTag = null,
    onRenameTag = null,
  } = $props();

  const directKeyTracker = createListKeyTracker('direct_outbound');
  const policyGroupKeyTracker = createListKeyTracker('policy_group');

  let directList = $derived(Array.isArray(directOutbounds) ? directOutbounds : []);
  let directKeys = $derived(directKeyTracker.sync(directList));
  let userPolicyKeys = $derived(policyGroupKeyTracker.sync(userPolicyGroups));

  function patchGroup(pg, patch) {
    onUpdateField(pg, patch);
  }

  function handleMove(fromIndex, toIndex) {
    policyGroupKeyTracker.noteMove(fromIndex, toIndex);
    onMove(fromIndex, toIndex);
  }

  function handleRemove(pg, idx) {
    policyGroupKeyTracker.noteRemove(idx);
    onRemove(pg);
  }

  function handleRemoveDirect(dItem, dIdx) {
    if (!onRemoveDirect) return;
    directKeyTracker.noteRemove(dIdx);
    onRemoveDirect(dItem);
  }
</script>

<div class="space-y-4">
  <!-- Subtab Header & Action -->
  <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-2 px-1">
    <div class="text-xs text-slate-400">
      管理业务分流策略组与系统基础出站。支持 <strong class="text-slate-200 font-mono"
        >selector</strong
      >
      与 <strong class="text-slate-200 font-mono">urltest</strong> 类型，候选目标可引用节点分组、端点与直连。
    </div>
    <button
      type="button"
      onclick={() => onAdd()}
      class="btn btn-secondary shrink-0 self-start sm:self-auto"
    >
      <Plus size={13} aria-hidden="true" />
      <span>添加出站策略组</span>
    </button>
  </div>

  <!-- Section 1: System Built-in Base Outbounds -->
  <div class="bg-slate-900/80 border border-slate-800 rounded-lg p-3.5 space-y-2.5">
    <div class="flex items-center justify-between">
      <div class="flex items-center gap-1.5 text-xs text-slate-200 font-semibold">
        <Shield size={14} class="text-slate-400" aria-hidden="true" />
        <span>系统内置基础出站 (Base Outbounds)</span>
      </div>
      <span class="text-[11px] text-slate-500"
        >至少保留 1 条 direct 基础出站；支持修改标签以对接路由规则</span
      >
    </div>

    {#if directList.length === 0}
      <div class="rounded border border-rose-800/70 bg-rose-950/40 px-3 py-2 text-xs text-rose-300">
        模板必须至少包含一条 <code>type: "direct"</code> 的基础出站策略。
      </div>
    {:else}
      <div class="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
        {#each directList as dItem, dIdx (directKeys[dIdx])}
          <div
            class="flex flex-wrap items-center gap-2.5 bg-slate-950/70 border border-slate-800/90 rounded-lg p-2.5"
          >
            <span
              class="px-2 py-0.5 rounded text-[11px] font-mono font-bold bg-emerald-950/80 border border-emerald-800/60 text-emerald-400 shrink-0"
            >
              direct
            </span>
            <div class="flex items-start gap-1.5 flex-1 min-w-0">
              <label for="direct-outbound-tag-{dIdx}" class="text-slate-400 text-xs shrink-0 pt-1"
                >标签:</label
              >
              <TagRenameInput
                id="direct-outbound-tag-{dIdx}"
                name="directOutboundTag-{dIdx}"
                value={dItem.tag ?? ''}
                ariaLabel="直连出站标签"
                placeholder="直连…"
                title="编辑直连出站标签"
                inputClass="field w-full px-2 py-1 text-xs font-mono font-medium"
                hasExternalCollision={collidingTags.includes(dItem.tag)}
                validate={validateTag ? (nextTag) => validateTag(dItem, nextTag) : null}
                onCommit={(nextTag) =>
                  onRenameTag
                    ? onRenameTag(dItem, nextTag)
                    : (patchGroup(dItem, { tag: nextTag }), { ok: true })}
              />
            </div>
            {#if directList.length > 1 && onRemoveDirect}
              <button
                type="button"
                onclick={() => handleRemoveDirect(dItem, dIdx)}
                class="btn btn-secondary btn-danger text-xs px-2 py-1"
                title="删除多余直连出站"
              >
                <Trash2 size={12} aria-hidden="true" />
                <span>删除</span>
              </button>
            {:else}
              <div
                class="flex items-center gap-1 text-[11px] text-slate-500 shrink-0 font-mono"
                title="系统必须至少保留一条直连出站，不可删除"
              >
                <Lock size={12} class="text-slate-500" aria-hidden="true" />
                <span>保底直连</span>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Section 2: Policy Groups List (Table) -->
  <div class="bg-slate-900/80 border border-slate-800 rounded-lg overflow-visible">
    <div class="overflow-x-auto md:overflow-visible">
      <table class="w-full text-xs text-left text-slate-300">
        <thead
          class="bg-slate-950/90 text-slate-400 font-mono border-b border-slate-800 text-[11px]"
        >
          <tr>
            <th class="py-2.5 px-3.5 w-[200px]">策略组与类型</th>
            <th class="py-2.5 px-3 min-w-[280px]">候选出站 (MultiSelect)</th>
            <th class="py-2.5 px-3 w-[230px]">策略参数</th>
            <th class="py-2.5 px-3 w-[200px] text-center">操作</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-slate-800/60 font-mono">
          {#each userPolicyGroups as pg, pgIdx (userPolicyKeys[pgIdx])}
            {@const hasCollision = collidingTags.includes(pg.tag)}
            {@const hasNoCandidates = !(pg.outbounds && pg.outbounds.length > 0)}
            <tr class="hover:bg-slate-950/30 transition-colors align-top">
              <!-- Tag Name & Type -->
              <td class="py-2.5 px-3.5 space-y-1.5">
                <TagRenameInput
                  name="policyGroupTag-{pgIdx}"
                  value={pg.tag ?? ''}
                  ariaLabel="策略组标签"
                  placeholder="策略组标签…"
                  inputClass="field w-full px-2.5 py-1 text-xs font-semibold font-mono"
                  hasExternalCollision={hasCollision}
                  validate={validateTag ? (nextTag) => validateTag(pg, nextTag) : null}
                  onCommit={(nextTag) =>
                    onRenameTag
                      ? onRenameTag(pg, nextTag)
                      : (patchGroup(pg, { tag: nextTag }), { ok: true })}
                />
                <select
                  name="policyGroupType-{pgIdx}"
                  value={pg.type || 'selector'}
                  onchange={(e) => patchGroup(pg, { type: e.currentTarget.value })}
                  aria-label="策略组类型"
                  class="field w-full px-2 py-1 text-[11px] font-mono"
                >
                  <option value="selector">selector（手动选择）</option>
                  <option value="urltest">urltest（自动测速）</option>
                </select>
                {#if hasCollision}
                  <p class="text-[11px] font-sans text-rose-400">标签与已有策略/分组/端点冲突</p>
                {/if}
              </td>

              <!-- MultiSelect Candidate Outbounds -->
              <td class="py-2.5 px-3 space-y-1.5">
                <MultiSelect
                  options={policyCandidateOptions}
                  selected={pg.outbounds || []}
                  placeholder="选择包含的节点分组或出站…"
                  ariaLabel="{pg.tag || '策略组'} 候选出站"
                  onChange={(nextSelected) => onOutboundsChange(pg, nextSelected)}
                />
                {#if hasNoCandidates}
                  <p class="text-[11px] font-sans text-amber-400">至少需要选择 1 个候选目标</p>
                {/if}
              </td>

              <!-- Default selection or Urltest fields -->
              <td class="py-2.5 px-3 space-y-1.5">
                {#if pg.type === 'urltest'}
                  <div class="space-y-1">
                    <input
                      type="url"
                      name="policyGroupUrl-{pgIdx}"
                      autocomplete="off"
                      spellcheck="false"
                      value={pg.url ?? ''}
                      oninput={(e) => patchGroup(pg, { url: e.currentTarget.value })}
                      aria-label="测速 URL"
                      placeholder="测速 URL（可选）…"
                      class="field w-full px-2 py-1 text-[11px] font-mono"
                    />
                    <div class="grid grid-cols-2 gap-1">
                      <input
                        type="text"
                        name="policyGroupInterval-{pgIdx}"
                        autocomplete="off"
                        spellcheck="false"
                        value={pg.interval ?? ''}
                        oninput={(e) => patchGroup(pg, { interval: e.currentTarget.value })}
                        aria-label="测速间隔"
                        placeholder="3m…"
                        class="field w-full px-2 py-1 text-[11px] font-mono"
                      />
                      <input
                        type="number"
                        name="policyGroupTolerance-{pgIdx}"
                        inputmode="numeric"
                        autocomplete="off"
                        value={pg.tolerance ?? ''}
                        oninput={(e) => patchGroup(pg, { tolerance: e.currentTarget.value })}
                        aria-label="测速容差"
                        placeholder="50…"
                        class="field w-full px-2 py-1 text-[11px] font-mono"
                      />
                    </div>
                  </div>
                {:else}
                  <select
                    name="policyGroupDefault-{pgIdx}"
                    value={pg.default ?? ''}
                    onchange={(e) => patchGroup(pg, { default: e.currentTarget.value })}
                    aria-label="默认选中出站"
                    class="field w-full px-2 py-1 text-xs font-mono"
                  >
                    <option value="">(首项: {pg.outbounds?.[0] || '空'})</option>
                    {#each pg.outbounds || [] as cand}
                      <option value={cand}>{cand}</option>
                    {/each}
                  </select>
                {/if}
                <label
                  class="inline-flex items-center gap-1.5 text-[11px] font-sans text-slate-400 cursor-pointer"
                >
                  <input
                    type="checkbox"
                    name="policyGroupInterrupt-{pgIdx}"
                    checked={Boolean(pg.interrupt_exist_connections)}
                    onchange={(e) =>
                      patchGroup(pg, { interrupt_exist_connections: e.currentTarget.checked })}
                    class="rounded border-slate-700 bg-slate-900"
                  />
                  <span>中断旧连接</span>
                </label>
              </td>

              <!-- Actions: Reorder & Delete -->
              <td class="py-2.5 px-3 text-center">
                <div class="flex flex-wrap items-center justify-center gap-1">
                  <button
                    type="button"
                    onclick={() => handleMove(pgIdx, pgIdx - 1)}
                    disabled={pgIdx === 0}
                    class="btn btn-secondary text-xs px-2 py-1 disabled:opacity-30"
                    title="上移"
                    aria-label="上移"
                  >
                    <ArrowUp size={12} aria-hidden="true" />
                    <span>上移</span>
                  </button>
                  <button
                    type="button"
                    onclick={() => handleMove(pgIdx, pgIdx + 1)}
                    disabled={pgIdx === userPolicyGroups.length - 1}
                    class="btn btn-secondary text-xs px-2 py-1 disabled:opacity-30"
                    title="下移"
                    aria-label="下移"
                  >
                    <ArrowDown size={12} aria-hidden="true" />
                    <span>下移</span>
                  </button>
                  <button
                    type="button"
                    onclick={() => handleRemove(pg, pgIdx)}
                    class="btn btn-secondary btn-danger text-xs px-2 py-1"
                    title="删除此策略组"
                    aria-label="删除此策略组"
                  >
                    <Trash2 size={12} aria-hidden="true" />
                    <span>删除</span>
                  </button>
                </div>
              </td>
            </tr>
          {/each}
          {#if userPolicyGroups.length === 0}
            <tr>
              <td colspan="4" class="py-8 text-center text-slate-500 text-xs font-mono">
                暂无出站策略组，点击右上角「添加出站策略组」进行创建
              </td>
            </tr>
          {/if}
        </tbody>
      </table>
    </div>
  </div>
</div>
