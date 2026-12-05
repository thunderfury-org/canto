<script>
  import { createStableKeyResolver } from '../data/listUtils.js';
  import MultiSelect from '../components/MultiSelect.svelte';
  import ArrowDown from 'lucide-svelte/icons/arrow-down';
  import ArrowUp from 'lucide-svelte/icons/arrow-up';
  import Lock from 'lucide-svelte/icons/lock';
  import Plus from 'lucide-svelte/icons/plus';
  import Shield from 'lucide-svelte/icons/shield';
  import Trash2 from 'lucide-svelte/icons/trash-2';

  let {
    directOutbound = null,
    userPolicyGroups = [],
    policyCandidateOptions = [],
    onAdd = () => {},
    onMove = () => {},
    onRemove = () => {},
    onOutboundsChange = () => {},
    onUpdate = () => {},
  } = $props();

  const getPolicyGroupKey = createStableKeyResolver('policy_group');
</script>

<div class="space-y-4">
  <!-- Subtab Header & Action -->
  <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-2 px-1">
    <div class="text-xs text-slate-400">
      管理业务分流策略组与系统基础出站。策略组均为 <strong class="text-slate-200 font-mono"
        >Selector</strong
      > 类型，候选目标由节点分组和直连组成。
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
        >内置出站不可删除；支持编辑标签名称以对接路由规则</span
      >
    </div>

    <div class="grid grid-cols-1 md:grid-cols-2 gap-3 text-xs">
      <!-- Direct outbound -->
      {#if directOutbound}
        <div
          class="flex items-center gap-2.5 bg-slate-950/70 border border-slate-800/90 rounded-lg p-2.5"
        >
          <span
            class="px-2 py-0.5 rounded text-[11px] font-mono font-bold bg-emerald-950/80 border border-emerald-800/60 text-emerald-400 shrink-0"
          >
            direct
          </span>
          <div class="flex items-center gap-1.5 flex-1 min-w-0">
            <label for="direct-outbound-tag" class="text-slate-400 text-xs shrink-0">标签:</label>
            <input
              id="direct-outbound-tag"
              name="directOutboundTag"
              type="text"
              autocomplete="off"
              spellcheck="false"
              bind:value={directOutbound.tag}
              oninput={() => onUpdate()}
              aria-label="直连出站标签"
              placeholder="直连…"
              title="编辑直连出站标签"
              class="field flex-1 px-2 py-1 text-xs font-mono font-medium"
            />
          </div>
          <div
            class="flex items-center gap-1 text-[11px] text-slate-500 shrink-0 font-mono"
            title="系统核心直连出站，不可删除"
          >
            <Lock size={12} class="text-slate-500" aria-hidden="true" />
            <span>内置不可删</span>
          </div>
        </div>
      {/if}
    </div>
  </div>

  <!-- Section 2: Policy Groups List (Table) -->
  <div class="bg-slate-900/80 border border-slate-800 rounded-lg overflow-visible">
    <div class="overflow-x-auto md:overflow-visible">
      <table class="w-full text-xs text-left text-slate-300">
        <thead
          class="bg-slate-950/90 text-slate-400 font-mono border-b border-slate-800 text-[11px]"
        >
          <tr>
            <th class="py-2.5 px-3.5 w-[200px]">策略组标签 (Tag)</th>
            <th class="py-2.5 px-3 min-w-[340px]">包含节点分组 (多选下拉)</th>
            <th class="py-2.5 px-3 w-[180px]">默认选中 (Default)</th>
            <th class="py-2.5 px-3 w-[100px] text-center">操作</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-slate-800/60 font-mono">
          {#each userPolicyGroups as pg, pgIdx (getPolicyGroupKey(pg, pgIdx))}
            <tr class="hover:bg-slate-950/30 transition-colors align-middle">
              <!-- Tag Name -->
              <td class="py-2.5 px-3.5">
                <input
                  type="text"
                  name="policyGroupTag-{pgIdx}"
                  autocomplete="off"
                  spellcheck="false"
                  bind:value={pg.tag}
                  oninput={() => onUpdate()}
                  aria-label="策略组标签"
                  placeholder="策略组标签…"
                  class="field w-full px-2.5 py-1 text-xs font-semibold font-mono"
                />
              </td>

              <!-- MultiSelect Node Groups -->
              <td class="py-2.5 px-3">
                <MultiSelect
                  options={policyCandidateOptions}
                  bind:selected={pg.outbounds}
                  placeholder="选择包含的节点分组…"
                  ariaLabel="{pg.tag || '策略组'} 包含节点分组"
                  onChange={() => onOutboundsChange(pg)}
                />
              </td>

              <!-- Default selection -->
              <td class="py-2.5 px-3">
                <select
                  name="policyGroupDefault-{pgIdx}"
                  bind:value={pg.default}
                  onchange={() => onUpdate()}
                  aria-label="默认选中出站"
                  class="field w-full px-2 py-1 text-xs font-mono"
                >
                  <option value="">(首项: {pg.outbounds?.[0] || '空'})</option>
                  {#each pg.outbounds || [] as cand}
                    <option value={cand}>{cand}</option>
                  {/each}
                </select>
              </td>

              <!-- Actions: Reorder & Delete -->
              <td class="py-2.5 px-3 text-center">
                <div class="flex items-center justify-center gap-0.5">
                  <button
                    type="button"
                    onclick={() => onMove(pgIdx, pgIdx - 1)}
                    disabled={pgIdx === 0}
                    class="btn btn-ghost btn-icon p-1 text-slate-400 hover:text-slate-100 disabled:opacity-30"
                    title="上移"
                    aria-label="上移"
                  >
                    <ArrowUp size={13} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    onclick={() => onMove(pgIdx, pgIdx + 1)}
                    disabled={pgIdx === userPolicyGroups.length - 1}
                    class="btn btn-ghost btn-icon p-1 text-slate-400 hover:text-slate-100 disabled:opacity-30"
                    title="下移"
                    aria-label="下移"
                  >
                    <ArrowDown size={13} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    onclick={() => onRemove(pg)}
                    class="btn btn-ghost btn-icon btn-danger p-1"
                    title="删除此策略组"
                    aria-label="删除此策略组"
                  >
                    <Trash2 size={13} aria-hidden="true" />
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
