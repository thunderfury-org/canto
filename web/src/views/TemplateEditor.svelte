<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { getEffectiveNodes } from '../data/sourceDraft.js';
  import {
    collidingRuleTags,
    definedRuleTags,
    migrateLegacyRuleSets,
    normalizeTemplateContent,
    referencedRuleTags,
    writeNodeGroupPattern,
    moveNodeGroup,
    moveUserPolicyGroup,
    findProfilesUsingTemplate,
    findPolicyGroupsUsingNodeGroup,
    findRulesUsingPolicyGroup,
  } from '../data/templateDocument.js';
  import TemplateCardGrid from '../components/TemplateCardGrid.svelte';
  import NodeGroupsEditor from './NodeGroupsEditor.svelte';
  import PolicyGroupsEditor from './PolicyGroupsEditor.svelte';
  import RouteRules from './RouteRules.svelte';
  import RuleSetsEditor from './RuleSetsEditor.svelte';
  import DnsEditor from './DnsEditor.svelte';
  import InboundEditor from './InboundEditor.svelte';
  import ExperimentalEditor from './ExperimentalEditor.svelte';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import FileCode2 from 'lucide-svelte/icons/file-code-2';
  import Layers from 'lucide-svelte/icons/layers';
  import Check from 'lucide-svelte/icons/check';
  import Radio from 'lucide-svelte/icons/radio';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import Cable from 'lucide-svelte/icons/cable';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';

  let currentSubTab = $derived(store.templateSubTab);
  let saveError = $state('');
  let creating = $state(false);
  let saving = $state(false);
  let discarding = $state(false);
  let savedNotice = $state(false);

  function selectTemplate(id) {
    if (id === store.selectedTemplateId) return;
    store.templateSaveError = '';
    saveError = '';
    savedNotice = false;
    if (!id) {
      store.navigate('templates', {});
      return;
    }
    store.navigate('templates', { id, subtab: store.templateSubTab || 'node_groups' });
  }

  let currentDraft = $derived.by(() => {
    const id = store.selectedTemplateId;
    const epoch = store.draftEpoch;
    return {
      dirty: epoch >= 0 && store.isTemplateDirty(id),
      stale: store.isTemplateStale(id),
      missing: store.isTemplateMissing(id),
    };
  });

  function switchSubTab(subTab) {
    if (subTab === 'rule_sets') applyLegacyRuleSetMigration();
    store.templateSubTab = subTab;
  }

  $effect(() => {
    const tpl = store.selectedTemplate;
    const loaded = store.templatesLoaded;
    if (!tpl || !tpl.content) return;
    const normalized = normalizeTemplateContent(tpl.content);
    const changed = JSON.stringify(normalized) !== JSON.stringify(tpl.content);
    if (changed) tpl.content = normalized;
    if (store.templateSubTab === 'rule_sets') applyLegacyRuleSetMigration();
    if (changed && store.isAuthenticated && loaded) store.noteProgrammaticRewrite(tpl.id);
  });

  onMount(() => {
    if (store.isAuthenticated) {
      store.loadTemplates();
    }
  });

  function showSavedNotice() {
    savedNotice = true;
    setTimeout(() => {
      savedNotice = false;
    }, 2000);
  }

  function triggerUpdate() {
    savedNotice = false;
    if (store.isAuthenticated) {
      store.noteUserEdit(store.selectedTemplateId);
      return;
    }
    store.touchTemplate(store.selectedTemplateId);
    showSavedNotice();
  }

  async function handleSaveTemplate() {
    saving = true;
    saveError = '';
    const ok = await store.saveTemplate(store.selectedTemplateId);
    saving = false;
    if (ok) showSavedNotice();
  }

  async function handleDiscardTemplate() {
    discarding = true;
    saveError = '';
    savedNotice = false;
    await store.discardTemplate(store.selectedTemplateId);
    discarding = false;
  }

  async function handleForceSave() {
    const ok = await store.confirm({
      title: '强制保存配置模板',
      message: '服务器上的模板已更新。用当前草稿强制保存？',
      tone: 'warning',
      confirmText: '强制保存',
    });
    if (!ok) return;
    saving = true;
    saveError = '';
    const saved = await store.saveTemplate(store.selectedTemplateId, { force: true });
    saving = false;
    if (saved) showSavedNotice();
  }

  // Collect all available node tags from all sources for live regex matching preview
  let allAvailableTags = $derived(
    store.sources.flatMap((s) => getEffectiveNodes(s).map((n) => n.tag)),
  );

  let availableNodeGroupTags = $derived(
    (store.selectedTemplate?.content?.node_groups || []).map((g) => g.tag).filter(Boolean),
  );

  let userPolicyGroups = $derived(
    (store.selectedTemplate?.content?.policy_groups || []).filter((p) => p?.type !== 'direct'),
  );

  let availablePolicyGroupTags = $derived(
    (store.selectedTemplate?.content?.policy_groups || []).map((p) => p.tag).filter(Boolean),
  );

  let directOutbound = $derived(
    store.selectedTemplate?.content?.policy_groups?.find((o) => o?.type === 'direct'),
  );

  let availableBaseOutboundTags = $derived(
    (store.selectedTemplate?.content?.policy_groups || [])
      .filter((o) => o?.type === 'direct')
      .map((o) => o.tag)
      .filter(Boolean),
  );

  let policyCandidateOptions = $derived([
    ...(directOutbound?.tag
      ? [{ value: directOutbound.tag, label: directOutbound.tag, type: 'direct' }]
      : []),
    ...availableNodeGroupTags.map((tag) => ({ value: tag, label: tag, type: 'node_group' })),
  ]);

  let availableRouteOutboundTags = $derived(
    Array.from(new Set([...availablePolicyGroupTags, ...availableBaseOutboundTags])),
  );

  let allOutboundTags = $derived(
    Array.from(
      new Set([
        ...availablePolicyGroupTags,
        ...availableNodeGroupTags,
        ...availableBaseOutboundTags,
      ]),
    ),
  );

  let endpointTags = $derived(
    (store.selectedTemplate?.content?.endpoints || []).map((ep) => ep?.tag).filter(Boolean),
  );

  let dnsServerTags = $derived(
    (store.selectedTemplate?.content?.dns?.servers || [])
      .map((server) => server?.tag)
      .filter(Boolean),
  );

  async function handleCreateTemplate() {
    creating = true;
    saveError = '';
    try {
      const created = await store.createTemplate({
        name: `新配置模板 ${store.templates.length + 1}`,
        description: '新建的自定义配置模板',
        select: true,
      });
      if (created?.id) {
        selectTemplate(created.id);
      }
    } catch (err) {
      saveError = err.message || String(err);
    } finally {
      creating = false;
    }
  }

  async function handleCloneTemplate(tpl) {
    if (!tpl) return;
    creating = true;
    saveError = '';
    try {
      await store.createTemplate({
        name: `${tpl.name || '配置模板'} (副本)`,
        description: tpl.description || '基于现有模板克隆',
        content: tpl.content ? JSON.parse(JSON.stringify(tpl.content)) : undefined,
        select: false,
      });
    } catch (err) {
      saveError = err.message || String(err);
    } finally {
      creating = false;
    }
  }

  async function handleDeleteTemplate(id, name) {
    const boundProfiles = findProfilesUsingTemplate(id, store.profiles);
    const impacts =
      boundProfiles.length > 0
        ? {
            title: `被以下 ${boundProfiles.length} 个订阅引用`,
            items: boundProfiles.map((p) => p.name),
            warning: '删除后这些订阅将失去模板配置！',
          }
        : null;
    const ok = await store.confirm({
      title: '删除配置模板',
      message: `确定删除配置模板「${name || '此模板'}」吗？此操作不可撤销。`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    saveError = '';
    try {
      await store.removeTemplate(id);
    } catch (err) {
      saveError = err.message || String(err);
    }
  }

  function applyLegacyRuleSetMigration() {
    const tpl = store.selectedTemplate;
    if (!tpl?.content) return;
    const migrated = migrateLegacyRuleSets(tpl.content);
    if (JSON.stringify(migrated) === JSON.stringify(tpl.content)) return;
    tpl.content = migrated;
    if (store.isAuthenticated && store.templatesLoaded) store.noteProgrammaticRewrite(tpl.id);
  }

  let allDefinedRuleTags = $derived(definedRuleTags(store.selectedTemplate?.content));
  let referencedRuleTagSet = $derived(new Set(referencedRuleTags(store.selectedTemplate?.content)));
  let collidingRuleTagSet = $derived(new Set(collidingRuleTags(store.selectedTemplate?.content)));

  function addPolicyGroup() {
    const tpl = store.selectedTemplate;
    if (!tpl.content.policy_groups) tpl.content.policy_groups = [];
    const firstCand = availableNodeGroupTags[0] || directOutbound?.tag || '直连';
    tpl.content.policy_groups.push({
      tag: '新策略组 ' + (userPolicyGroups.length + 1),
      type: 'selector',
      outbounds: [firstCand],
      default: firstCand,
    });
    triggerUpdate();
  }

  function movePolicyGroupItem(fromIndex, toIndex) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content) return;
    tpl.content = moveUserPolicyGroup(tpl.content, fromIndex, toIndex);
    triggerUpdate();
  }

  async function removePolicyGroup(targetPg) {
    const tpl = store.selectedTemplate;
    const refs = findRulesUsingPolicyGroup(targetPg?.tag, tpl?.content);
    const impacts =
      refs.length > 0
        ? {
            title: '正被以下规则/链路引用',
            items: refs,
            warning: '删除后可能导致这些分流规则失效！',
          }
        : null;
    const ok = await store.confirm({
      title: '删除出站策略组',
      message: `确定删除出站策略组「${targetPg?.tag || '此策略组'}」吗？`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    if (tpl.content.policy_groups) {
      const idx = tpl.content.policy_groups.indexOf(targetPg);
      if (idx !== -1) {
        tpl.content.policy_groups.splice(idx, 1);
        triggerUpdate();
      }
    }
  }

  function handlePolicyGroupOutboundsChange(pg) {
    if (pg.default && (!pg.outbounds || !pg.outbounds.includes(pg.default))) {
      pg.default = pg.outbounds?.[0] || '';
    }
    triggerUpdate();
  }

  function moveNodeGroupItem(fromIdx, toIdx) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content) return;
    tpl.content = moveNodeGroup(tpl.content, fromIdx, toIdx);
    triggerUpdate();
  }

  function addNodeGroup() {
    const tpl = store.selectedTemplate;
    if (!tpl.content.node_groups) tpl.content.node_groups = [];
    const newIdx = tpl.content.node_groups.length;
    const item = {
      tag: '新节点分组 ' + (newIdx + 1),
      type: 'urltest',
      outbounds: ['{.*}'],
    };
    tpl.content.node_groups.push(item);
    triggerUpdate();
    return tpl.content.node_groups[newIdx];
  }

  async function removeNodeGroup(idx) {
    const tpl = store.selectedTemplate;
    const group = tpl?.content?.node_groups?.[idx];
    const parentGroups = findPolicyGroupsUsingNodeGroup(group?.tag, tpl?.content);
    const impacts =
      parentGroups.length > 0
        ? {
            title: `被以下 ${parentGroups.length} 个出站策略组包含`,
            items: parentGroups,
            warning: '删除后这些策略组中将失去该节点分组！',
          }
        : null;
    const ok = await store.confirm({
      title: '删除节点分组',
      message: `确定删除节点分组「${group?.tag || '此分组'}」吗？`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    if (tpl.content.node_groups) {
      tpl.content.node_groups.splice(idx, 1);
      triggerUpdate();
    }
  }

  function updateNodeGroupPattern(ngIdx, rawInput) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content?.node_groups?.[ngIdx]) return;
    tpl.content = writeNodeGroupPattern(tpl.content, ngIdx, rawInput);
    triggerUpdate();
  }

  function commitDns(nextDns) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (!tpl.content) tpl.content = {};
    tpl.content.dns = nextDns;
    triggerUpdate();
  }

  function commitRoute(nextRoute) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (!tpl.content) tpl.content = {};
    tpl.content.route = nextRoute;
    triggerUpdate();
  }

  function commitInbounds(nextInbounds) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (!tpl.content) tpl.content = {};
    tpl.content.inbounds = nextInbounds;
    triggerUpdate();
  }

  function commitEndpoints(nextEndpoints) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (!tpl.content) tpl.content = {};
    tpl.content.endpoints = nextEndpoints;
    triggerUpdate();
  }

  function commitLog(nextLog) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (!tpl.content) tpl.content = {};
    const content = { ...tpl.content };
    if (nextLog == null) delete content.log;
    else content.log = nextLog;
    tpl.content = content;
    triggerUpdate();
  }

  function commitExperimental(nextExperimental) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (!tpl.content) tpl.content = {};
    const content = { ...tpl.content };
    if (nextExperimental == null) delete content.experimental;
    else content.experimental = nextExperimental;
    tpl.content = content;
    triggerUpdate();
  }
