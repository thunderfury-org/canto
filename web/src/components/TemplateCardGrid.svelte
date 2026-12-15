<script>
  import FileCode2 from 'lucide-svelte/icons/file-code-2';
  import Plus from 'lucide-svelte/icons/plus';
  import Copy from 'lucide-svelte/icons/copy';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Boxes from 'lucide-svelte/icons/boxes';

  let {
    templates = [],
    profiles = [],
    creating = false,
    isDirty = () => false,
    isStale = () => false,
    isMissing = () => false,
    onCreateTemplate = () => {},
    onSelectTemplate = () => {},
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

<div class="space-y-5">
  <!-- Top Header -->
  <div
    class="flex flex-col sm:flex-row sm:items-center justify-between gap-3 pb-3 border-b border-[#2e3033]"
  >
    <div class="min-w-0">
      <h1 class="text-lg font-semibold tracking-tight text-slate-50">配置模板</h1>
      <p class="text-xs text-slate-400 mt-0.5">
        管理分流规则、出站策略组、DNS 与端点模板，供订阅绑定并编译导出
      </p>
    </div>

    <button
      type="button"
      onclick={() => onCreateTemplate()}
      disabled={creating}
      class="btn btn-secondary btn-cta shrink-0"
    >
      <Plus size={14} aria-hidden="true" />
      <span>{creating ? '创建中…' : '新建配置模板'}</span>
    </button>
  </div>

  <!-- Single-Column Master-Row List -->
  {#if templates.length === 0}
    <div class="surface-card border-dashed p-10 text-center space-y-2.5">
      <FileCode2 size={28} class="mx-auto text-slate-500" aria-hidden="true" />
      <h2 class="text-sm font-semibold text-slate-100">还没有配置模板</h2>
      <p class="text-xs text-slate-400 max-w-md mx-auto">
        创建第一份配置模板，定义节点分组、分流策略与路由规则。
      </p>
      <div class="pt-1">
        <button
          type="button"
          onclick={() => onCreateTemplate()}
          disabled={creating}
          class="btn btn-secondary btn-cta"
        >
          <Plus size={14} aria-hidden="true" />
          <span>立即创建</span>
        </button>
      </div>
    </div>
  {:else}
    <div class="space-y-3">
      {#each templates as tpl (tpl.id)}
        {@const dirty = isDirty(tpl.id)}
        {@const stale = isStale(tpl.id)}
        {@const missing = isMissing(tpl.id)}
        {@const prows = boundProfiles(tpl.id)}
        {@const rulesN = routeRulesCount(tpl)}
        {@const pgN = userPolicyGroupsCount(tpl)}
        {@const ngN = nodeGroupsCount(tpl)}
        {@const dnsN = dnsServersCount(tpl)}

        <div
          class="surface-card hover:border-[#5c564e] p-4 transition-colors flex flex-col md:flex-row md:items-center justify-between gap-4 group"
        >
          <!-- Left: Summary, Metadata & Metrics -->
          <div class="space-y-1.5 min-w-0 flex-1">
            <!-- Title & Status Badges -->
            <div class="flex items-center gap-2 flex-wrap">
              <button
                type="button"
                onclick={() => onSelectTemplate(tpl.id)}
                class="font-semibold text-slate-50 text-sm hover:underline text-left cursor-pointer bg-transparent border-0 p-0"
              >
                {tpl.name || '未命名模板'}
              </button>

              {#if dirty}
                <span
                  class="text-[10px] font-mono font-medium px-1.5 py-0.5 rounded bg-amber-950/60 border border-amber-800/60 text-amber-300"
                >
                  ● 未保存
                </span>
              {/if}
              {#if stale}
                <span
                  class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-amber-950/60 border border-amber-800/60 text-amber-200"
                >
                  基准已旧
                </span>
              {/if}
              {#if missing}
                <span
                  class="text-[10px] font-mono px-1.5 py-0.5 rounded bg-rose-950/60 border border-rose-800/60 text-rose-300"
                >
                  已丢失
                </span>
              {/if}
            </div>

            <!-- Description -->
            {#if tpl.description}
              <p class="text-xs text-slate-400">
                {tpl.description}
              </p>
            {/if}

            <!-- Metrics Summary & Bound Profiles -->
            <div class="flex flex-wrap items-center gap-x-3 gap-y-1.5 pt-0.5 text-xs">
              <div
                class="flex flex-wrap items-center gap-1.5 text-[11px] font-mono tabular-nums text-slate-400"
              >
                <span><strong class="text-slate-100 font-semibold">{rulesN}</strong> 规则</span>
                <span class="text-slate-600" aria-hidden="true">·</span>
                <span><strong class="text-slate-100 font-semibold">{pgN}</strong> 策略</span>
                <span class="text-slate-600" aria-hidden="true">·</span>
                <span><strong class="text-slate-100 font-semibold">{ngN}</strong> 节点组</span>
                <span class="text-slate-600" aria-hidden="true">·</span>
                <span><strong class="text-slate-100 font-semibold">{dnsN}</strong> DNS</span>
              </div>

              {#if prows.length > 0}
                <div
                  class="text-slate-400 flex items-center gap-1.5 text-xs pl-2 sm:border-l sm:border-[#3c3a36]"
                >
                  <Boxes size={12} class="text-slate-500 shrink-0" aria-hidden="true" />
                  <span>
                    已关联订阅:
                    <span class="text-slate-200 font-medium">
                      {prows.map((p) => p.name).join('、')}
                    </span>
                  </span>
                </div>
              {/if}
            </div>
          </div>

          <!-- Right: Actions -->
          <div class="flex items-center gap-1.5 shrink-0 self-end md:self-center">
            <button
              type="button"
              onclick={() => onCloneTemplate(tpl)}
              class="btn btn-secondary btn-row"
              title="克隆为副本"
              aria-label="克隆模板 {tpl.name}"
            >
              <Copy size={12} aria-hidden="true" />
              <span>克隆</span>
            </button>
            <button
              type="button"
              onclick={() => onSelectTemplate(tpl.id)}
              class="btn btn-secondary btn-row"
              title="编辑模板配置"
              aria-label="编辑模板配置 {tpl.name}"
            >
              <Pencil size={12} aria-hidden="true" />
              <span>编辑</span>
            </button>
            <button
              type="button"
              onclick={() => onDeleteTemplate(tpl.id, tpl.name)}
              class="btn btn-secondary btn-danger btn-row"
              title="删除模板"
              aria-label="删除模板 {tpl.name}"
            >
              <Trash2 size={12} aria-hidden="true" />
              <span>删除</span>
            </button>
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>
