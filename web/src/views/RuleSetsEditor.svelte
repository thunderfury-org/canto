<script>
  import { onMount } from 'svelte';
  import { store } from '../data/store.svelte.js';
  import { createStableKeyResolver } from '../data/listUtils.js';
  import {
    TAG_NAMESPACES,
    allRemoteRuleSetsOmitHttpClient,
    clearRuleSourceTags,
    collectRuleSourceImpacts,
    defaultRuleSourceDetour,
    finalRuleTag,
    findRulesUsingRuleTag,
    isRuleTagSelected,
    parseInlineRuleSetJson,
    removeRuleSourceTag,
    renameTemplateTag,
    ruleSourceDetour,
    ruleTagList,
    setRuleSourceType,
    toggleRuleSourceTag,
    updateRuleSourceField,
    validateTagRename,
    writeRuleSourceDetour,
  } from '../data/templateDocument.js';
  import TagRenameInput from '../components/TagRenameInput.svelte';
  import Plus from 'lucide-svelte/icons/plus';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import Search from 'lucide-svelte/icons/search';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Square from 'lucide-svelte/icons/square';
  import CheckSquare from 'lucide-svelte/icons/check-square';
  import Globe from 'lucide-svelte/icons/globe';
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import X from 'lucide-svelte/icons/x';

  let {
    content = $bindable(null),
    outboundTags = [],
    referencedRuleTagSet = new Set(),
    collidingRuleTagSet = new Set(),
    onChange = () => {},
    onInlineErrorsChange = () => {},
    onRenameNotice = () => {},
  } = $props();

  const fallbackPresets = [
    {
      id: 'dustinwin-ruleset',
      name: 'DustinWin 规则集',
      repo: 'DustinWin/ruleset_geodata',
      tag: 'sing-box-ruleset',
      description: '主流 DNS 与路由分流规则（cn, ai, netflix, youtube, proxy, private 等）',
      urlPattern:
        'https://github.com/DustinWin/ruleset_geodata/releases/download/sing-box-ruleset/{tag}.srs',
      format: 'binary',
      defaultPrefix: '',
      category: 'domain_and_ip',
    },
    {
      id: 'sagernet-geosite',
      name: 'SagerNet 官方 GeoSite 规则集',
      repo: 'SagerNet/sing-geosite',
      tag: 'rule-set',
      description: 'SagerNet 官方维护的最新域名分流规则集 (branch: rule-set)',
      urlPattern: 'https://raw.githubusercontent.com/SagerNet/sing-geosite/rule-set/{tag}.srs',
      format: 'binary',
      defaultPrefix: 'geosite-',
      category: 'geosite',
    },
    {
      id: 'sagernet-geoip',
      name: 'SagerNet 官方 GeoIP 规则集',
      repo: 'SagerNet/sing-geoip',
      tag: 'rule-set',
      description: 'SagerNet 官方维护的 IP 分流规则集 (branch: rule-set)',
      urlPattern: 'https://raw.githubusercontent.com/SagerNet/sing-geoip/rule-set/{tag}.srs',
      format: 'binary',
      defaultPrefix: 'geoip-',
      category: 'geoip',
    },
    {
      id: 'metacubex-geosite',
      name: 'MetaCubeX GeoSite (域名规则)',
      repo: 'MetaCubeX/meta-rules-dat',
      tag: 'sing/geo/geosite',
      description: 'MetaCubeX 维护的完整 GeoSite 域名分流规则',
      urlPattern:
        'https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/sing/geo/geosite/{tag}.srs',
      format: 'binary',
      defaultPrefix: 'geosite-',
      category: 'geosite',
    },
    {
      id: 'metacubex-geoip',
      name: 'MetaCubeX GeoIP (IP 规则)',
      repo: 'MetaCubeX/meta-rules-dat',
      tag: 'sing/geo/geoip',
      description: 'MetaCubeX 维护的 GeoIP 规则',
      urlPattern:
        'https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/sing/geo/geoip/{tag}.srs',
      format: 'binary',
      defaultPrefix: 'geoip-',
      category: 'geoip',
    },
  ];

  const ALPHABET_LIST = [
    'ALL',
    'A',
    'B',
    'C',
    'D',
    'E',
    'F',
    'G',
    'H',
    'I',
    'J',
    'K',
    'L',
    'M',
    'N',
    'O',
    'P',
    'Q',
    'R',
    'S',
    'T',
    'U',
    'V',
    'W',
    'X',
    'Y',
    'Z',
    '#',
  ];

  let presets = $state(fallbackPresets);
  let presetsLoadError = $state('');
  let expandedProviderKeys = $state(new Set());
  let providerInspectStates = $state({});
  const getProviderKey = createStableKeyResolver('rule_source');
  let inspectSeqMap = new Map();
  let initializedDefaultExpand = false;

  let browseDialogEl = $state(null);
  let previousFocusEl = null;

  let browseModal = $state({
    open: false,
    providerIdx: -1,
    search: '',
    letterFilter: 'ALL',
  });
  let modalDisplayLimit = $state(240);

  $effect(() => {
    const sets = content?.rule_sets;
    if (!initializedDefaultExpand && Array.isArray(sets) && sets.length > 0) {
      initializedDefaultExpand = true;
      expandedProviderKeys = new Set([getProviderKey(sets[0], 0)]);
    }
  });

  $effect(() => {
    if (browseModal.open) {
      previousFocusEl = document.activeElement;
      if (
        browseDialogEl &&
        typeof browseDialogEl.showModal === 'function' &&
        !browseDialogEl.open
      ) {
        browseDialogEl.showModal();
      }
    } else {
      if (browseDialogEl && typeof browseDialogEl.close === 'function' && browseDialogEl.open) {
        browseDialogEl.close();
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
    }
  });

  onMount(() => {
    void loadPresets();
  });

  async function loadPresets() {
    presetsLoadError = '';
    try {
      const res = await fetch('/api/rulesets/presets', {
        credentials: 'same-origin',
        headers: store.authHeaders(),
      });
      if (res.ok) {
        const data = await res.json();
        if (Array.isArray(data) && data.length > 0) {
          presets = data;
        }
      } else {
        presetsLoadError = `内置规则源预设加载失败 (HTTP ${res.status})，当前使用本地默认列表。`;
      }
    } catch {
      presetsLoadError = '内置规则源预设拉取失败，当前使用本地默认列表。';
    }
  }

  let inlineRulesDrafts = $state({});
  let lastSeenTemplateId = null;

  $effect(() => {
    const curId = store.selectedTemplateId;
    const ruleSets = content?.rule_sets;
    if (curId !== lastSeenTemplateId) {
      lastSeenTemplateId = curId;
      inlineRulesDrafts = {};
      onInlineErrorsChange([]);
      return;
    }
    const nextDrafts = {};
    for (const [idx, rs] of (ruleSets || []).entries()) {
      const key = getProviderKey(rs, idx);
      if (key in inlineRulesDrafts) {
        const storedText = JSON.stringify(Array.isArray(rs?.rules) ? rs.rules : [], null, 2);
        if (storedText !== inlineRulesDrafts[key].canonicalBeforeEdit) {
          continue;
        }
        nextDrafts[key] = inlineRulesDrafts[key];
      }
    }
    if (Object.keys(nextDrafts).length !== Object.keys(inlineRulesDrafts).length) {
      inlineRulesDrafts = nextDrafts;
    }
  });

  $effect(() => {
    const errors = Object.values(inlineRulesDrafts)
      .map((item) => item?.error)
      .filter(Boolean);
    onInlineErrorsChange(errors);
  });

  function getInlineRulesText(p, key) {
    if (key in inlineRulesDrafts) return inlineRulesDrafts[key].text;
    return JSON.stringify(Array.isArray(p.rules) ? p.rules : [], null, 2);
  }

  function updateInlineRulesText(pIdx, p, key, text) {
    const canonicalBeforeEdit = JSON.stringify(Array.isArray(p.rules) ? p.rules : [], null, 2);
    const res = parseInlineRuleSetJson(text);
    if (!res.ok) {
      inlineRulesDrafts = {
        ...inlineRulesDrafts,
        [key]: { text, error: res.error, canonicalBeforeEdit },
      };
      return;
    }
    content = updateRuleSourceField(content, pIdx, { rules: res.rules });
    const nextCanonical = JSON.stringify(res.rules, null, 2);
    inlineRulesDrafts = {
      ...inlineRulesDrafts,
      [key]: { text, error: '', canonicalBeforeEdit: nextCanonical },
    };
    onChange();
  }

  let allRemoteWithoutDetour = $derived(allRemoteRuleSetsOmitHttpClient(content));

  async function inspectProvider(pIdx) {
    const p = content?.rule_sets?.[pIdx];
    if (!p || (p.type && p.type !== 'remote')) return;
    const key = getProviderKey(p, pIdx);
    const url = (p.source_url || p.url || '').trim();
    if (!url) return;

    const seq = (inspectSeqMap.get(key) || 0) + 1;
    inspectSeqMap.set(key, seq);

    const current = providerInspectStates[key] || {
      rules: [],
      inspecting: false,
      error: '',
      searchQuery: '',
      searchDropdownOpen: false,
    };
    providerInspectStates = {
      ...providerInspectStates,
      [key]: { ...current, inspecting: true, error: '' },
    };

    try {
      let nextRules = [];
      if (store.isAuthenticated) {
        const res = await fetch('/api/rulesets/inspect-release', {
          method: 'POST',
          credentials: 'same-origin',
          headers: store.authHeaders(),
          body: JSON.stringify({ url }),
        });
        if (!res.ok) {
          throw new Error(await store.apiError(res));
        }
        const data = await res.json();
        // Drop stale response if provider was removed or superseded by a newer request
        if (inspectSeqMap.get(key) !== seq || !(content?.rule_sets || []).includes(p)) {
          return;
        }
        nextRules = data.rules || [];
        const before = JSON.stringify({
          url: p.url,
          tag_prefix: p.tag_prefix,
          category: p.category,
        });
        if (data.downloadUrlTemplateSrs && (!p.url || p.url.includes('example'))) {
          p.url =
            p.format === 'source' ? data.downloadUrlTemplateJson : data.downloadUrlTemplateSrs;
        }
        if (data.suggestedPrefix && p.tag_prefix === undefined) {
          p.tag_prefix = data.suggestedPrefix;
        }
        if (data.category && !p.category) {
          p.category = data.category;
        }
        const after = JSON.stringify({
          url: p.url,
          tag_prefix: p.tag_prefix,
          category: p.category,
        });
        if (before !== after) onChange();
      }
      if (inspectSeqMap.get(key) !== seq) return;
      const latest = providerInspectStates[key] || current;
      providerInspectStates = {
        ...providerInspectStates,
        [key]: { ...latest, rules: nextRules, inspecting: false, error: '' },
      };
    } catch (err) {
      if (inspectSeqMap.get(key) !== seq) return;
      const latest = providerInspectStates[key] || current;
      providerInspectStates = {
        ...providerInspectStates,
        [key]: { ...latest, inspecting: false, error: err.message || String(err) },
      };
    }
  }

  function handleProviderPresetChange(pIdx, presetId) {
    const p = content?.rule_sets?.[pIdx];
    if (!p) return;
    const preset = presets.find((item) => item.id === presetId);
    if (!preset) return;
    p.name = preset.name;
    p.preset_id = preset.id;
    p.format = preset.format || 'binary';
    p.tag_prefix = preset.defaultPrefix || '';
    p.category = preset.category || 'general';
    p.url = preset.urlPattern;
    p.source_url =
      preset.id === 'dustinwin-ruleset'
        ? `${preset.repo}@${preset.tag}`
        : `${preset.repo}#${preset.tag}`;
    onChange();
    inspectProvider(pIdx);
  }

  function handleProviderTypeChange(pIdx, nextType) {
    const p = content?.rule_sets?.[pIdx];
    const key = p ? getProviderKey(p, pIdx) : '';
    const next = setRuleSourceType(content, pIdx, nextType);
    if (next === content) return;
    content = next;
    if (key && key in inlineRulesDrafts) {
      const rest = { ...inlineRulesDrafts };
      delete rest[key];
      inlineRulesDrafts = rest;
    }
    onChange();
  }

  function addProvider() {
    if (!content) return;
    if (!Array.isArray(content.rule_sets)) content.rule_sets = [];
    const existingPresetIds = content.rule_sets.map((rs) => rs.preset_id);
    const nextPreset = presets.find((p) => !existingPresetIds.includes(p.id)) || presets[0];
    const newIdx = content.rule_sets.length;
    const defaultDetour = defaultRuleSourceDetour(content);
    const newItem = {
      name: nextPreset.name,
      type: 'remote',
      tag_prefix: nextPreset.defaultPrefix || '',
      tag: [],
      format: nextPreset.format || 'binary',
      url: nextPreset.urlPattern,
      ...(defaultDetour ? { http_client: { detour: defaultDetour } } : {}),
      source_url:
        nextPreset.id === 'dustinwin-ruleset'
          ? `${nextPreset.repo}@${nextPreset.tag}`
          : `${nextPreset.repo}#${nextPreset.tag}`,
      category: nextPreset.category || 'general',
      preset_id: nextPreset.id,
    };
    content.rule_sets.push(newItem);
    const key = getProviderKey(newItem, newIdx);
    const nextExpanded = new Set(expandedProviderKeys);
    nextExpanded.add(key);
    expandedProviderKeys = nextExpanded;
    onChange();
    inspectProvider(newIdx);
  }

  async function removeProvider(pIdx) {
    if (!content?.rule_sets) return;
    const provider = content.rule_sets[pIdx];
    const providerName = provider?.name || '此规则源';
    const refItems = collectRuleSourceImpacts(ruleTagList(provider?.tag), content);
    const impacts =
      refItems.length > 0
        ? {
            title: '以下路由/DNS 规则引用了此规则源的 Tag',
            items: refItems,
            warning: '删除后这些规则的 rule_set 引用将失效！',
          }
        : null;
    const ok = await store.confirm({
      title: '删除规则源',
      message: `确定删除规则源「${providerName}」吗？`,
      impacts,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    const key = getProviderKey(provider, pIdx);
    content.rule_sets.splice(pIdx, 1);
    const nextExpanded = new Set(expandedProviderKeys);
    nextExpanded.delete(key);
    expandedProviderKeys = nextExpanded;
    if (key in inlineRulesDrafts) {
      const rest = { ...inlineRulesDrafts };
      delete rest[key];
      inlineRulesDrafts = rest;
    }
    if (browseModal.open && browseModal.providerIdx === pIdx) {
      closeBrowseModal();
    }
    onChange();
  }

  function toggleProviderExpanded(key) {
    const next = new Set(expandedProviderKeys);
    if (next.has(key)) {
      next.delete(key);
    } else {
      next.add(key);
    }
    expandedProviderKeys = next;
  }

  function commitRuleSourceEdit(next) {
    if (!content || JSON.stringify(next) === JSON.stringify(content)) return;
    content = next;
    onChange();
  }

  function validateRuleSetTag(pIdx, nextTag) {
    return validateTagRename(content, {
      namespace: TAG_NAMESPACES.RULE_SET,
      section: 'rule_sets',
      index: pIdx,
      nextTag,
    });
  }

  function commitRuleSetTagRename(pIdx, nextTag) {
    const res = renameTemplateTag(content, {
      namespace: TAG_NAMESPACES.RULE_SET,
      section: 'rule_sets',
      index: pIdx,
      nextTag,
    });
    if (!res.ok) return res;
    if (res.changed) {
      content = res.content;
      onChange();
      onRenameNotice(res);
    }
    return res;
  }

  function toggleProviderTag(pIdx, rawTag) {
    if (!content) return;
    commitRuleSourceEdit(toggleRuleSourceTag(content, pIdx, rawTag));
  }

  async function removeProviderTag(pIdx, storedTag) {
    if (!content) return;
    const refs = findRulesUsingRuleTag(storedTag, content);
    if (refs.length > 0 || referencedRuleTagSet.has(storedTag)) {
      const ok = await store.confirm({
        title: '移除规则集',
        message: `规则集「${storedTag}」正被路由或 DNS 分流规则引用，移除可能导致分流匹配失效。确定移除吗？`,
        impacts:
          refs.length > 0
            ? {
                title: '以下规则正在引用该 Tag',
                items: refs,
                warning: '移除后上述规则将无法通过严格引用校验。',
              }
            : null,
        tone: 'warning',
        confirmText: '移除',
      });
      if (!ok) return;
    }
    commitRuleSourceEdit(removeRuleSourceTag(content, pIdx, storedTag));
  }

  async function clearProviderTags(pIdx) {
    if (!content) return;
    const provider = content.rule_sets?.[pIdx];
    const tags = ruleTagList(provider?.tag);
    if (tags.length === 0) return;
    const refItems = collectRuleSourceImpacts(tags, content);
    const ok = await store.confirm({
      title: '清空已选规则',
      message: `确定清空规则源「${provider?.name || '此源'}」下全部 ${tags.length} 条已选规则吗？`,
      impacts:
        refItems.length > 0
          ? {
              title: '正被以下路由/DNS 规则引用',
              items: refItems,
              warning: '清空后这些引用将立即失效！',
            }
          : null,
      tone: 'warning',
      confirmText: '清空',
    });
    if (!ok) return;
    commitRuleSourceEdit(clearRuleSourceTags(content, pIdx));
  }

  function isTagSelected(source, rawTag) {
    return isRuleTagSelected(source, rawTag);
  }

  function openBrowseModal(pIdx) {
    modalDisplayLimit = 240;
    browseModal = {
      open: true,
      providerIdx: pIdx,
      search: '',
      letterFilter: 'ALL',
    };
  }

  function closeBrowseModal() {
    browseModal = {
      open: false,
      providerIdx: -1,
      search: '',
      letterFilter: 'ALL',
    };
  }
</script>

<div class="space-y-4">
  <!-- Multi-Provider Header -->
  <div
    class="flex items-center justify-between bg-slate-900/80 border border-slate-800 rounded-lg p-3.5"
  >
    <div>
      <h3 class="text-sm font-semibold text-slate-100">规则源</h3>
      <p class="text-xs text-slate-400 mt-0.5">
        支持同时引入多个规则源（如同时引入 SagerNet GeoSite 与 MetaCubeX GeoIP），通过独立 Tag
        前缀（如 geosite- / geoip-）彻底隔离同名冲突。
      </p>
    </div>
    <button type="button" onclick={addProvider} class="btn btn-secondary shrink-0">
      <Plus size={13} aria-hidden="true" />
      <span>添加规则源</span>
    </button>
  </div>

  <!-- Provider Cards List -->
  {#if presetsLoadError}
    <div
      aria-live="polite"
      class="px-3 py-2 rounded border border-amber-800/60 bg-amber-950/30 text-[11px] text-amber-300"
    >
      {presetsLoadError}
    </div>
  {/if}

  {#if allRemoteWithoutDetour}
    <div
      aria-live="polite"
      class="px-3 py-2 rounded border border-amber-800/60 bg-amber-950/30 text-[11px] text-amber-200 flex items-center gap-2"
    >
      <AlertCircle size={13} class="text-amber-400 shrink-0" aria-hidden="true" />
      <span
        >所有远程规则源均未设置 <code>http_client.detour</code>，sing-box 1.14 将使用默认 HTTP
        客户端直接拉取规则集。</span
      >
    </div>
  {/if}

  <div class="space-y-3.5">
    {#each content?.rule_sets || [] as p, pIdx (getProviderKey(p, pIdx))}
      {@const providerKey = getProviderKey(p, pIdx)}
      {@const isExpanded = expandedProviderKeys.has(providerKey)}
      {@const sourceType = p.type || 'remote'}
      {@const tagsList = ruleTagList(p.tag)}
      {@const inspectState = providerInspectStates[providerKey] || {
        rules: [],
        inspecting: false,
        error: '',
        searchQuery: '',
        searchDropdownOpen: false,
      }}
      {@const providerCollisions = tagsList.filter((t) => collidingRuleTagSet.has(t))}

      <div
        class="bg-slate-900/90 border {providerCollisions.length > 0
          ? 'border-amber-600/70'
          : 'border-slate-800'} rounded-lg overflow-hidden transition-colors"
      >
        <!-- Card Header -->
        <div
          class="bg-slate-950/70 p-3 flex flex-wrap items-center justify-between gap-2.5 border-b border-slate-800/80"
        >
          <div class="flex flex-wrap items-center gap-2 flex-1 min-w-[280px]">
            <button
              type="button"
              onclick={() => toggleProviderExpanded(providerKey)}
              class="btn btn-secondary text-xs px-2 py-1"
              aria-expanded={isExpanded}
              aria-label={isExpanded ? '收起此源' : '展开此源'}
            >
              {#if isExpanded}
                <ChevronDown size={13} aria-hidden="true" />
                <span>收起</span>
              {:else}
                <ChevronRight size={13} aria-hidden="true" />
                <span>展开</span>
              {/if}
            </button>

            <!-- Provider Name -->
            <input
              type="text"
              name="ruleSourceName-{pIdx}"
              autocomplete="off"
              bind:value={p.name}
              oninput={() => onChange()}
              aria-label="规则源名称"
              placeholder="规则源名称 (如 SagerNet GeoSite)…"
              class="field w-44 px-2.5 py-1 text-xs font-semibold sm:w-52"
            />

            <!-- RuleSet Type Switcher -->
            <select
              name="ruleSourceType-{pIdx}"
              value={sourceType}
              aria-label="规则集类型"
              onchange={(e) => handleProviderTypeChange(pIdx, e.currentTarget.value)}
              class="field px-2 py-1 text-xs font-mono"
            >
              <option value="remote">remote</option>
              <option value="local">local</option>
              <option value="inline">inline</option>
            </select>

            <!-- Quick Preset Switcher (remote only) -->
            {#if sourceType === 'remote'}
              <select
                name="ruleSourcePreset-{pIdx}"
                value={p.preset_id || ''}
                aria-label="选择规则源预设"
                onchange={(e) => handleProviderPresetChange(pIdx, e.currentTarget.value)}
                class="bg-slate-900 border border-slate-800 rounded px-2 py-1 text-xs text-emerald-300 font-mono"
              >
                <option value="">(选择或套用预设…)</option>
                {#each presets as pr}
                  <option value={pr.id}>{pr.name}</option>
                {/each}
              </select>
            {/if}

            <!-- Enabled Rules Count Badge -->
            <span
              class="px-2 py-0.5 rounded bg-slate-900 text-slate-300 border border-slate-800 font-mono tabular-nums text-[11px]"
            >
              已选 <span class="text-emerald-400 font-bold">{tagsList.length}</span> 条
            </span>

            <!-- Collision Warning Badge -->
            {#if providerCollisions.length > 0}
              <span
                class="px-2 py-0.5 rounded bg-amber-950/80 text-amber-300 border border-amber-800 font-mono tabular-nums text-[11px] flex items-center gap-1"
              >
                <AlertCircle size={11} class="text-amber-400" aria-hidden="true" />
                <span>{providerCollisions.length} 个 Tag 重名冲突</span>
              </span>
            {/if}
          </div>

          <div class="flex items-center gap-2">
            <button
              type="button"
              onclick={() => removeProvider(pIdx)}
              class="btn btn-secondary btn-danger"
              aria-label="删除此规则源"
            >
              <Trash2 size={13} aria-hidden="true" />
              <span>删除</span>
            </button>
          </div>
        </div>

        <!-- Card Body -->
        {#if isExpanded}
          <div class="p-4 space-y-3.5">
            {#if sourceType === 'local'}
              <div
                class="grid grid-cols-1 md:grid-cols-12 gap-2.5 items-end bg-slate-950/40 p-2.5 rounded-lg border border-slate-800/60"
              >
                <div class="md:col-span-3 space-y-1">
                  <label for="rule-local-tag-{pIdx}" class="text-[11px] text-slate-400 block"
                    >规则集 Tag</label
                  >
                  <TagRenameInput
                    id="rule-local-tag-{pIdx}"
                    value={typeof p.tag === 'string' ? p.tag : tagsList[0] || ''}
                    ariaLabel="本地规则集 Tag"
                    placeholder="例如: custom-local…"
                    inputClass="field w-full px-2.5 py-1 text-xs font-mono"
                    hasExternalCollision={providerCollisions.length > 0}
                    validate={(nextTag) => validateRuleSetTag(pIdx, nextTag)}
                    onCommit={(nextTag) => commitRuleSetTagRename(pIdx, nextTag)}
                  />
                </div>
                <div class="md:col-span-2 space-y-1">
                  <label for="rule-local-format-{pIdx}" class="text-[11px] text-slate-400 block"
                    >格式</label
                  >
                  <select
                    id="rule-local-format-{pIdx}"
                    value={p.format || 'binary'}
                    onchange={(e) => {
                      p.format = e.currentTarget.value;
                      onChange();
                    }}
                    class="field w-full px-2 py-1 text-xs font-mono"
                  >
                    <option value="binary">binary (.srs)</option>
                    <option value="source">source (.json)</option>
                  </select>
                </div>
                <div class="md:col-span-7 space-y-1">
                  <label for="rule-local-path-{pIdx}" class="text-[11px] text-slate-400 block"
                    >本地文件路径 (path)</label
                  >
                  <input
                    id="rule-local-path-{pIdx}"
                    type="text"
                    autocomplete="off"
                    spellcheck="false"
                    bind:value={p.path}
                    oninput={() => onChange()}
                    placeholder="例如: /etc/sing-box/rules/custom.srs…"
                    class="field w-full px-2.5 py-1 text-xs font-mono"
                  />
                </div>
              </div>
            {:else if sourceType === 'inline'}
              {@const inlineDraft = inlineRulesDrafts[providerKey]}
              <div class="bg-slate-950/40 p-3 rounded-lg border border-slate-800/60 space-y-2.5">
                <div class="space-y-1 max-w-xs">
                  <label for="rule-inline-tag-{pIdx}" class="text-[11px] text-slate-400 block"
                    >规则集 Tag</label
                  >
                  <TagRenameInput
                    id="rule-inline-tag-{pIdx}"
                    value={typeof p.tag === 'string' ? p.tag : tagsList[0] || ''}
                    ariaLabel="内联规则集 Tag"
                    placeholder="例如: custom-inline…"
                    inputClass="field w-full px-2.5 py-1 text-xs font-mono"
                    hasExternalCollision={providerCollisions.length > 0}
                    validate={(nextTag) => validateRuleSetTag(pIdx, nextTag)}
                    onCommit={(nextTag) => commitRuleSetTagRename(pIdx, nextTag)}
                  />
                </div>
                <div class="space-y-1">
                  <label for="rule-inline-json-{pIdx}" class="text-[11px] text-slate-400 block"
                    >内联规则列表 (rules JSON Array)</label
                  >
                  <textarea
                    id="rule-inline-json-{pIdx}"
                    rows="5"
                    spellcheck="false"
                    value={getInlineRulesText(p, providerKey)}
                    oninput={(e) =>
                      updateInlineRulesText(pIdx, p, providerKey, e.currentTarget.value)}
                    class="field w-full px-2.5 py-1.5 text-xs font-mono"
                  ></textarea>
                  {#if inlineDraft?.error}
                    <p class="text-[11px] text-rose-400">{inlineDraft.error}</p>
                  {/if}
                </div>
              </div>
            {:else}
              <!-- Remote Source Configuration Bar -->
              <div class="bg-slate-950/40 p-2.5 rounded-lg border border-slate-800/60 space-y-2.5">
                <div class="grid grid-cols-1 md:grid-cols-12 gap-2.5 items-end">
                  <div class="md:col-span-5 space-y-1">
                    <label
                      for="rule-source-url-{pIdx}"
                      class="text-[11px] text-slate-400 flex items-center gap-1 font-sans"
                    >
                      <Globe size={11} class="text-slate-400" aria-hidden="true" />
                      <span>仓库地址 / 分支 / 目录 (owner/repo#branch/path)</span>
                    </label>
                    <input
                      id="rule-source-url-{pIdx}"
                      name="ruleSourceUrl-{pIdx}"
                      type="text"
                      autocomplete="off"
                      spellcheck="false"
                      value={p.source_url ?? ''}
                      oninput={(e) => {
                        content = updateRuleSourceField(content, pIdx, {
                          source_url: e.currentTarget.value,
                        });
                        onChange();
                      }}
                      placeholder="例如: SagerNet/sing-geosite#rule-set 或 MetaCubeX/meta-rules-dat#sing/geo/geosite…"
                      class="field w-full px-2.5 py-1 text-xs font-mono"
                    />
                  </div>

                  <div class="md:col-span-2 space-y-1">
                    <label
                      for="rule-source-prefix-{pIdx}"
                      class="text-[11px] text-slate-400 font-sans block"
                      title="为本源所有规则 Tag 添加前缀，避免与其它规则源（如 IP 源与域名源）发生同名冲突"
                    >
                      Tag 前缀 (命名空间)
                    </label>
                    <input
                      id="rule-source-prefix-{pIdx}"
                      name="ruleSourcePrefix-{pIdx}"
                      type="text"
                      autocomplete="off"
                      spellcheck="false"
                      bind:value={p.tag_prefix}
                      oninput={() => onChange()}
                      placeholder="例如: geosite- 或 geoip-…"
                      class="field w-full px-2 py-1 text-xs font-mono text-amber-200"
                    />
                  </div>

                  <div class="md:col-span-2 space-y-1">
                    <label
                      for="rule-source-format-{pIdx}"
                      class="text-[11px] text-slate-400 font-sans block">资产格式</label
                    >
                    <select
                      id="rule-source-format-{pIdx}"
                      name="ruleSourceFormat-{pIdx}"
                      value={p.format || 'binary'}
                      onchange={(e) => {
                        content = updateRuleSourceField(content, pIdx, {
                          format: e.currentTarget.value,
                        });
                        onChange();
                      }}
                      class="field w-full px-2 py-1 text-xs text-slate-200 font-mono"
                    >
                      <option value="binary">.srs (二进制, 推荐)</option>
                      <option value="source">.json (源码格式)</option>
                    </select>
                  </div>

                  <div class="md:col-span-1 space-y-1">
                    <label
                      for="rule-source-detour-{pIdx}"
                      class="text-[11px] text-slate-400 font-sans block">下载 Detour</label
                    >
                    <select
                      id="rule-source-detour-{pIdx}"
                      name="ruleSourceDetour-{pIdx}"
                      value={ruleSourceDetour(p)}
                      onchange={(event) => {
                        content = writeRuleSourceDetour(content, pIdx, event.currentTarget.value);
                        onChange();
                      }}
                      class="field w-full px-2 py-1 text-xs text-slate-200 font-mono"
                    >
                      <option value="">不指定（默认）</option>
                      {#each outboundTags as oTag}
                        <option value={oTag}>{oTag}</option>
                      {/each}
                    </select>
                  </div>

                  <div class="md:col-span-2">
                    <button
                      type="button"
                      onclick={() => inspectProvider(pIdx)}
                      disabled={inspectState.inspecting}
                      class="btn btn-secondary w-full"
                    >
                      <RefreshCw
                        size={12}
                        aria-hidden="true"
                        class={inspectState.inspecting ? 'animate-spin' : ''}
                      />
                      <span>{inspectState.inspecting ? '探测中…' : '同步规则清单'}</span>
                    </button>
                  </div>
                </div>

                <div class="grid grid-cols-1 md:grid-cols-12 gap-2.5">
                  <div class="md:col-span-9 space-y-1">
                    <label for="rule-source-raw-url-{pIdx}" class="text-[11px] text-slate-400 block"
                      >下载 URL 模板 (含 {'{tag}'} 或固定规则 URL)</label
                    >
                    <input
                      id="rule-source-raw-url-{pIdx}"
                      type="text"
                      autocomplete="off"
                      spellcheck="false"
                      bind:value={p.url}
                      oninput={() => onChange()}
                      placeholder="https://…/{'{tag}'}.srs"
                      class="field w-full px-2.5 py-1 text-xs font-mono"
                    />
                  </div>
                  <div class="md:col-span-3 space-y-1">
                    <label
                      for="rule-source-interval-{pIdx}"
                      class="text-[11px] text-slate-400 block">更新间隔 (update_interval)</label
                    >
                    <input
                      id="rule-source-interval-{pIdx}"
                      type="text"
                      autocomplete="off"
                      spellcheck="false"
                      value={p.update_interval ?? ''}
                      oninput={(e) => {
                        content = updateRuleSourceField(content, pIdx, {
                          update_interval: e.currentTarget.value,
                        });
                        onChange();
                      }}
                      placeholder="1d（可选）…"
                      class="field w-full px-2.5 py-1 text-xs font-mono"
                    />
                  </div>
                </div>
              </div>

              <!-- Collision Warning Banner -->
              {#if providerCollisions.length > 0}
                <div
                  aria-live="polite"
                  class="p-2.5 bg-amber-950/60 border border-amber-800/80 rounded-lg text-xs text-amber-200 flex items-start gap-2 font-mono"
                >
                  <AlertCircle
                    size={14}
                    class="text-amber-400 shrink-0 mt-0.5"
                    aria-hidden="true"
                  />
                  <div>
                    <span class="font-bold"
                      ><span aria-hidden="true">⚠️</span> 检测到重名冲突：</span
                    >
                    <span
                      >当前源以下 Tag 与其它规则源冲突：[{providerCollisions.join(
                        ', ',
                      )}]。建议在上方为本源配置独立的 Tag 前缀（如 geosite- 或 geoip-）进行隔离！</span
                    >
                  </div>
                </div>
              {/if}

              {#if inspectState.error}
                <div
                  aria-live="polite"
                  class="p-2.5 bg-rose-950/60 border border-rose-800/60 rounded text-xs text-rose-300 flex items-center gap-2"
                >
                  <AlertCircle size={14} class="shrink-0" aria-hidden="true" />
                  <span>{inspectState.error}</span>
                </div>
              {/if}

              <!-- Row 3: Instant Search & Add + Browse All Modal Trigger -->
              <div
                class="flex flex-col sm:flex-row items-stretch sm:items-center justify-between gap-2.5"
              >
                <!-- Search & Add Input with instant autocomplete -->
                <div class="relative flex-1">
                  <Search
                    size={13}
                    aria-hidden="true"
                    class="absolute left-2.5 top-2.5 text-slate-500"
                  />
                  <input
                    type="text"
                    name="ruleSourceSearch-{pIdx}"
                    autocomplete="off"
                    spellcheck="false"
                    value={inspectState.searchQuery}
                    oninput={(e) => {
                      const current = providerInspectStates[providerKey] || inspectState;
                      providerInspectStates = {
                        ...providerInspectStates,
                        [providerKey]: {
                          ...current,
                          searchQuery: e.currentTarget.value,
                          searchDropdownOpen: true,
                        },
                      };
                    }}
                    onfocus={() => {
                      const current = providerInspectStates[providerKey] || inspectState;
                      providerInspectStates = {
                        ...providerInspectStates,
                        [providerKey]: { ...current, searchDropdownOpen: true },
                      };
                    }}
                    onblur={() => {
                      setTimeout(() => {
                        const current = providerInspectStates[providerKey];
                        if (!current) return;
                        providerInspectStates = {
                          ...providerInspectStates,
                          [providerKey]: { ...current, searchDropdownOpen: false },
                        };
                      }, 200);
                    }}
                    onkeydown={(e) => {
                      if (e.key === 'Escape') {
                        const current = providerInspectStates[providerKey];
                        if (current?.searchDropdownOpen) {
                          e.preventDefault();
                          e.stopPropagation();
                          providerInspectStates = {
                            ...providerInspectStates,
                            [providerKey]: { ...current, searchDropdownOpen: false },
                          };
                        }
                      } else if (e.key === 'Enter' && inspectState.searchQuery.trim()) {
                        const q = inspectState.searchQuery.trim().toLowerCase();
                        const matched = (inspectState.rules || []).find((r) =>
                          r.tag.toLowerCase().includes(q),
                        );
                        if (matched) {
                          toggleProviderTag(pIdx, matched.tag);
                        } else {
                          toggleProviderTag(pIdx, inspectState.searchQuery.trim());
                        }
                        const current = providerInspectStates[providerKey] || inspectState;
                        providerInspectStates = {
                          ...providerInspectStates,
                          [providerKey]: { ...current, searchQuery: '' },
                        };
                      }
                    }}
                    aria-label="搜索并快速添加规则"
                    placeholder="智能搜索并快速添加规则 (如 bilibili, openai, steam, apple)… 回车添加"
                    class="field w-full rounded py-1.5 pl-8 pr-3 text-xs font-mono"
                  />

                  <!-- Live Suggestion Dropdown -->
                  {#if inspectState.searchDropdownOpen && inspectState.searchQuery.trim() && (inspectState.rules || []).length > 0}
                    {@const searchMatches = (inspectState.rules || [])
                      .filter((r) =>
                        r.tag.toLowerCase().includes(inspectState.searchQuery.trim().toLowerCase()),
                      )
                      .slice(0, 8)}
                    {#if searchMatches.length > 0}
                      <div
                        class="absolute left-0 right-0 top-full mt-1 bg-slate-950 border border-slate-700 rounded-lg z-20 max-h-48 overflow-y-auto divide-y divide-slate-800/60 font-mono text-xs"
                      >
                        {#each searchMatches as m}
                          {@const isChecked = isTagSelected(p, m.tag)}
                          {@const displayTag = finalRuleTag(p.tag_prefix, m.tag)}
                          <button
                            type="button"
                            onmousedown={() => {
                              toggleProviderTag(pIdx, m.tag);
                            }}
                            class="w-full text-left px-3 py-1.5 flex items-center justify-between hover:bg-slate-800 transition-colors cursor-pointer"
                          >
                            <span
                              class="font-bold {isChecked ? 'text-emerald-300' : 'text-slate-200'}"
                              >{displayTag}</span
                            >
                            <span class="text-[10px] text-slate-500"
                              >{isChecked ? '✓ 已添加 (点击移除)' : '+ 点击添加'}</span
                            >
                          </button>
                        {/each}
                      </div>
                    {/if}
                  {/if}
                </div>

                <!-- Browse All Button -->
                {#if (inspectState.rules || []).length > 0}
                  <button
                    type="button"
                    onclick={() => openBrowseModal(pIdx)}
                    class="btn btn-secondary shrink-0"
                  >
                    <Bookmark size={13} class="text-slate-400" aria-hidden="true" />
                    <span class="tabular-nums">浏览全库 (共 {inspectState.rules.length} 条)</span>
                  </button>
                {/if}
              </div>

              <!-- Row 4: Currently Selected Rules Pool (已选规则池) -->
              <div
                class="bg-slate-950/70 border border-slate-800/80 rounded-lg p-3 space-y-2 text-xs"
              >
                <div class="flex items-center justify-between">
                  <span class="text-slate-300 font-medium font-sans tabular-nums">
                    本源已启用规则池 ({tagsList.length} 个规则):
                  </span>
                  {#if tagsList.length > 0}
                    <button
                      type="button"
                      onclick={() => clearProviderTags(pIdx)}
                      class="btn btn-secondary btn-danger text-xs px-2 py-1"
                    >
                      <Trash2 size={12} aria-hidden="true" />
                      <span>清空已选</span>
                    </button>
                  {/if}
                </div>

                <div class="flex flex-wrap gap-1.5">
                  {#each tagsList as t}
                    {@const isRef = referencedRuleTagSet.has(t)}
                    <span
                      class="inline-flex items-center gap-1 px-2 py-0.5 rounded bg-slate-900 border border-slate-800 text-slate-200 font-mono text-[11px]"
                    >
                      <span class="font-bold text-emerald-400">{t}</span>
                      {#if isRef}
                        <span
                          class="text-[9px] text-slate-400 font-sans"
                          title="已在路由或 DNS 分流规则中被引用">(已引用)</span
                        >
                      {/if}
                      <button
                        type="button"
                        onclick={() => removeProviderTag(pIdx, t)}
                        class="text-slate-500 hover:text-rose-400 ml-0.5 cursor-pointer"
                        title="移除此规则"
                        aria-label="移除规则 {t}"
                      >
                        <span aria-hidden="true">×</span>
                      </button>
                    </span>
                  {/each}
                  {#if tagsList.length === 0}
                    <span class="text-slate-500 text-xs font-mono py-1">
                      尚未启用任何规则，可点击上方推荐规则点亮或在搜索框中快速添加。
                    </span>
                  {/if}
                </div>
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {/each}

    {#if !content?.rule_sets || content.rule_sets.length === 0}
      <div class="bg-slate-900/40 border border-slate-800 rounded-lg p-8 text-center space-y-2">
        <Bookmark size={24} class="mx-auto text-slate-600" aria-hidden="true" />
        <p class="text-xs text-slate-400">尚未添加任何规则源</p>
        <button type="button" onclick={addProvider} class="btn btn-secondary">
          <Plus size={13} aria-hidden="true" />
          <span>添加第一个规则源</span>
        </button>
      </div>
    {/if}
  </div>
</div>

<!-- Full Rules Modal Dialog (全库查阅与多选弹窗) -->
<dialog
  bind:this={browseDialogEl}
  oncancel={(e) => {
    e.preventDefault();
    closeBrowseModal();
  }}
  onclick={(e) => {
    if (e.target === browseDialogEl) closeBrowseModal();
  }}
  aria-labelledby="ruleset-browse-title"
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-3 sm:p-5 text-slate-100 backdrop:bg-black/80 open:flex open:items-center open:justify-center"
>
  {#if browseModal.open && browseModal.providerIdx !== -1}
    {@const pIdx = browseModal.providerIdx}
    {@const p = content?.rule_sets[pIdx]}
    {@const modalProviderKey = p ? getProviderKey(p, pIdx) : ''}
    {@const modalState = modalProviderKey ? providerInspectStates[modalProviderKey] : null}
    {@const allRules = modalState?.rules || []}
    {@const searchQ = browseModal.search.toLowerCase().trim()}
    {@const filteredByLetter = allRules.filter((r) => {
      if (browseModal.letterFilter === 'ALL') return true;
      if (browseModal.letterFilter === '#') return !/^[A-Za-z]/.test(r.tag);
      return r.tag.toUpperCase().startsWith(browseModal.letterFilter);
    })}
    {@const modalFilteredRules = filteredByLetter.filter(
      (r) => !searchQ || r.tag.toLowerCase().includes(searchQ),
    )}

    <div
      class="bg-slate-900 border border-slate-700 rounded-lg max-w-4xl w-full max-h-[85vh] flex flex-col overflow-hidden text-xs"
    >
      <!-- Modal Header -->
      <div
        class="p-3.5 bg-slate-950 border-b border-slate-800 flex items-center justify-between gap-2"
      >
        <div class="flex items-center gap-2">
          <Bookmark size={16} class="text-slate-400" aria-hidden="true" />
          <div>
            <h4
              id="ruleset-browse-title"
              class="text-sm font-bold text-slate-100 font-sans tabular-nums"
            >
              规则全库 — {p?.name || '规则源'} (共 {allRules.length} 条)
            </h4>
            <p class="text-[11px] text-slate-400 font-sans">
              当前源 Tag 前缀为 <span class="text-amber-300 font-mono font-bold"
                >"{p?.tag_prefix || '(无)'}"</span
              >
            </p>
          </div>
        </div>

        <button
          type="button"
          onclick={closeBrowseModal}
          class="btn btn-secondary text-xs px-2 py-1"
          aria-label="关闭"
          title="关闭"
        >
          <X size={13} aria-hidden="true" />
          <span>关闭</span>
        </button>
      </div>

      <!-- Filter & Search Toolbar -->
      <div class="p-3 bg-slate-950/60 border-b border-slate-800 space-y-2">
        <div class="flex flex-col sm:flex-row items-center gap-2">
          <div class="relative flex-1 w-full">
            <Search size={13} aria-hidden="true" class="absolute left-2.5 top-2.5 text-slate-500" />
            <input
              type="text"
              name="browseModalSearch"
              autocomplete="off"
              spellcheck="false"
              bind:value={browseModal.search}
              aria-label="按规则名模糊检索"
              oninput={() => {
                modalDisplayLimit = 240;
              }}
              placeholder="按规则名模糊检索…"
              class="field w-full rounded py-1.5 pl-8 pr-3 text-xs font-mono"
            />
          </div>
          <div class="flex items-center gap-1.5 shrink-0 self-end sm:self-auto">
            <button
              type="button"
              onclick={() => {
                for (const r of modalFilteredRules) {
                  if (!isTagSelected(p, r.tag)) {
                    toggleProviderTag(pIdx, r.tag);
                  }
                }
              }}
              class="btn btn-secondary tabular-nums"
            >
              全选当前过滤 ({modalFilteredRules.length})
            </button>
            <button type="button" onclick={() => clearProviderTags(pIdx)} class="btn btn-secondary">
              清空本源已选
            </button>
          </div>
        </div>

        <!-- A-Z Alphabet Quick Bar -->
        <div class="flex flex-wrap items-center gap-1 text-[11px] font-mono pt-1">
          {#each ALPHABET_LIST as letter}
            <button
              type="button"
              aria-pressed={browseModal.letterFilter === letter}
              onclick={() => {
                browseModal.letterFilter = letter;
                modalDisplayLimit = 240;
              }}
              class="px-1.5 py-0.5 rounded transition-colors {browseModal.letterFilter === letter
                ? 'bg-slate-200 text-slate-950 font-semibold'
                : 'text-slate-400 hover:text-slate-200 hover:bg-slate-800'}"
            >
              {letter}
            </button>
          {/each}
        </div>
      </div>

      <!-- Modal Rules Grid -->
      <div class="flex-1 overflow-y-auto overscroll-contain p-3.5 space-y-2">
        {#if modalFilteredRules.length === 0}
          <div class="py-12 text-center text-slate-500 font-mono text-xs">
            没有找到匹配的规则条目
          </div>
        {:else}
          {@const visibleModalRules = modalFilteredRules.slice(0, modalDisplayLimit)}
          <div class="grid grid-cols-1 sm:grid-cols-2 md:grid-cols-3 gap-2">
            {#each visibleModalRules as r (r.tag)}
              {@const isChecked = isTagSelected(p, r.tag)}
              {@const isRef = referencedRuleTagSet.has(finalRuleTag(p?.tag_prefix, r.tag))}
              <button
                type="button"
                aria-pressed={isChecked}
                onclick={() => toggleProviderTag(pIdx, r.tag)}
                class="px-2.5 py-2 rounded-lg border text-left transition-colors [content-visibility:auto] flex items-center justify-between gap-1.5 cursor-pointer {isChecked
                  ? 'bg-emerald-950/40 border-emerald-500/70 text-emerald-200'
                  : 'bg-slate-950/80 border-slate-800 text-slate-300 hover:border-slate-700'}"
              >
                <div class="truncate">
                  <span class="font-mono font-bold">{finalRuleTag(p?.tag_prefix, r.tag)}</span>
                  {#if r.raw_name && r.raw_name !== r.tag}
                    <span class="text-[10px] text-slate-500 block truncate">{r.raw_name}</span>
                  {/if}
                </div>

                <div class="flex items-center gap-1.5 shrink-0">
                  {#if isRef}
                    <span
                      class="px-1 py-0.5 rounded bg-slate-800 text-slate-200 border border-slate-600 text-[10px]"
                      title="已在当前模板路由或 DNS 中被引用">已引用</span
                    >
                  {/if}
                  {#if isChecked}
                    <CheckSquare size={14} class="text-emerald-400" aria-hidden="true" />
                  {:else}
                    <Square size={14} class="text-slate-600" aria-hidden="true" />
                  {/if}
                </div>
              </button>
            {/each}
          </div>

          {#if modalFilteredRules.length > modalDisplayLimit}
            <div class="pt-3 pb-1 text-center flex items-center justify-center gap-2">
              <button
                type="button"
                onclick={() => {
                  modalDisplayLimit += 240;
                }}
                class="btn btn-secondary font-mono tabular-nums"
              >
                加载更多 (+240 条，已显示 {visibleModalRules.length} / {modalFilteredRules.length})
              </button>
              <button
                type="button"
                onclick={() => {
                  modalDisplayLimit = modalFilteredRules.length;
                }}
                class="btn btn-secondary"
              >
                全部显示
              </button>
            </div>
          {/if}
        {/if}
      </div>

      <!-- Modal Footer -->
      <div class="p-3 bg-slate-950 border-t border-slate-800 flex items-center justify-between">
        <span class="text-slate-300 font-mono tabular-nums">
          当前规则源已启用 <span class="text-emerald-400 font-bold"
            >{ruleTagList(p?.tag).length}</span
          > 条规则
        </span>
        <button type="button" onclick={closeBrowseModal} class="btn btn-secondary"> 完成 </button>
      </div>
    </div>
  {/if}
</dialog>
