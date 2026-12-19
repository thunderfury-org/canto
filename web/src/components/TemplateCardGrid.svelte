<script>
  import ActionMenu from './ActionMenu.svelte';
  import EmptyState from './EmptyState.svelte';
  import TruncatedText from './TruncatedText.svelte';
  import {
    baseTemplateOf,
    countDerivedTemplates,
    isDerivedTemplate,
  } from '../data/templateOverlay.js';
  import FileCode2 from 'lucide-svelte/icons/file-code-2';
  import Plus from 'lucide-svelte/icons/plus';
  import Copy from 'lucide-svelte/icons/copy';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Boxes from 'lucide-svelte/icons/boxes';
  import GitBranch from 'lucide-svelte/icons/git-branch';
  import GitBranchPlus from 'lucide-svelte/icons/git-branch-plus';

  let {
    templates = [],
    profiles = [],
    creating = false,
    isDirty = () => false,
    isStale = () => false,
    isMissing = () => false,
    onCreateTemplate = () => {},
    onSelectTemplate = () => {},
    onDeriveTemplate = () => {},
    onCloneTemplate = () => {},
    onDeleteTemplate = () => {},
  } = $props();

  function routeRulesCount(tpl) {
    return Array.isArray(tpl?.content?.route?.rules) ? tpl.content.route.rules.length : 0;
  }

  function userPolicyGroupsCount(tpl) {
    if (!Array.isArray(tpl?.content?.policy_groups)) return 0;
    return tpl.content.policy_groups.filter((p) => p?.type !== 'direct').length;
  }

  function nodeGroupsCount(tpl) {
    return Array.isArray(tpl?.content?.node_groups) ? tpl.content.node_groups.length : 0;
  }

  function dnsServersCount(tpl) {
    return Array.isArray(tpl?.content?.dns?.servers) ? tpl.content.dns.servers.length : 0;
  }

  function boundProfiles(tplId) {
    return profiles.filter((p) => p.templateId === tplId);
  }
</script>

