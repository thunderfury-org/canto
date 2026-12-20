<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import SkeletonBlock from '../components/SkeletonBlock.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import { getEffectiveNodes } from '../data/sourceDraft.js';
  import {
    TAG_NAMESPACES,
    addNodeGroup,
    addPolicyGroup,
    collidingRuleTags,
    countNamespaceTag,
    definedRuleTags,
    findProfilesUsingTemplate,
    findReferencesToOutbound,
    findRulesUsingPolicyGroup,
    moveNodeGroup,
    moveUserPolicyGroup,
    normalizeTemplateContent,
    referencedRuleTags,
    removeNodeGroup,
    removePolicyGroup as removePolicyGroupDoc,
    renameTemplateTag,
    rewriteTagReferences,
    updateNodeGroupField,
    updatePolicyGroupField,
    validateTagRename,
    validateTemplateContentLocal,
    writeNodeGroupPattern,
  } from '../data/templateDocument.js';
  import {
    baseTemplateOf,
    beginModuleOverride,
    clearModuleOverride,
    findDerivedTemplates,
    isDerivedTemplate,
    isReadOnlyInheritedSubTab,
    normalizeOverlay,
    overriddenModuleMap,
    setModuleOverride,
    synthesizeTemplateContent,
  } from '../data/templateOverlay.js';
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
  import Eye from 'lucide-svelte/icons/eye';
  import SlidersHorizontal from 'lucide-svelte/icons/sliders-horizontal';
  import X from 'lucide-svelte/icons/x';
  import GitBranch from 'lucide-svelte/icons/git-branch';
  import GitBranchPlus from 'lucide-svelte/icons/git-branch-plus';
  import Unlink from 'lucide-svelte/icons/unlink';
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import Lock from 'lucide-svelte/icons/lock';

  let currentSubTab = $derived(store.templateSubTab);
  let selectedTpl = $derived(store.selectedTemplate);
  let isDerived = $derived(isDerivedTemplate(selectedTpl));
  let baseTemplate = $derived(isDerived ? baseTemplateOf(selectedTpl, store.templates) : null);
  let derivedChildren = $derived(
    selectedTpl && !isDerived ? findDerivedTemplates(selectedTpl.id, store.templates) : [],
  );
  let normalizedOverlay = $derived(normalizeOverlay(selectedTpl?.overlay));
  let overriddenModuleFlags = $derived(overriddenModuleMap(normalizedOverlay));
  let isInheritedReadOnlyTab = $derived(isReadOnlyInheritedSubTab(selectedTpl, currentSubTab));
  let saveError = $state('');
  let creating = $state(false);
  let saving = $state(false);
  let discarding = $state(false);
  let savedNotice = $state(false);
  let previewOpen = $state(false);
  let previewDialogEl = $state(null);
  let prevPreviewFocus = null;
  let previewSourceIds = $state([]);
  let previewCheck = $state(true);
  let previewLoading = $state(false);
  let previewError = $state('');
  let previewResult = $state(null);
  let ruleSetInlineErrors = $state([]);
  let renameNotice = $state('');
  let renameNoticeTimer = null;

  function clearRenameNotice() {
    renameNotice = '';
    if (renameNoticeTimer) {
      clearTimeout(renameNoticeTimer);
      renameNoticeTimer = null;
    }
  }

  function showRenameNotice(res) {
    if (!res || !res.updatedCount || res.updatedCount <= 0) return;
    clearRenameNotice();
    renameNotice = `已将「${res.oldTag}」重命名为「${res.nextTag}」，同步更新 ${res.updatedCount} 处引用`;
    renameNoticeTimer = setTimeout(() => {
      renameNotice = '';
      renameNoticeTimer = null;
    }, 4000);
  }

  $effect(() => {
    return () => {
      if (renameNoticeTimer) {
        clearTimeout(renameNoticeTimer);
        renameNoticeTimer = null;
      }
    };
  });

  $effect(() => {
    if (previewOpen) {
      prevPreviewFocus = document.activeElement;
      if (
        previewDialogEl &&
        typeof previewDialogEl.showModal === 'function' &&
        !previewDialogEl.open
      ) {
        previewDialogEl.showModal();
      }
    } else {
      if (previewDialogEl && typeof previewDialogEl.close === 'function' && previewDialogEl.open) {
        previewDialogEl.close();
      }
      if (
        prevPreviewFocus &&
        'focus' in prevPreviewFocus &&
        typeof prevPreviewFocus.focus === 'function'
      ) {
        try {
          prevPreviewFocus.focus();
        } catch {}
        prevPreviewFocus = null;
      }
    }
  });

  function selectTemplate(id) {
    if (id === store.selectedTemplateId) return;
    store.templateSaveError = '';
    saveError = '';
    savedNotice = false;
    clearRenameNotice();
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
    store.templateSubTab = subTab;
  }

  $effect(() => {
    const tpl = store.selectedTemplate;
    const loaded = store.templatesLoaded;
    if (!tpl || !tpl.content || isDerivedTemplate(tpl)) return;
    const normalized = normalizeTemplateContent(tpl.content);
    const changed = JSON.stringify(normalized) !== JSON.stringify(tpl.content);
    if (changed) tpl.content = normalized;
    if (changed && store.isAuthenticated && loaded) store.noteProgrammaticRewrite(tpl.id);
  });

  onMount(() => {
    if (store.isAuthenticated) {
      store.loadTemplates();
    }
  });

  function showSavedNotice(notifyToast = false) {
    savedNotice = true;
    if (notifyToast) store.notify('配置模板已保存');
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
    showSavedNotice(false);
  }

  let localErrors = $derived([
    ...(store.selectedTemplate?.content
      ? validateTemplateContentLocal(store.selectedTemplate.content)
      : []),
    ...ruleSetInlineErrors,
  ]);

  async function handleSaveTemplate() {
    if (localErrors.length > 0) {
      saveError = localErrors[0];
      return;
    }
    saving = true;
    saveError = '';
    const ok = await store.saveTemplate(store.selectedTemplateId);
    saving = false;
    if (ok) showSavedNotice(true);
  }

  async function handleDiscardTemplate() {
    discarding = true;
    saveError = '';
    savedNotice = false;
    clearRenameNotice();
    await store.discardTemplate(store.selectedTemplateId);
    discarding = false;
  }

  async function handleForceSave() {
    if (localErrors.length > 0) {
      saveError = localErrors[0];
      return;
    }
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

  function openPreviewModal() {
    previewSourceIds = store.sources.map((s) => s.id);
    previewError = '';
    previewResult = null;
    previewOpen = true;
    runPreview();
  }

  function togglePreviewSource(id) {
    if (previewSourceIds.includes(id)) {
      previewSourceIds = previewSourceIds.filter((item) => item !== id);
    } else {
      previewSourceIds = [...previewSourceIds, id];
    }
  }

  async function runPreview() {
    const id = store.selectedTemplateId;
    if (!id) return;
    previewLoading = true;
    previewError = '';
    try {
      previewResult = await store.previewTemplate(id, previewSourceIds, { check: previewCheck });
    } catch (err) {
      previewError = err.message || String(err);
    } finally {
      previewLoading = false;
    }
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

  let directOutbounds = $derived(
    (store.selectedTemplate?.content?.policy_groups || []).filter((o) => o?.type === 'direct'),
  );

  let availableBaseOutboundTags = $derived(directOutbounds.map((o) => o.tag).filter(Boolean));

  let endpointTags = $derived(
    (store.selectedTemplate?.content?.endpoints || []).map((ep) => ep?.tag).filter(Boolean),
  );

  let policyTagCollisions = $derived.by(() => {
    const counts = new Map();
    for (const tag of [...availablePolicyGroupTags, ...availableNodeGroupTags, ...endpointTags]) {
      counts.set(tag, (counts.get(tag) || 0) + 1);
    }
    return [...counts.entries()].filter(([, n]) => n > 1).map(([tag]) => tag);
  });

  let policyCandidateOptions = $derived([
    ...directOutbounds
      .filter((d) => d?.tag)
      .map((d) => ({ value: d.tag, label: d.tag, type: 'direct' })),
    ...availableNodeGroupTags.map((tag) => ({ value: tag, label: tag, type: 'node_group' })),
    ...endpointTags.map((tag) => ({ value: tag, label: tag, type: 'endpoint' })),
  ]);

  let availableRouteOutboundTags = $derived(
    Array.from(
      new Set([
        ...availablePolicyGroupTags,
        ...availableNodeGroupTags,
        ...availableBaseOutboundTags,
        ...endpointTags,
      ]),
    ),
  );

  let allOutboundTags = $derived(availableRouteOutboundTags);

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

  let allDefinedRuleTags = $derived(definedRuleTags(store.selectedTemplate?.content));
  let referencedRuleTagSet = $derived(new Set(referencedRuleTags(store.selectedTemplate?.content)));
  let collidingRuleTagSet = $derived(new Set(collidingRuleTags(store.selectedTemplate?.content)));

  function handleAddPolicyGroup() {
    const tpl = store.selectedTemplate;
    if (!tpl?.content) return;
    tpl.content = addPolicyGroup(tpl.content);
    triggerUpdate();
  }

  function handleUpdatePolicyGroupField(targetPg, patch) {
    const tpl = store.selectedTemplate;
    const idx = tpl?.content?.policy_groups?.indexOf(targetPg) ?? -1;
    if (idx === -1) return;
    tpl.content = updatePolicyGroupField(tpl.content, idx, patch);
    triggerUpdate();
  }

  function validatePolicyGroupTag(targetPg, nextTag) {
    const tpl = store.selectedTemplate;
    const idx = tpl?.content?.policy_groups?.indexOf(targetPg) ?? -1;
    if (idx === -1) return { ok: true, error: '' };
    return validateTagRename(tpl.content, {
      namespace: TAG_NAMESPACES.OUTBOUND,
      section: 'policy_groups',
      index: idx,
      nextTag,
    });
  }

  function handleRenamePolicyGroup(targetPg, nextTag) {
    const tpl = store.selectedTemplate;
    const idx = tpl?.content?.policy_groups?.indexOf(targetPg) ?? -1;
    if (idx === -1) return { ok: false, error: '目标策略组不存在' };
    const res = renameTemplateTag(tpl.content, {
      namespace: TAG_NAMESPACES.OUTBOUND,
      section: 'policy_groups',
      index: idx,
      nextTag,
    });
    if (!res.ok) return res;
    if (res.changed) {
      tpl.content = res.content;
      triggerUpdate();
      showRenameNotice(res);
    }
    return res;
  }

  function movePolicyGroupItem(fromIndex, toIndex) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content) return;
    tpl.content = moveUserPolicyGroup(tpl.content, fromIndex, toIndex);
    triggerUpdate();
  }

  async function handleRemovePolicyGroup(targetPg) {
    const tpl = store.selectedTemplate;
    if (targetPg?.type === 'direct' && directOutbounds.length <= 1) return;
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
    const idx = tpl?.content?.policy_groups?.indexOf(targetPg) ?? -1;
    if (idx !== -1) {
      tpl.content = removePolicyGroupDoc(tpl.content, idx);
      triggerUpdate();
    }
  }

  function handlePolicyGroupOutboundsChange(pg, nextSelected) {
    const nextOutbounds = Array.isArray(nextSelected)
      ? nextSelected
      : Array.isArray(pg?.outbounds)
        ? pg.outbounds
        : [];
    const nextDefault =
      pg?.default && !nextOutbounds.includes(pg.default)
        ? nextOutbounds[0] || ''
        : pg?.default || '';
    handleUpdatePolicyGroupField(pg, {
      outbounds: nextOutbounds,
      ...(pg?.type !== 'urltest' ? { default: nextDefault } : {}),
    });
  }

  function moveNodeGroupItem(fromIdx, toIdx) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content) return;
    tpl.content = moveNodeGroup(tpl.content, fromIdx, toIdx);
    triggerUpdate();
  }

  function handleAddNodeGroup() {
    const tpl = store.selectedTemplate;
    if (!tpl?.content) return null;
    tpl.content = addNodeGroup(tpl.content);
    triggerUpdate();
    const groups = tpl.content.node_groups || [];
    return groups[groups.length - 1] || null;
  }

  function handleUpdateNodeGroupField(idx, patch) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content?.node_groups?.[idx]) return;
    tpl.content = updateNodeGroupField(tpl.content, idx, patch);
    triggerUpdate();
  }

  function validateNodeGroupTag(idx, nextTag) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content?.node_groups?.[idx]) return { ok: true, error: '' };
    return validateTagRename(tpl.content, {
      namespace: TAG_NAMESPACES.OUTBOUND,
      section: 'node_groups',
      index: idx,
      nextTag,
    });
  }

  function handleRenameNodeGroup(idx, nextTag) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content?.node_groups?.[idx]) return { ok: false, error: '目标节点分组不存在' };
    const res = renameTemplateTag(tpl.content, {
      namespace: TAG_NAMESPACES.OUTBOUND,
      section: 'node_groups',
      index: idx,
      nextTag,
    });
    if (!res.ok) return res;
    if (res.changed) {
      tpl.content = res.content;
      triggerUpdate();
      showRenameNotice(res);
    }
    return res;
  }

  async function handleRemoveNodeGroup(idx) {
    const tpl = store.selectedTemplate;
    const group = tpl?.content?.node_groups?.[idx];
    const refs = findReferencesToOutbound(group?.tag, tpl?.content);
    const impacts =
      refs.length > 0
        ? {
            title: '正被以下策略与规则引用',
            items: refs,
            warning: '删除后这些引用将失效，保存前需手动修正！',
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
    if (tpl?.content?.node_groups) {
      tpl.content = removeNodeGroup(tpl.content, idx);
      triggerUpdate();
    }
  }

  function updateNodeGroupPattern(ngIdx, rawInput) {
    const tpl = store.selectedTemplate;
    if (!tpl?.content?.node_groups?.[ngIdx]) return;
    tpl.content = writeNodeGroupPattern(tpl.content, ngIdx, rawInput);
    triggerUpdate();
  }

  function applyDrawerRename(previousContent, nextContent, namespace, rename) {
    if (!rename?.oldTag || !rename?.nextTag || rename.oldTag === rename.nextTag) {
      return nextContent;
    }
    const oldOccurrences = countNamespaceTag(previousContent, namespace, rename.oldTag);
    if (oldOccurrences !== 1) return nextContent;
    const rewritten = rewriteTagReferences(nextContent, namespace, rename.oldTag, rename.nextTag);
    if (rewritten.updatedCount > 0) {
      showRenameNotice({
        oldTag: rename.oldTag,
        nextTag: rename.nextTag,
        updatedCount: rewritten.updatedCount,
      });
    }
    return rewritten.content;
  }

  async function handleDeriveTemplate(tpl) {
    if (!tpl || isDerivedTemplate(tpl)) return;
    creating = true;
    saveError = '';
    try {
      const created = await store.deriveTemplate(tpl, { select: true });
      if (created?.id) {
        selectTemplate(created.id);
        store.notify(`已从「${tpl.name || '基础模板'}」派生配置模板`);
      }
    } catch (err) {
      saveError = err.message || String(err);
    } finally {
      creating = false;
    }
  }

  async function handleDetachTemplate() {
    const tpl = store.selectedTemplate;
    if (!tpl || !isDerivedTemplate(tpl)) return;
    const baseName = baseTemplate?.name || tpl.baseTemplateId;
    const boundProfiles = findProfilesUsingTemplate(tpl.id, store.profiles);
    const ok = await store.confirm({
      title: '脱离继承并物化为独立模板',
      message: `确定将派生模板「${tpl.name || '此模板'}」从基础模板「${baseName}」脱离吗？`,
      impacts: {
        title: '脱离后的影响',
        items: [
          '当前所有继承字段与模块覆写将一次性展开写入独立模板文件',
          '此后基础模板的变更将不再自动同步到此模板',
          ...(boundProfiles.length > 0
            ? [`已绑定的 ${boundProfiles.length} 个订阅将保留原访问 Token 与全部内容`]
            : []),
        ],
      },
      tone: 'warning',
      confirmText: '确认脱离继承',
    });
    if (!ok) return;
    saving = true;
    saveError = '';
    const detached = await store.detachTemplate(tpl.id);
    saving = false;
    if (detached) {
      store.notify('已脱离继承并物化为独立配置模板');
    }
  }

  function handleToggleModuleOverride(key) {
    const tpl = store.selectedTemplate;
    if (!tpl || !isDerivedTemplate(tpl)) return;
    const baseContent = baseTemplate?.content ?? tpl.content ?? {};
    tpl.overlay = beginModuleOverride(tpl.overlay, baseContent, key);
    tpl.content = synthesizeTemplateContent(baseContent, tpl.overlay);
    triggerUpdate();
  }

  function handleRestoreModuleInherit(key) {
    const tpl = store.selectedTemplate;
    if (!tpl || !isDerivedTemplate(tpl)) return;
    const baseContent = baseTemplate?.content ?? tpl.content ?? {};
    tpl.overlay = clearModuleOverride(tpl.overlay, key);
    tpl.content = synthesizeTemplateContent(baseContent, tpl.overlay);
    triggerUpdate();
  }

  function applyWholeModuleCommit(key, nextValue) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (isDerivedTemplate(tpl)) {
      const baseContent = baseTemplate?.content ?? tpl.content ?? {};
      tpl.overlay = setModuleOverride(tpl.overlay, key, nextValue);
      tpl.content = synthesizeTemplateContent(baseContent, tpl.overlay);
      triggerUpdate();
      return;
    }
    if (!tpl.content) tpl.content = {};
    const content = { ...tpl.content };
    if (nextValue == null) delete content[key];
    else content[key] = nextValue;
    tpl.content = content;
    triggerUpdate();
  }

  function commitOverlay(nextOverlay) {
    const tpl = store.selectedTemplate;
    if (!tpl || !isDerivedTemplate(tpl)) return;
    const baseContent = baseTemplate?.content ?? tpl.content ?? {};
    tpl.overlay = normalizeOverlay(nextOverlay);
    tpl.content = synthesizeTemplateContent(baseContent, tpl.overlay);
    triggerUpdate();
  }

  function commitDns(nextDns, rename = null) {
    const tpl = store.selectedTemplate;
    if (!tpl || isDerivedTemplate(tpl)) return;
    const prev = tpl.content || {};
    const draftContent = { ...prev, dns: nextDns };
    tpl.content = applyDrawerRename(prev, draftContent, TAG_NAMESPACES.DNS_SERVER, rename);
    triggerUpdate();
  }

  function commitRoute(nextRoute) {
    const tpl = store.selectedTemplate;
    if (!tpl || isDerivedTemplate(tpl)) return;
    if (!tpl.content) tpl.content = {};
    tpl.content.route = nextRoute;
    triggerUpdate();
  }

  function commitInbounds(nextInbounds, rename = null) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (isDerivedTemplate(tpl)) {
      applyWholeModuleCommit('inbounds', Array.isArray(nextInbounds) ? nextInbounds : []);
      return;
    }
    const prev = tpl.content || {};
    const draftContent = { ...prev, inbounds: nextInbounds };
    tpl.content = applyDrawerRename(prev, draftContent, TAG_NAMESPACES.INBOUND, rename);
    triggerUpdate();
  }

  function commitEndpoints(nextEndpoints, rename = null) {
    const tpl = store.selectedTemplate;
    if (!tpl) return;
    if (isDerivedTemplate(tpl)) {
      applyWholeModuleCommit('endpoints', Array.isArray(nextEndpoints) ? nextEndpoints : []);
      return;
    }
    const prev = tpl.content || {};
    const draftContent = { ...prev, endpoints: nextEndpoints };
    tpl.content = applyDrawerRename(prev, draftContent, TAG_NAMESPACES.OUTBOUND, rename);
    triggerUpdate();
  }