</script>

<div class="space-y-4">
  {#if saveError || store.templateSaveError}
    <div
      aria-live="polite"
      class="p-2.5 bg-rose-950/60 border border-rose-800/60 rounded text-xs text-rose-300 flex items-center gap-2"
    >
      <AlertCircle size={14} class="shrink-0" aria-hidden="true" />
      <span>{saveError || store.templateSaveError}</span>
    </div>
  {/if}

  {#if !store.selectedTemplate}
    {#if store.selectedTemplateId}
      {#if store.isAuthenticated && !store.templatesLoaded}
        <div
          class="bg-slate-900/90 border border-slate-800 rounded-lg p-8 text-center text-xs text-slate-400 font-mono"
        >
          正在加载配置模板…
        </div>
      {:else}
        <div class="bg-slate-900/90 border border-slate-800 rounded-lg p-8 text-center space-y-3">
          <FileCode2 size={28} class="mx-auto text-slate-400" aria-hidden="true" />
          <h1 class="text-sm font-semibold text-slate-100">未找到对应的配置模板</h1>
          <p class="text-xs text-slate-400">该模板可能已被删除或链接无效。</p>
          <button
            type="button"
            onclick={() => selectTemplate(null)}
            class="btn btn-secondary inline-flex items-center gap-1.5"
          >
            <ArrowLeft size={13} aria-hidden="true" />
            <span>返回模板列表</span>
          </button>
        </div>
      {/if}
    {:else}
      <TemplateCardGrid
        templates={store.templates}
        profiles={store.profiles}
        {creating}
        isDirty={(id) => store.isTemplateDirty(id)}
        isStale={(id) => store.isTemplateStale(id)}
        isMissing={(id) => store.isTemplateMissing(id)}
        onCreateTemplate={handleCreateTemplate}
        onSelectTemplate={selectTemplate}
        onCloneTemplate={handleCloneTemplate}
        onDeleteTemplate={handleDeleteTemplate}
      />
    {/if}
  {:else}
    <div class="space-y-4">
      <div class="flex items-center justify-between gap-3">
        <button
          type="button"
          onclick={() => selectTemplate(null)}
          class="text-xs text-slate-400 hover:text-slate-100 transition-colors flex items-center gap-1.5 py-1 px-2 rounded hover:bg-slate-800/60 -ml-2 cursor-pointer"
        >
          <ArrowLeft size={14} aria-hidden="true" />
          <span>返回模板列表</span>
        </button>
      </div>

      <div class="bg-slate-900/90 border border-slate-800 rounded-lg p-3.5 space-y-3">
        <h1 class="sr-only">编辑配置模板：{store.selectedTemplate.name || '未命名模板'}</h1>
        <div class="flex flex-col md:flex-row md:items-start md:justify-between gap-3">
          <div class="min-w-0 flex-1 space-y-1.5">
            <input
              type="text"
              name="templateName"
              autocomplete="off"
              bind:value={store.selectedTemplate.name}
              oninput={triggerUpdate}
              aria-label="模板名称"
              placeholder="模板名称…"
              class="field w-full px-2.5 py-1 text-base font-semibold"
            />
            <input
              type="text"
              name="templateDescription"
              autocomplete="off"
              bind:value={store.selectedTemplate.description}
              oninput={triggerUpdate}
              aria-label="用途说明"
              placeholder="用途说明…"
              class="field w-full px-2.5 py-1 text-xs text-slate-300"
            />
          </div>

          <div class="flex flex-wrap items-center gap-2 shrink-0 md:self-center">
            <span aria-live="polite" class="inline-flex items-center gap-1">
              {#if currentDraft.dirty}
                <span class="text-xs text-amber-300 font-mono">● 未保存</span>
              {:else if savedNotice}
                <span class="text-xs text-emerald-400 flex items-center gap-1 font-mono">
                  <Check size={13} aria-hidden="true" /> 已保存
                </span>
              {/if}
            </span>
            {#if currentDraft.stale}
              <span class="text-xs text-amber-200">服务器上的模板已更新</span>
            {/if}
            {#if currentDraft.missing}
              <span class="text-xs text-rose-300">模板已不在服务器上</span>
            {/if}
            {#if store.isAuthenticated}
              <button
                type="button"
                onclick={handleSaveTemplate}
                disabled={!currentDraft.dirty || currentDraft.stale || saving || discarding}
                class="btn btn-primary"
              >
                {saving ? '保存中…' : '保存'}
              </button>
              {#if currentDraft.dirty}
                <button
                  type="button"
                  onclick={handleDiscardTemplate}
                  disabled={saving || discarding}
                  class="btn btn-secondary"
                >
                  放弃
                </button>
              {/if}
              {#if currentDraft.dirty && currentDraft.stale && !currentDraft.missing}
                <button
                  type="button"
                  onclick={handleForceSave}
                  disabled={saving || discarding}
                  class="btn btn-secondary btn-warning"
                >
                  强制保存
                </button>
              {/if}
            {/if}
          </div>
        </div>
      </div>

      <div class="space-y-3">
        <div
          class="flex items-center gap-1.5 bg-slate-900/60 p-1 rounded-lg border border-slate-800 text-xs overflow-x-auto no-scrollbar"
          role="tablist"
          aria-label="模板分区"
        >
          <button
            id="template-tab-node_groups"
            type="button"
            role="tab"
            aria-controls="template-tabpanel"
            aria-selected={currentSubTab === 'node_groups'}
            aria-label="节点分组，{store.selectedTemplate.content?.node_groups?.length || 0} 项"
            onclick={() => switchSubTab('node_groups')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'node_groups'
              ? 'bg-slate-800 text-slate-200 border border-slate-700/60'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            <Layers size={13} aria-hidden="true" />
            <span>节点分组</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-950 px-1 rounded"
              aria-hidden="true">{store.selectedTemplate.content?.node_groups?.length || 0}</span
            >
          </button>

          <button
            id="template-tab-policy_groups"
            type="button"
            role="tab"
            aria-controls="template-tabpanel"
            aria-selected={currentSubTab === 'policy_groups'}
            aria-label="出站策略组，{userPolicyGroups.length} 项"
            onclick={() => switchSubTab('policy_groups')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'policy_groups'
              ? 'bg-slate-800 text-slate-200 border border-slate-700/60'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            <Sparkles size={13} aria-hidden="true" />
            <span>出站策略组</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-950 px-1 rounded"
              aria-hidden="true">{userPolicyGroups.length}</span
            >
          </button>

          <button
            id="template-tab-rule_sets"
            type="button"
            role="tab"
            aria-controls="template-tabpanel"
            aria-selected={currentSubTab === 'rule_sets'}
            aria-label="规则集，{allDefinedRuleTags.length} 项"
            onclick={() => switchSubTab('rule_sets')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'rule_sets'
              ? 'bg-slate-800 text-slate-200 border border-slate-700/60'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            <Bookmark size={13} aria-hidden="true" />
            <span>规则集</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-950 px-1 rounded"
              aria-hidden="true">{allDefinedRuleTags.length}</span
            >
          </button>

          <button
            id="template-tab-dns"
            type="button"
            role="tab"
            aria-controls="template-tabpanel"
            aria-selected={currentSubTab === 'dns'}
            aria-label="DNS 服务器与分流，{store.selectedTemplate.content?.dns?.servers?.length ||
              0} 项"
            onclick={() => switchSubTab('dns')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'dns'
              ? 'bg-slate-800 text-slate-200 border border-slate-700/60'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            <Radio size={13} aria-hidden="true" />
            <span>DNS 服务器与分流</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-950 px-1 rounded"
              aria-hidden="true">{store.selectedTemplate.content?.dns?.servers?.length || 0}</span
            >
          </button>

          <button
            id="template-tab-route"
            type="button"
            role="tab"
            aria-controls="template-tabpanel"
            aria-selected={currentSubTab === 'route'}
            aria-label="路由分流规则，{store.selectedTemplate.content?.route?.rules?.length ||
              0} 项"
            onclick={() => switchSubTab('route')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'route'
              ? 'bg-slate-800 text-slate-200 border border-slate-700/60'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            <Layers size={13} aria-hidden="true" />
            <span>路由分流规则</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-950 px-1 rounded"
              aria-hidden="true">{store.selectedTemplate.content?.route?.rules?.length || 0}</span
            >
          </button>

          <button
            id="template-tab-inbounds"
            type="button"
            role="tab"
            aria-controls="template-tabpanel"
            aria-selected={currentSubTab === 'inbounds'}
            aria-label="入站与端点，{(store.selectedTemplate.content?.inbounds?.length || 0) +
              (store.selectedTemplate.content?.endpoints?.length || 0)} 项"
            onclick={() => switchSubTab('inbounds')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'inbounds'
              ? 'bg-slate-800 text-slate-200 border border-slate-700/60'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            <Cable size={13} aria-hidden="true" />
            <span>入站与端点</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-950 px-1 rounded"
              aria-hidden="true"
            >
              {(store.selectedTemplate.content?.inbounds?.length || 0) +
                (store.selectedTemplate.content?.endpoints?.length || 0)}
            </span>
          </button>

          <button
            id="template-tab-experimental"
            type="button"
            role="tab"
            aria-controls="template-tabpanel"
            aria-selected={currentSubTab === 'experimental'}
            aria-label="其他"
            onclick={() => switchSubTab('experimental')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'experimental'
              ? 'bg-slate-800 text-slate-200 border border-slate-700/60'
              : 'text-slate-400 hover:text-slate-200'}"
          >
            <SlidersHorizontal size={13} aria-hidden="true" />
            <span>其他</span>
          </button>
        </div>

        <div id="template-tabpanel" role="tabpanel" aria-labelledby="template-tab-{currentSubTab}">
          {#if currentSubTab === 'node_groups'}
            <NodeGroupsEditor
              nodeGroups={store.selectedTemplate.content?.node_groups || []}
              {allAvailableTags}
              onAdd={addNodeGroup}
              onUpdate={triggerUpdate}
              onRemove={removeNodeGroup}
              onMove={moveNodeGroupItem}
              onUpdatePattern={updateNodeGroupPattern}
            />
          {/if}

          {#if currentSubTab === 'policy_groups'}
            <PolicyGroupsEditor
              {directOutbound}
              {userPolicyGroups}
              {policyCandidateOptions}
              onAdd={addPolicyGroup}
              onMove={movePolicyGroupItem}
              onRemove={removePolicyGroup}
              onOutboundsChange={handlePolicyGroupOutboundsChange}
              onUpdate={triggerUpdate}
            />
          {/if}

          {#if currentSubTab === 'rule_sets'}
            <RuleSetsEditor
              bind:content={store.selectedTemplate.content}
              outboundTags={allOutboundTags}
              {referencedRuleTagSet}
              {collidingRuleTagSet}
              onChange={triggerUpdate}
            />
          {/if}

          {#if currentSubTab === 'route'}
            <RouteRules
              route={store.selectedTemplate.content?.route}
              policyTags={availablePolicyGroupTags}
              nodeGroupTags={availableNodeGroupTags}
              {endpointTags}
              ruleTags={allDefinedRuleTags}
              {dnsServerTags}
              onCommit={commitRoute}
            />
          {/if}

          {#if currentSubTab === 'dns'}
            <DnsEditor
              dns={store.selectedTemplate.content?.dns}
              outboundTags={availableRouteOutboundTags}
              ruleTags={allDefinedRuleTags}
              onCommit={commitDns}
            />
          {/if}

          {#if currentSubTab === 'inbounds'}
            <InboundEditor
              inbounds={store.selectedTemplate.content?.inbounds}
              endpoints={store.selectedTemplate.content?.endpoints}
              onCommitInbounds={commitInbounds}
              onCommitEndpoints={commitEndpoints}
            />
          {/if}

          {#if currentSubTab === 'experimental'}
            <ExperimentalEditor
              log={store.selectedTemplate.content?.log}
              experimental={store.selectedTemplate.content?.experimental}
              onCommitLog={commitLog}
              onCommitExperimental={commitExperimental}
            />
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>