<div class="space-y-6">
  <!-- Top Bar -->
  <div
    class="bg-white border border-slate-200 rounded-lg p-5 sm:p-6 flex flex-col sm:flex-row sm:items-center justify-between gap-4"
  >
    <div class="min-w-0">
      <h1 class="text-lg font-semibold text-slate-900 flex items-center gap-2 tracking-tight">
        <FileCode2 size={18} class="text-slate-500" aria-hidden="true" />
        <span>配置模板</span>
      </h1>
      <p class="text-xs text-slate-500 mt-1">
        管理配置模板，包含分流规则、出站策略组、DNS 与端点，供订阅绑定
      </p>
    </div>

    <button
      type="button"
      onclick={() => onCreateTemplate()}
      disabled={creating}
      class="btn btn-primary shrink-0"
    >
      <Plus size={14} aria-hidden="true" />
      <span>{creating ? '创建中…' : '新建配置模板'}</span>
    </button>
  </div>

  <!-- Single-Column Master-Row List -->
  {#if templates.length === 0}
    <EmptyState
      icon={FileCode2}
      title="还没有配置模板"
      description="创建第一份配置模板，定义节点分组、出站策略组、DNS 与分流规则。"
      actionLabel={creating ? '创建中…' : '立即创建'}
      actionDisabled={creating}
      onAction={() => onCreateTemplate()}
    />
  {:else}
    <div class="space-y-4">
      {#each templates as tpl (tpl.id)}
        {@const dirty = isDirty(tpl.id)}
        {@const stale = isStale(tpl.id)}
        {@const missing = isMissing(tpl.id)}
        {@const derived = isDerivedTemplate(tpl)}
        {@const baseTpl = derived ? baseTemplateOf(tpl, templates) : null}
        {@const derivedCount = derived ? 0 : countDerivedTemplates(tpl.id, templates)}
        {@const prows = boundProfiles(tpl.id)}
        {@const rulesN = routeRulesCount(tpl)}
        {@const pgN = userPolicyGroupsCount(tpl)}
        {@const ngN = nodeGroupsCount(tpl)}
        {@const dnsN = dnsServersCount(tpl)}

        <div
          class="bg-white border border-slate-200 hover:border-slate-300 hover:bg-slate-50/50 rounded-lg p-5 transition-all duration-150 flex flex-col md:flex-row md:items-center justify-between gap-4 group"
        >
          <!-- Left: Clickable Summary, Metadata & Metrics -->
          <button
            type="button"
            onclick={() => onSelectTemplate(tpl.id)}
            class="space-y-2 min-w-0 flex-1 text-left cursor-pointer bg-transparent border-0 p-0"
          >
            <!-- Title & Status Badges -->
            <div class="flex items-center gap-2 flex-wrap">
              <span
                class="font-semibold text-slate-900 text-sm group-hover:text-brand-600 transition-colors max-w-full truncate"
                title={tpl.name || '未命名模板'}
              >
                {tpl.name || '未命名模板'}
              </span>

              {#if derived}
                <span
                  class="inline-flex items-center gap-1 text-[10px] font-medium px-1.5 py-0.5 rounded bg-slate-100 border border-slate-200 text-slate-700"
                >
                  <GitBranch size={11} aria-hidden="true" />
                  <span>派生自 {baseTpl?.name || tpl.baseTemplateId}</span>
                </span>
              {:else if derivedCount > 0}
                <span
                  class="inline-flex items-center gap-1 text-[10px] font-medium px-1.5 py-0.5 rounded bg-brand-50 border border-brand-200 text-brand-700"
                >
                  <GitBranch size={11} aria-hidden="true" />
                  <span>被 {derivedCount} 个模板继承</span>
                </span>
              {/if}

              {#if dirty}
                <span
                  class="text-[10px] font-mono font-medium px-1.5 py-0.5 rounded bg-amber-50 border border-amber-200 text-amber-700"
                >
                  ● 未保存
                </span>
              {/if}
              {#if stale}
                <span
                  class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-amber-50 border border-amber-200 text-amber-700"
                >
                  基准已旧
                </span>
              {/if}
              {#if missing}
                <span
                  class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-rose-50 border border-rose-200 text-rose-700"
                >
                  已丢失
                </span>
              {/if}
            </div>

            <!-- Description -->
            {#if tpl.description}
              <p class="text-xs text-slate-500 line-clamp-2" title={tpl.description}>
                {tpl.description}
              </p>
            {/if}

            <!-- Metrics Summary & Bound Profiles -->
            <div class="flex flex-wrap items-center gap-x-3 gap-y-1.5 pt-0.5 text-xs">
              <div
                class="flex flex-wrap items-center gap-1.5 text-[11px] font-mono tabular-nums text-slate-500"
              >
                <span><strong class="text-slate-900 font-semibold">{rulesN}</strong> 规则</span>
                <span class="text-slate-300" aria-hidden="true">·</span>
                <span><strong class="text-slate-900 font-semibold">{pgN}</strong> 策略</span>
                <span class="text-slate-300" aria-hidden="true">·</span>
                <span><strong class="text-slate-900 font-semibold">{ngN}</strong> 节点组</span>
                <span class="text-slate-300" aria-hidden="true">·</span>
                <span><strong class="text-slate-900 font-semibold">{dnsN}</strong> DNS</span>
              </div>

              {#if prows.length > 0}
                <div
                  class="text-slate-500 flex items-center gap-1.5 text-xs pl-2 sm:border-l sm:border-slate-200 min-w-0"
                >
                  <Boxes size={12} class="text-slate-400 shrink-0" aria-hidden="true" />
                  <span class="truncate" title={prows.map((p) => p.name).join('、')}>
                    已关联订阅:
                    <span class="text-slate-700 font-medium">
                      {prows.map((p) => p.name).join('、')}
                    </span>
                  </span>
                </div>
              {/if}
            </div>
          </button>

          <!-- Right: Overflow menu -->
          <div class="flex items-center gap-2 shrink-0 self-end md:self-center">
            <ActionMenu
              ariaLabel="更多操作：{tpl.name}"
              items={[
                {
                  label: '编辑模板',
                  icon: Pencil,
                  onclick: () => onSelectTemplate(tpl.id),
                },
                ...(!derived
                  ? [
                      {
                        label: '从此模板派生',
                        icon: GitBranchPlus,
                        onclick: () => onDeriveTemplate(tpl),
                      },
                    ]
                  : []),
                {
                  label: '克隆副本',
                  icon: Copy,
                  onclick: () => onCloneTemplate(tpl),
                },
                {
                  label: '删除模板',
                  icon: Trash2,
                  danger: true,
                  dividerBefore: true,
                  onclick: () => onDeleteTemplate(tpl.id, tpl.name),
                },
              ]}
            />
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>