</script>

<div class="space-y-4">
  {#if saveError || store.templateSaveError}
    <div
      aria-live="polite"
      class="p-2.5 bg-rose-50 border border-rose-200 rounded text-xs text-rose-700 flex items-center gap-2"
    >
      <AlertCircle size={14} class="shrink-0" aria-hidden="true" />
      <span>{saveError || store.templateSaveError}</span>
    </div>
  {/if}

  {#if !store.selectedTemplate}
    {#if store.selectedTemplateId}
      {#if store.isAuthenticated && !store.templatesLoaded}
        <SkeletonBlock variant="page" rows={3} />
      {:else}
        <EmptyState
          icon={FileCode2}
          title="未找到对应的配置模板"
          description="该模板可能已被删除或链接无效。"
          actionLabel="返回模板列表"
          actionVariant="secondary"
          onAction={() => selectTemplate(null)}
        />
      {/if}
    {:else if store.isAuthenticated && !store.templatesLoaded}
      <SkeletonBlock variant="page" rows={3} />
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
        onDeriveTemplate={handleDeriveTemplate}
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
          class="text-xs text-slate-500 hover:text-slate-900 transition-colors flex items-center gap-1.5 py-1 px-2 rounded hover:bg-slate-100 -ml-2 cursor-pointer"
        >
          <ArrowLeft size={14} aria-hidden="true" />
          <span>返回模板列表</span>
        </button>
      </div>

      <div class="bg-white border border-slate-200 rounded-lg p-3.5 space-y-3">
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
              class="field w-full px-2.5 py-1 text-xs text-slate-700"
            />
          </div>

          <div class="flex flex-wrap items-center gap-2 shrink-0 md:self-center">
            <span aria-live="polite" class="inline-flex items-center gap-1">
              {#if currentDraft.dirty}
                <span class="text-xs text-amber-700 font-mono">● 未保存</span>
              {:else if savedNotice}
                <span class="text-xs text-emerald-700 flex items-center gap-1 font-mono">
                  <Check size={13} aria-hidden="true" /> 已保存
                </span>
              {/if}
            </span>
            {#if currentDraft.stale}
              <span class="text-xs text-amber-700">服务器上的模板已更新</span>
            {/if}
            {#if currentDraft.missing}
              <span class="text-xs text-rose-700">模板已不在服务器上</span>
            {/if}
            {#if store.isAuthenticated}
              <button
                type="button"
                onclick={openPreviewModal}
                class="btn btn-secondary flex items-center gap-1"
              >
                <Eye size={13} aria-hidden="true" />
                <span>预览编译</span>
              </button>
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

        <div
          class="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-slate-200 text-xs"
        >
          {#if isDerived}
            <div class="flex flex-wrap items-center gap-2 min-w-0">
              <span
                class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-slate-100 border border-slate-200 text-slate-700 font-medium"
              >
                <GitBranch size={12} aria-hidden="true" />
                <span
                  >派生模板 · 派生自 {baseTemplate?.name ||
                    store.selectedTemplate.baseTemplateId}</span
                >
              </span>
              <span class="text-slate-500">
                支持整块覆写「入站与端点」「运行与高级」及「DNS/路由」局部覆写与增量叠加；其余分区只读继承
              </span>
            </div>
            <div class="flex flex-wrap items-center gap-2 shrink-0">
              {#if baseTemplate}
                <button
                  type="button"
                  onclick={() => selectTemplate(baseTemplate.id)}
                  class="btn btn-secondary"
                >
                  <ExternalLink size={13} aria-hidden="true" />
                  <span>查看基础模板</span>
                </button>
              {/if}
              <button
                type="button"
                onclick={handleDetachTemplate}
                disabled={saving || discarding}
                class="btn btn-secondary"
              >
                <Unlink size={13} aria-hidden="true" />
                <span>脱离继承</span>
              </button>
            </div>
          {:else}
            <div class="flex flex-wrap items-center gap-2 min-w-0">
              {#if derivedChildren.length > 0}
                <span
                  class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-brand-50 border border-brand-200 text-brand-700 font-medium"
                >
                  <GitBranch size={12} aria-hidden="true" />
                  <span>被 {derivedChildren.length} 个模板继承</span>
                </span>
              {:else}
                <span class="text-slate-500">
                  独立基础模板，可从此模板派生共享分流与节点的派生模板
                </span>
              {/if}
            </div>
            <button
              type="button"
              onclick={() => handleDeriveTemplate(store.selectedTemplate)}
              disabled={creating || saving || discarding}
              class="btn btn-secondary shrink-0"
            >
              <GitBranchPlus size={13} aria-hidden="true" />
              <span>从此模板派生</span>
            </button>
          {/if}
        </div>
      </div>

      {#if renameNotice}
        <div
          aria-live="polite"
          class="px-3 py-2 bg-emerald-50 border border-emerald-200 rounded text-xs text-emerald-700 flex items-center justify-between gap-2"
        >
          <div class="flex items-center gap-1.5 min-w-0">
            <Check size={13} class="shrink-0" aria-hidden="true" />
            <span class="truncate">{renameNotice}</span>
          </div>
          <button
            type="button"
            onclick={clearRenameNotice}
            class="text-emerald-700 hover:text-emerald-700 p-0.5 rounded shrink-0 cursor-pointer"
            aria-label="关闭同步提示"
          >
            <X size={12} aria-hidden="true" />
          </button>
        </div>
      {/if}

      {#if localErrors.length > 0}
        <div
          aria-live="polite"
          class="p-2.5 bg-amber-50 border border-amber-200 rounded text-xs text-amber-700 space-y-1"
        >
          <div class="font-semibold flex items-center gap-1.5">
            <AlertCircle size={13} class="shrink-0" aria-hidden="true" />
            <span>存在 {localErrors.length} 项配置校验问题，请修复后再保存：</span>
          </div>
          <ul class="list-disc pl-5 space-y-0.5 text-[11px] text-amber-700">
            {#each localErrors.slice(0, 5) as errMsg}
              <li>{errMsg}</li>
            {/each}
            {#if localErrors.length > 5}
              <li>…其余 {localErrors.length - 5} 项请逐一排查</li>
            {/if}
          </ul>
        </div>
      {/if}

      <div class="space-y-3">
        <div
          class="flex items-center gap-1.5 bg-white p-1 rounded-lg border border-slate-200 text-xs overflow-x-auto no-scrollbar"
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
              ? 'bg-brand-50 text-brand-700 border border-brand-200'
              : 'text-slate-500 hover:text-slate-800'}"
          >
            <Layers size={13} aria-hidden="true" />
            <span>节点分组</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-50 px-1 rounded"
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
              ? 'bg-brand-50 text-brand-700 border border-brand-200'
              : 'text-slate-500 hover:text-slate-800'}"
          >
            <Sparkles size={13} aria-hidden="true" />
            <span>出站策略组</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-50 px-1 rounded"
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
              ? 'bg-brand-50 text-brand-700 border border-brand-200'
              : 'text-slate-500 hover:text-slate-800'}"
          >
            <Bookmark size={13} aria-hidden="true" />
            <span>规则集</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-50 px-1 rounded"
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
              ? 'bg-brand-50 text-brand-700 border border-brand-200'
              : 'text-slate-500 hover:text-slate-800'}"
          >
            <Radio size={13} aria-hidden="true" />
            <span>DNS 服务器与分流</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-50 px-1 rounded"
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
              ? 'bg-brand-50 text-brand-700 border border-brand-200'
              : 'text-slate-500 hover:text-slate-800'}"
          >
            <Layers size={13} aria-hidden="true" />
            <span>路由分流规则</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-50 px-1 rounded"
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
              ? 'bg-brand-50 text-brand-700 border border-brand-200'
              : 'text-slate-500 hover:text-slate-800'}"
          >
            <Cable size={13} aria-hidden="true" />
            <span>入站与端点</span>
            <span
              class="font-mono tabular-nums text-slate-500 bg-slate-50 px-1 rounded"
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
            aria-label="运行与高级"
            onclick={() => switchSubTab('experimental')}
            class="flex items-center gap-1.5 px-3 py-1.5 rounded font-medium whitespace-nowrap shrink-0 transition-colors {currentSubTab ===
            'experimental'
              ? 'bg-slate-100 text-slate-800 border border-slate-300'
              : 'text-slate-500 hover:text-slate-800'}"
          >
            <SlidersHorizontal size={13} aria-hidden="true" />
            <span>运行与高级</span>
          </button>
        </div>

        <div
          id="template-tabpanel"
          role="tabpanel"
          aria-labelledby="template-tab-{currentSubTab}"
          class="space-y-3"
        >
          {#if isInheritedReadOnlyTab}
            <div
              class="rounded-lg border border-slate-200 bg-slate-50 p-3 flex flex-col sm:flex-row sm:items-center justify-between gap-2 text-xs text-slate-700"
            >
              <div class="flex items-center gap-2 min-w-0">
                <Lock size={14} class="text-slate-500 shrink-0" aria-hidden="true" />
                <span>
                  该分区当前只读并继承自基础模板「{baseTemplate?.name ||
                    store.selectedTemplate.baseTemplateId}」；可在「DNS
                  服务器与分流」「路由分流规则」进行局部覆写与增量叠加，或在「入站与端点」「运行与高级」整块覆写，如需修改此分区请编辑基础模板或先脱离继承。
                </span>
              </div>
              {#if baseTemplate}
                <button
                  type="button"
                  onclick={() => selectTemplate(baseTemplate.id)}
                  class="btn btn-secondary shrink-0"
                >
                  <ExternalLink size={13} aria-hidden="true" />
                  <span>查看基础模板</span>
                </button>
              {/if}
            </div>
          {/if}

          <fieldset disabled={isInheritedReadOnlyTab} class="min-w-0 border-0 p-0 m-0 space-y-3">
            {#if currentSubTab === 'node_groups'}
              <NodeGroupsEditor
                nodeGroups={store.selectedTemplate.content?.node_groups || []}
                {allAvailableTags}
                onAdd={handleAddNodeGroup}
                onUpdate={triggerUpdate}
                onUpdateField={handleUpdateNodeGroupField}
                validateTag={validateNodeGroupTag}
                onRenameTag={handleRenameNodeGroup}
                onRemove={handleRemoveNodeGroup}
                onMove={moveNodeGroupItem}
                onUpdatePattern={updateNodeGroupPattern}
              />
            {/if}

            {#if currentSubTab === 'policy_groups'}
              <PolicyGroupsEditor
                {directOutbounds}
                {userPolicyGroups}
                {policyCandidateOptions}
                collidingTags={policyTagCollisions}
                onAdd={handleAddPolicyGroup}
                onMove={movePolicyGroupItem}
                onRemove={handleRemovePolicyGroup}
                onRemoveDirect={handleRemovePolicyGroup}
                onOutboundsChange={handlePolicyGroupOutboundsChange}
                onUpdateField={handleUpdatePolicyGroupField}
                validateTag={validatePolicyGroupTag}
                onRenameTag={handleRenamePolicyGroup}
              />
            {/if}

            {#if currentSubTab === 'rule_sets'}
              <RuleSetsEditor
                bind:content={store.selectedTemplate.content}
                outboundTags={allOutboundTags}
                {referencedRuleTagSet}
                {collidingRuleTagSet}
                onChange={triggerUpdate}
                onRenameNotice={showRenameNotice}
                onInlineErrorsChange={(errs) => {
                  ruleSetInlineErrors = errs;
                }}
              />
            {/if}
          </fieldset>

          {#if currentSubTab === 'route'}
            <RouteRules
              route={store.selectedTemplate.content?.route}
              {isDerived}
              baseContent={baseTemplate?.content ?? store.selectedTemplate.content}
              overlay={normalizedOverlay}
              policyTags={availablePolicyGroupTags}
              nodeGroupTags={availableNodeGroupTags}
              {endpointTags}
              ruleTags={allDefinedRuleTags}
              {dnsServerTags}
              onCommit={commitRoute}
              onCommitOverlay={commitOverlay}
            />
          {/if}

          {#if currentSubTab === 'dns'}
            <DnsEditor
              dns={store.selectedTemplate.content?.dns}
              {isDerived}
              baseContent={baseTemplate?.content ?? store.selectedTemplate.content}
              overlay={normalizedOverlay}
              outboundTags={availableRouteOutboundTags}
              ruleTags={allDefinedRuleTags}
              templateContent={store.selectedTemplate.content}
              onCommit={commitDns}
              onCommitOverlay={commitOverlay}
            />
          {/if}

          {#if currentSubTab === 'inbounds'}
            <InboundEditor
              inbounds={store.selectedTemplate.content?.inbounds}
              endpoints={store.selectedTemplate.content?.endpoints}
              outboundTags={allOutboundTags}
              templateContent={store.selectedTemplate.content}
              {isDerived}
              inboundsOverridden={overriddenModuleFlags.inbounds}
              endpointsOverridden={overriddenModuleFlags.endpoints}
              onToggleOverride={handleToggleModuleOverride}
              onRestoreInherit={handleRestoreModuleInherit}
              onCommitInbounds={commitInbounds}
              onCommitEndpoints={commitEndpoints}
            />
          {/if}

          {#if currentSubTab === 'experimental'}
            <ExperimentalEditor
              log={store.selectedTemplate.content?.log}
              experimental={store.selectedTemplate.content?.experimental}
              ntp={store.selectedTemplate.content?.ntp}
              certificate={store.selectedTemplate.content?.certificate}
              services={store.selectedTemplate.content?.services}
              {isDerived}
              overriddenModules={overriddenModuleFlags}
              onToggleOverride={handleToggleModuleOverride}
              onRestoreInherit={handleRestoreModuleInherit}
              onCommitLog={(v) => applyWholeModuleCommit('log', v)}
              onCommitExperimental={(v) => applyWholeModuleCommit('experimental', v)}
              onCommitTopModule={applyWholeModuleCommit}
            />
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>

<dialog
  bind:this={previewDialogEl}
  oncancel={(e) => {
    e.preventDefault();
    previewOpen = false;
  }}
  onclick={(e) => {
    if (e.target === previewDialogEl) previewOpen = false;
  }}
  aria-label="预览编译结果"
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-4 text-slate-900 backdrop:bg-slate-900/35 open:flex open:items-center open:justify-center"
>
  {#if previewOpen}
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
          onclick={() => (previewOpen = false)}
          class="btn btn-secondary text-xs px-2 py-1"
          aria-label="关闭预览"
        >
          <X size={13} aria-hidden="true" />
          <span>关闭</span>
        </button>
      </div>

      <div class="p-4 space-y-3 overflow-y-auto flex-1 text-xs">
        {#if currentDraft.dirty}
          <div class="rounded border border-amber-200 bg-amber-50 px-3 py-2 text-amber-700">
            当前正在预览未保存草稿内容；如存在本地校验错误请先修复，持久化请点击页头「保存」。
          </div>
        {/if}

        <div class="rounded border border-slate-200 bg-slate-50 p-3 space-y-2">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="font-medium text-slate-700">选择节点源：</span>
            <label class="inline-flex items-center gap-1.5 text-slate-700 cursor-pointer">
              <input
                type="checkbox"
                bind:checked={previewCheck}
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
                  checked={previewSourceIds.includes(src.id)}
                  onchange={() => togglePreviewSource(src.id)}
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
              onclick={runPreview}
              disabled={previewLoading}
              class="btn btn-secondary"
            >
              {previewLoading ? '编译中…' : '重新编译预览'}
            </button>
          </div>
        </div>

        {#if previewError}
          <div class="rounded border border-rose-200 bg-rose-50 p-3 text-rose-700">
            预览失败：{previewError}
          </div>
        {/if}

        {#if previewResult}
          {#if previewResult.singBoxCheck}
            {@const check = previewResult.singBoxCheck}
            <div
              class="rounded border p-2.5 {check.available === false
                ? 'border-slate-300 bg-slate-50 text-slate-700'
                : check.ok
                  ? 'border-emerald-200 bg-emerald-50 text-emerald-700'
                  : 'border-rose-200 bg-rose-50 text-rose-700'}"
            >
              {#if check.available === false}
                <span>环境未安装 sing-box，已跳过 CLI `sing-box check` 校验。</span>
              {:else if check.ok}
                <span>`sing-box check` 校验通过。</span>
              {:else}
                <div class="space-y-1">
                  <div class="font-semibold">`sing-box check` 校验失败：</div>
                  {#if check.stderr}
                    <pre
                      class="text-[11px] font-mono whitespace-pre-wrap break-all">{check.stderr}</pre>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}

          {#if previewResult.matchedMap && Object.keys(previewResult.matchedMap).length > 0}
            <div class="rounded border border-slate-200 bg-slate-50 p-3 space-y-1.5">
              <div class="font-medium text-slate-700">节点分组命中映射：</div>
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5 font-mono text-[11px]">
                {#each Object.entries(previewResult.matchedMap) as [groupTag, matched]}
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
                previewResult.config,
                null,
                2,
              )}</pre>
          </div>
        {/if}
      </div>
    </div>
  {/if}
</dialog>
