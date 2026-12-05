import { cloneJson } from './jsonUtils.js';

// Leading (?i) is not stored. Preview and expand.rs both match case-insensitively.

function canonicalPattern(raw) {
  let text = typeof raw === 'string' ? raw.trim() : '';
  if (text.startsWith('{') && text.endsWith('}') && text.length >= 2) {
    text = text.slice(1, -1).trim();
  }
  while (text.startsWith('(?i)')) {
    text = text.slice(4).trim();
  }
  return text;
}

export function validateNodeGroupRegex(raw) {
  const source = canonicalPattern(raw);
  if (!source) return '';
  if (/\(\?(?:[!=]|<=|<!)/.test(source)) {
    return '不支持先行/后行断言语法（如 (?=...) 或 (?!...)）';
  }
  if (/\\[1-9]/.test(source)) {
    return '不支持反向引用语法（如 \\1）';
  }
  try {
    new RegExp(source, 'i');
    return '';
  } catch (err) {
    return `正则表达式语法错误: ${err.message}`;
  }
}

export function normalizeTemplateContent(content) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  if (!Array.isArray(next.policy_groups)) next.policy_groups = [];
  return next;
}

export function displayPattern(outbounds) {
  if (!Array.isArray(outbounds) || outbounds.length === 0) return '';
  const first = outbounds[0];
  if (typeof first !== 'string') return '';
  return canonicalPattern(first);
}

export const NODE_GROUP_REGEX_PRESETS = [
  { label: '所有节点', pattern: '.*', desc: '匹配当前生效的全部代理节点' },
  { label: '香港', pattern: '港|香港|hk|hongkong|hong kong', desc: '匹配香港节点' },
  { label: '台湾', pattern: '台|台湾|tw|taiwan', desc: '匹配台湾节点' },
  { label: '日本', pattern: '日本|jp|japan', desc: '匹配日本节点' },
  { label: '新加坡', pattern: '新加坡|新|sg|singapore', desc: '匹配新加坡节点' },
  { label: '美国', pattern: '美国|美|\\bus\\b|unitedstates|united states', desc: '匹配美国节点' },
];

export function moveUserPolicyGroup(content, fromIndex, toIndex) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  const groups = next.policy_groups;
  if (!Array.isArray(groups)) return next;

  const userIndices = [];
  groups.forEach((g, idx) => {
    if (g && g.type !== 'direct') {
      userIndices.push(idx);
    }
  });

  if (
    fromIndex < 0 ||
    fromIndex >= userIndices.length ||
    toIndex < 0 ||
    toIndex >= userIndices.length ||
    fromIndex === toIndex
  ) {
    return next;
  }

  const realFrom = userIndices[fromIndex];
  const [moved] = groups.splice(realFrom, 1);

  const nextUserIndices = [];
  groups.forEach((g, idx) => {
    if (g && g.type !== 'direct') {
      nextUserIndices.push(idx);
    }
  });

  let realTo;
  if (nextUserIndices.length === 0) {
    realTo = 0;
  } else if (toIndex < nextUserIndices.length) {
    realTo = nextUserIndices[toIndex];
  } else {
    realTo = nextUserIndices[nextUserIndices.length - 1] + 1;
  }

  groups.splice(realTo, 0, moved);
  return next;
}

export function moveNodeGroup(content, fromIndex, toIndex) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  const groups = next.node_groups;
  if (!Array.isArray(groups)) return next;
  if (
    fromIndex < 0 ||
    fromIndex >= groups.length ||
    toIndex < 0 ||
    toIndex >= groups.length ||
    fromIndex === toIndex
  ) {
    return next;
  }
  const [moved] = groups.splice(fromIndex, 1);
  groups.splice(toIndex, 0, moved);
  return next;
}

export function writeNodeGroupPattern(content, index, rawInput) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  const groups = next.node_groups;
  if (!Array.isArray(groups) || index < 0 || index >= groups.length) return next;
  const group = groups[index];
  if (!group || typeof group !== 'object' || Array.isArray(group)) return next;
  const text = canonicalPattern(rawInput);
  group.outbounds = text ? [`{${text}}`] : [];
  return next;
}

export function updateNodeGroupField(content, index, patch = {}) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  const groups = next.node_groups;
  if (!Array.isArray(groups) || index < 0 || index >= groups.length) return next;
  const group = groups[index];
  if (!group || typeof group !== 'object' || Array.isArray(group)) return next;

  if (Object.hasOwn(patch, 'tag')) {
    group.tag = String(patch.tag ?? '');
  }
  if (Object.hasOwn(patch, 'type')) {
    const nextType = patch.type === 'selector' ? 'selector' : 'urltest';
    group.type = nextType;
    if (nextType === 'selector') {
      delete group.tolerance;
      delete group.interval;
      delete group.url;
      delete group.idle_timeout;
    } else {
      delete group.default;
    }
  }
  if (Object.hasOwn(patch, 'tolerance')) {
    const trimmedTol = String(patch.tolerance ?? '').trim();
    if (!trimmedTol || Number.isNaN(Number(trimmedTol))) {
      delete group.tolerance;
    } else {
      group.tolerance = Number(trimmedTol);
    }
  }
  if (Object.hasOwn(patch, 'interval')) {
    const text = String(patch.interval ?? '').trim();
    if (text) group.interval = text;
    else delete group.interval;
  }
  if (Object.hasOwn(patch, 'url')) {
    const text = String(patch.url ?? '').trim();
    if (text) group.url = text;
    else delete group.url;
  }
  if (Object.hasOwn(patch, 'idle_timeout')) {
    const text = String(patch.idle_timeout ?? '').trim();
    if (text) group.idle_timeout = text;
    else delete group.idle_timeout;
  }
  if (Object.hasOwn(patch, 'default')) {
    const text = String(patch.default ?? '').trim();
    if (text) group.default = text;
    else delete group.default;
  }
  if (Object.hasOwn(patch, 'interrupt_exist_connections')) {
    group.interrupt_exist_connections = Boolean(patch.interrupt_exist_connections);
  }
  return next;
}

export function addNodeGroup(content, item = null) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  if (!Array.isArray(next.node_groups)) next.node_groups = [];
  const defaultItem = item || {
    tag: `新节点分组 ${next.node_groups.length + 1}`,
    type: 'urltest',
    outbounds: ['{.*}'],
  };
  next.node_groups.push(cloneJson(defaultItem));
  return next;
}

export function removeNodeGroup(content, index) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  if (!Array.isArray(next.node_groups) || index < 0 || index >= next.node_groups.length) {
    return next;
  }
  next.node_groups.splice(index, 1);
  return next;
}

export function addPolicyGroup(content, item = null) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  if (!Array.isArray(next.policy_groups)) next.policy_groups = [];
  let defaultItem = item;
  if (!defaultItem) {
    const userCount = next.policy_groups.filter((g) => g && g.type !== 'direct').length;
    const directTag = next.policy_groups.find((g) => g && g.type === 'direct')?.tag || '';
    const firstCand = next.node_groups?.[0]?.tag || directTag || next.endpoints?.[0]?.tag || '';
    defaultItem = {
      tag: `新策略组 ${userCount + 1}`,
      type: 'selector',
      outbounds: firstCand ? [firstCand] : [],
      ...(firstCand ? { default: firstCand } : {}),
    };
  }
  next.policy_groups.push(cloneJson(defaultItem));
  return next;
}

export function removePolicyGroup(content, index) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  if (!Array.isArray(next.policy_groups) || index < 0 || index >= next.policy_groups.length) {
    return next;
  }
  const target = next.policy_groups[index];
  if (
    target?.type === 'direct' &&
    next.policy_groups.filter((g) => g && g.type === 'direct').length <= 1
  ) {
    return next;
  }
  next.policy_groups.splice(index, 1);
  return next;
}

export function updatePolicyGroupField(content, index, patch = {}) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  const groups = next.policy_groups;
  if (!Array.isArray(groups) || index < 0 || index >= groups.length) return next;
  const group = groups[index];
  if (!group || typeof group !== 'object' || Array.isArray(group)) return next;

  if (Object.hasOwn(patch, 'tag')) {
    group.tag = String(patch.tag ?? '');
  }
  if (Object.hasOwn(patch, 'type') && group.type !== 'direct') {
    const nextType = patch.type === 'urltest' ? 'urltest' : 'selector';
    group.type = nextType;
    if (nextType === 'selector') {
      delete group.tolerance;
      delete group.interval;
      delete group.url;
      delete group.idle_timeout;
    } else {
      delete group.default;
    }
  }
  if (Object.hasOwn(patch, 'outbounds') && Array.isArray(patch.outbounds)) {
    group.outbounds = patch.outbounds.slice();
    if (group.default && !group.outbounds.includes(group.default)) {
      delete group.default;
    }
  }
  if (Object.hasOwn(patch, 'default')) {
    const text = String(patch.default ?? '').trim();
    if (text && Array.isArray(group.outbounds) && group.outbounds.includes(text)) {
      group.default = text;
    } else {
      delete group.default;
    }
  }
  if (Object.hasOwn(patch, 'tolerance')) {
    const trimmedTol = String(patch.tolerance ?? '').trim();
    if (!trimmedTol || Number.isNaN(Number(trimmedTol))) {
      delete group.tolerance;
    } else {
      group.tolerance = Number(trimmedTol);
    }
  }
  if (Object.hasOwn(patch, 'interval')) {
    const text = String(patch.interval ?? '').trim();
    if (text) group.interval = text;
    else delete group.interval;
  }
  if (Object.hasOwn(patch, 'url')) {
    const text = String(patch.url ?? '').trim();
    if (text) group.url = text;
    else delete group.url;
  }
  if (Object.hasOwn(patch, 'interrupt_exist_connections')) {
    group.interrupt_exist_connections = Boolean(patch.interrupt_exist_connections);
  }
  return next;
}

export function togglePolicyGroupCandidate(content, index, targetTag) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const group = content.policy_groups?.[index];
  if (!group || group.type === 'direct') return content;
  const list = Array.isArray(group.outbounds) ? group.outbounds : [];
  const nextList = list.includes(targetTag)
    ? list.filter((t) => t !== targetTag)
    : [...list, targetTag];
  return updatePolicyGroupField(content, index, { outbounds: nextList });
}

export function matchNodeTags(patternText, tags) {
  const source = canonicalPattern(patternText);
  const seen = new Set();
  const unique = [];
  for (const tag of tags || []) {
    if (tag == null) continue;
    const value = String(tag);
    if (!value || seen.has(value)) continue;
    seen.add(value);
    unique.push(value);
  }
  if (!source) return { ok: true, error: '', tags: [] };
  const err = validateNodeGroupRegex(source);
  if (err) return { ok: false, error: err, tags: [] };
  const expression = new RegExp(source, 'i');
  return { ok: true, error: '', tags: unique.filter((tag) => expression.test(tag)) };
}

export function ruleTagList(raw) {
  const items = Array.isArray(raw) ? raw : typeof raw === 'string' ? [raw] : [];
  const tags = [];
  for (const item of items) {
    if (typeof item !== 'string') continue;
    const tag = item.trim();
    if (tag) tags.push(tag);
  }
  return tags;
}

function ruleSources(content) {
  return content && Array.isArray(content.rule_sets) ? content.rule_sets : [];
}

export function ruleSourceDetour(source) {
  const detour = source?.http_client?.detour;
  return typeof detour === 'string' && detour.trim() ? detour.trim() : '';
}

export function defaultRuleSourceDetour(content) {
  const direct = (content?.policy_groups || []).find((g) => g?.type === 'direct' && g?.tag);
  if (direct?.tag) return String(direct.tag);
  const firstPolicy = (content?.policy_groups || []).find((g) => g?.tag);
  if (firstPolicy?.tag) return String(firstPolicy.tag);
  const firstNodeGroup = (content?.node_groups || []).find((g) => g?.tag);
  if (firstNodeGroup?.tag) return String(firstNodeGroup.tag);
  return '';
}

export function writeRuleSourceDetour(content, index, detour) {
  return replaceRuleSource(content, index, (current) => {
    const trimmed = typeof detour === 'string' ? detour.trim() : '';
    if (trimmed) {
      current.http_client = { detour: trimmed };
    } else {
      delete current.http_client;
    }
    return current;
  });
}

export function finalRuleTag(prefix, rawTag) {
  const raw = typeof rawTag === 'string' ? rawTag.trim() : '';
  if (!raw) return '';
  const pre = typeof prefix === 'string' ? prefix : '';
  if (!pre || raw.startsWith(pre)) return raw;
  return pre + raw;
}

export function isRuleTagSelected(source, rawTag) {
  const finalTag = finalRuleTag(source?.tag_prefix, rawTag);
  if (!finalTag) return false;
  return ruleTagList(source?.tag).includes(finalTag);
}

function replaceRuleSource(content, index, update) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const sources = content.rule_sets;
  if (!Array.isArray(sources) || index < 0 || index >= sources.length) return content;
  const source = sources[index];
  if (!source || typeof source !== 'object' || Array.isArray(source)) return content;
  const next = cloneJson(content);
  next.rule_sets[index] = update(next.rule_sets[index]);
  return next;
}

export function toggleRuleSourceTag(content, index, rawTag) {
  const sources = ruleSources(content);
  const source = sources[index];
  const finalTag = finalRuleTag(source?.tag_prefix, rawTag);
  if (!finalTag) return content;
  return replaceRuleSource(content, index, (current) => {
    const tags = ruleTagList(current.tag);
    current.tag = tags.includes(finalTag)
      ? tags.filter((tag) => tag !== finalTag)
      : [...tags, finalTag];
    return current;
  });
}

export function removeRuleSourceTag(content, index, storedTag) {
  const tag = typeof storedTag === 'string' ? storedTag.trim() : '';
  if (!tag) return content;
  return replaceRuleSource(content, index, (current) => {
    current.tag = ruleTagList(current.tag).filter((item) => item !== tag);
    return current;
  });
}

export function clearRuleSourceTags(content, index) {
  return replaceRuleSource(content, index, (current) => {
    current.tag = [];
    return current;
  });
}

export function definedRuleTags(content) {
  const tags = [];
  const push = (raw) => {
    for (const tag of ruleTagList(raw)) {
      if (!tags.includes(tag)) tags.push(tag);
    }
  };
  for (const source of ruleSources(content)) push(source?.tag);
  return tags;
}

export function collidingRuleTags(content) {
  const counts = new Map();
  for (const source of ruleSources(content)) {
    for (const tag of ruleTagList(source?.tag)) {
      counts.set(tag, (counts.get(tag) || 0) + 1);
    }
  }
  return [...counts.entries()].filter(([, count]) => count > 1).map(([tag]) => tag);
}

function walkRules(rules, visitor) {
  if (!Array.isArray(rules)) return;
  rules.forEach((rule, idx) => {
    if (!rule || typeof rule !== 'object' || Array.isArray(rule)) return;
    visitor(rule, idx);
    if (rule.type === 'logical' && Array.isArray(rule.rules)) {
      walkRules(rule.rules, (sub) => visitor(sub, idx));
    }
  });
}

export function referencedRuleTags(content) {
  const tags = [];
  const pushRule = (rule) => {
    for (const tag of ruleTagList(rule?.rule_set)) {
      if (!tags.includes(tag)) tags.push(tag);
    }
  };
  walkRules(content?.route?.rules, pushRule);
  walkRules(content?.dns?.rules, pushRule);
  return tags;
}

export function findProfilesUsingTemplate(templateId, profiles) {
  if (!templateId || !Array.isArray(profiles)) return [];
  return profiles.filter((p) => p && p.templateId === templateId);
}

export function findPolicyGroupsUsingNodeGroup(nodeGroupTag, content) {
  const tag = typeof nodeGroupTag === 'string' ? nodeGroupTag.trim() : '';
  if (!tag || !content || typeof content !== 'object') return [];
  const groups = Array.isArray(content.policy_groups) ? content.policy_groups : [];
  return groups
    .filter((g) => g && Array.isArray(g.outbounds) && g.outbounds.includes(tag))
    .map((g) => g.tag || '未命名策略组');
}

export function findReferencesToOutbound(targetTag, content) {
  const tag = typeof targetTag === 'string' ? targetTag.trim() : '';
  if (!tag || !content || typeof content !== 'object') return [];
  const refs = [];

  for (const pg of Array.isArray(content.policy_groups) ? content.policy_groups : []) {
    if (pg && Array.isArray(pg.outbounds) && pg.outbounds.includes(tag)) {
      refs.push(`出站策略组「${pg.tag || '未命名策略组'}」`);
    }
  }

  const routeRules = Array.isArray(content.route?.rules) ? content.route.rules : [];
  routeRules.forEach((rule, idx) => {
    if (rule?.outbound === tag) {
      refs.push(`第 ${idx + 1} 条分流规则`);
    }
  });

  if (content.route?.final === tag) {
    refs.push('路由兜底默认出站 (route.final)');
  }

  const dnsServers = Array.isArray(content.dns?.servers) ? content.dns.servers : [];
  dnsServers.forEach((server) => {
    if (server?.detour === tag) {
      refs.push(`DNS 服务器「${server.tag || '未命名'}」的出站链路`);
    }
  });

  const ruleSourcesList = Array.isArray(content.rule_sets) ? content.rule_sets : [];
  ruleSourcesList.forEach((rs, idx) => {
    if (rs?.http_client?.detour === tag) {
      const firstTag = ruleTagList(rs.tag)[0] || `第 ${idx + 1} 个规则源`;
      refs.push(`规则源「${rs.name || firstTag}」下载出站`);
    }
  });

  return refs;
}

export function findRulesUsingPolicyGroup(policyGroupTag, content) {
  return findReferencesToOutbound(policyGroupTag, content);
}

export function findRulesUsingInbound(inboundTag, content) {
  const tag = typeof inboundTag === 'string' ? inboundTag.trim() : '';
  if (!tag || !content || typeof content !== 'object') return [];
  const refs = [];

  const seenIndices = new Set();
  walkRules(content.route?.rules, (rule, idx) => {
    if (seenIndices.has(idx)) return;
    const inbounds = Array.isArray(rule?.inbound)
      ? rule.inbound
      : typeof rule?.inbound === 'string'
        ? [rule.inbound]
        : [];
    if (inbounds.includes(tag)) {
      seenIndices.add(idx);
      refs.push(`第 ${idx + 1} 条分流规则`);
    }
  });

  return refs;
}

export function domainResolverServerTag(val) {
  if (typeof val === 'string') return val.trim();
  if (val && typeof val === 'object' && !Array.isArray(val) && typeof val.server === 'string') {
    return val.server.trim();
  }
  return '';
}

export function findRulesUsingDnsServer(serverTag, content) {
  const tag = typeof serverTag === 'string' ? serverTag.trim() : '';
  if (!tag || !content || typeof content !== 'object') return [];
  const refs = [];

  if (content.dns?.final === tag) {
    refs.push('默认 DNS (dns.final)');
  }

  const dnsRules = Array.isArray(content.dns?.rules) ? content.dns.rules : [];
  dnsRules.forEach((rule, idx) => {
    if (rule?.server === tag) {
      refs.push(`第 ${idx + 1} 条 DNS 规则`);
    }
  });

  const dnsServers = Array.isArray(content.dns?.servers) ? content.dns.servers : [];
  dnsServers.forEach((server) => {
    if (server?.tag !== tag) {
      if (server?.detour === tag) {
        refs.push(`DNS 服务器「${server.tag || '未命名'}」的出站连接`);
      }
      if (domainResolverServerTag(server?.domain_resolver) === tag) {
        refs.push(`DNS 服务器「${server.tag || '未命名'}」的上游解析器`);
      }
    }
  });

  if (domainResolverServerTag(content.route?.default_domain_resolver) === tag) {
    refs.push('路由默认域名解析器 (default_domain_resolver)');
  }

  const routeRules = Array.isArray(content.route?.rules) ? content.route.rules : [];
  routeRules.forEach((rule, idx) => {
    if (rule?.action === 'resolve' && rule?.server === tag) {
      refs.push(`第 ${idx + 1} 条路由分流规则 (resolve)`);
    }
  });

  return refs;
}

export function findRulesUsingRuleTag(ruleTag, content) {
  const tag = typeof ruleTag === 'string' ? ruleTag.trim() : '';
  if (!tag || !content || typeof content !== 'object') return [];
  const refs = [];
  const seenRoute = new Set();
  walkRules(content.route?.rules, (rule, idx) => {
    if (!seenRoute.has(idx) && ruleTagList(rule?.rule_set).includes(tag)) {
      seenRoute.add(idx);
      refs.push(`第 ${idx + 1} 条路由规则`);
    }
  });
  const seenDns = new Set();
  walkRules(content.dns?.rules, (rule, idx) => {
    if (!seenDns.has(idx) && ruleTagList(rule?.rule_set).includes(tag)) {
      seenDns.add(idx);
      refs.push(`第 ${idx + 1} 条 DNS 规则`);
    }
  });
  return refs;
}

export function validateTemplateContentLocal(content) {
  const errors = [];
  if (!content || typeof content !== 'object' || Array.isArray(content)) {
    return ['模板内容必须是 JSON 对象'];
  }

  if (Object.hasOwn(content, 'outbounds')) {
    errors.push('模板不能包含已废除的根级 outbounds 字段');
  }
  if (Object.hasOwn(content, 'http_clients')) {
    errors.push('模板不能直接包含编译期生成的 http_clients 字段');
  }

  const endpointTags = new Set();
  for (const ep of Array.isArray(content.endpoints) ? content.endpoints : []) {
    const tag = String(ep?.tag || '').trim();
    if (!tag) errors.push('存在未填写 Tag 的端点');
    else if (endpointTags.has(tag)) errors.push(`端点 Tag「${tag}」重名`);
    else endpointTags.add(tag);
  }

  const nodeGroupTags = new Set();
  for (const ng of Array.isArray(content.node_groups) ? content.node_groups : []) {
    const tag = String(ng?.tag || '').trim();
    if (!tag) {
      errors.push('存在未填写名称的节点分组');
      continue;
    }
    if (endpointTags.has(tag)) errors.push(`节点分组「${tag}」与端点 Tag 冲突`);
    if (nodeGroupTags.has(tag)) errors.push(`节点分组「${tag}」重名`);
    else nodeGroupTags.add(tag);

    if (!Array.isArray(ng.outbounds) || ng.outbounds.length === 0) {
      errors.push(`节点分组「${tag}」缺少匹配正则`);
    } else {
      for (const pat of ng.outbounds) {
        if (!canonicalPattern(pat)) {
          errors.push(`节点分组「${tag}」正则表达式不能为空`);
          continue;
        }
        const regexErr = validateNodeGroupRegex(pat);
        if (regexErr) errors.push(`节点分组「${tag}」正则不合法: ${regexErr}`);
      }
    }
  }

  const policyGroups = Array.isArray(content.policy_groups) ? content.policy_groups : [];
  const policyGroupTags = new Set();
  const directTags = new Set();

  for (const pg of policyGroups) {
    const tag = String(pg?.tag || '').trim();
    if (!tag) {
      errors.push('存在未填写名称的出站策略组');
      continue;
    }
    if (nodeGroupTags.has(tag)) errors.push(`出站策略组「${tag}」与节点分组名称冲突`);
    if (endpointTags.has(tag)) errors.push(`出站策略组「${tag}」与端点 Tag 冲突`);
    if (policyGroupTags.has(tag)) errors.push(`出站策略组「${tag}」重名`);
    else policyGroupTags.add(tag);

    if (pg?.type === 'direct') directTags.add(tag);
    else if (pg?.type === 'block') errors.push(`出站策略组「${tag}」使用了已废除的 block 类型`);
  }

  if (directTags.size === 0) {
    errors.push('出站策略组必须至少保留一个 direct 直连出站');
  }

  for (const pg of policyGroups) {
    if (!pg || pg.type === 'direct' || pg.type === 'block') continue;
    const tag = String(pg.tag || '').trim() || '未命名';
    if (!Array.isArray(pg.outbounds) || pg.outbounds.length === 0) {
      errors.push(`出站策略组「${tag}」未选择任何候选目标`);
    } else {
      for (const target of pg.outbounds) {
        if (!nodeGroupTags.has(target) && !directTags.has(target) && !endpointTags.has(target)) {
          errors.push(`出站策略组「${tag}」引用了未定义目标「${target}」`);
        }
      }
      if (pg.type === 'selector' && pg.default && !pg.outbounds.includes(pg.default)) {
        errors.push(`出站策略组「${tag}」默认选中「${pg.default}」不在候选列表中`);
      }
    }
  }

  const outboundTargets = new Set([...policyGroupTags, ...nodeGroupTags, ...endpointTags]);

  for (const inbound of Array.isArray(content.inbounds) ? content.inbounds : []) {
    const tag = String(inbound?.tag || '').trim() || '未命名';
    for (const removed of ['sniff', 'sniff_override_destination', 'domain_strategy']) {
      if (Object.hasOwn(inbound || {}, removed)) {
        errors.push(`入站「${tag}」包含 sing-box 1.14 已移除字段 ${removed}`);
      }
    }
    if (inbound?.type === 'tun') {
      for (const removed of ['inet4_address', 'inet6_address']) {
        if (Object.hasOwn(inbound, removed)) {
          errors.push(`TUN 入站「${tag}」包含已移除字段 ${removed}，请使用 address`);
        }
      }
    }
    if (
      inbound?.tls &&
      typeof inbound.tls === 'object' &&
      !Array.isArray(inbound.tls) &&
      Object.hasOwn(inbound.tls, 'acme')
    ) {
      errors.push(`入站「${tag}」包含 sing-box 1.14 已移除字段 tls.acme`);
    }
  }

  if (content.experimental?.cache_file) {
    for (const removed of ['store_rdrc', 'rdrc_timeout']) {
      if (Object.hasOwn(content.experimental.cache_file, removed)) {
        errors.push(`cache_file 包含 sing-box 1.14 已移除字段 ${removed}`);
      }
    }
  }

  const dnsServerTags = new Set();
  if (content.dns && typeof content.dns === 'object') {
    if (Object.hasOwn(content.dns, 'independent_cache')) {
      errors.push('DNS 包含 sing-box 1.14 已移除字段 independent_cache');
    }
    if (Object.hasOwn(content.dns, 'fakeip')) {
      errors.push('DNS 包含旧版 dns.fakeip 对象，请改用 type: "fakeip" 服务器');
    }
    for (const srv of Array.isArray(content.dns.servers) ? content.dns.servers : []) {
      const tag = String(srv?.tag || '').trim();
      if (!tag) errors.push('存在未填写 Tag 的 DNS 服务器');
      else if (dnsServerTags.has(tag)) errors.push(`DNS 服务器「${tag}」重名`);
      else dnsServerTags.add(tag);
      if (srv && Object.hasOwn(srv, 'address')) {
        errors.push(`DNS 服务器「${tag || '未命名'}」使用了已移除的旧版 address 字段`);
      }
    }
    for (const srv of Array.isArray(content.dns.servers) ? content.dns.servers : []) {
      const tag = String(srv?.tag || '').trim() || '未命名';
      if (srv?.detour && !outboundTargets.has(srv.detour)) {
        errors.push(`DNS 服务器「${tag}」detour 引用了未定义出站「${srv.detour}」`);
      }
      const resolver = domainResolverServerTag(srv?.domain_resolver);
      if (resolver) {
        if (resolver === tag) errors.push(`DNS 服务器「${tag}」domain_resolver 不能指向自身`);
        else if (!dnsServerTags.has(resolver)) {
          errors.push(`DNS 服务器「${tag}」domain_resolver 引用了未定义 DNS「${resolver}」`);
        }
      }
    }
    if (content.dns.final && !dnsServerTags.has(content.dns.final)) {
      errors.push(`默认 DNS (dns.final) 引用了未定义服务器「${content.dns.final}」`);
    }
  }

  const definedRules = new Set();
  for (const rs of Array.isArray(content.rule_sets) ? content.rule_sets : []) {
    for (const tag of ruleTagList(rs?.tag)) {
      if (definedRules.has(tag)) errors.push(`规则集 Tag「${tag}」重名`);
      else definedRules.add(tag);
    }
    if (rs && Object.hasOwn(rs, 'download_detour')) {
      errors.push('规则源使用了已移除的 download_detour，请改用 http_client.detour');
    }
    if (rs?.http_client?.detour && !outboundTargets.has(rs.http_client.detour)) {
      errors.push(`规则源下载出站引用了未定义目标「${rs.http_client.detour}」`);
    }
  }

  if (content.route && typeof content.route === 'object') {
    if (Object.hasOwn(content.route, 'rule_set')) {
      errors.push('路由不能包含旧版 route.rule_set，请使用顶层规则集');
    }
    if (Object.hasOwn(content.route, 'default_http_client')) {
      errors.push('模板不能直接包含编译期生成的 route.default_http_client');
    }
    if (content.route.final && !outboundTargets.has(content.route.final)) {
      errors.push(`路由兜底出站 (route.final) 引用了未定义目标「${content.route.final}」`);
    }
    const routeResolver = domainResolverServerTag(content.route.default_domain_resolver);
    if (routeResolver && !dnsServerTags.has(routeResolver)) {
      errors.push(`路由默认域名解析器引用了未定义 DNS「${routeResolver}」`);
    }
    walkRules(content.route.rules, (rule, idx) => {
      for (const rsTag of ruleTagList(rule?.rule_set)) {
        if (!definedRules.has(rsTag)) {
          errors.push(`第 ${idx + 1} 条路由规则引用了未定义规则集「${rsTag}」`);
        }
      }
      const action = typeof rule?.action === 'string' ? rule.action.trim() : '';
      if ((!action || action === 'route') && !rule?.outbound) {
        errors.push(`第 ${idx + 1} 条路由规则缺少目标出站 (outbound)`);
      }
      if (rule?.outbound && !outboundTargets.has(rule.outbound)) {
        errors.push(`第 ${idx + 1} 条路由规则引用了未定义出站「${rule.outbound}」`);
      }
      if (action === 'resolve' && rule?.server && !dnsServerTags.has(rule.server)) {
        errors.push(`第 ${idx + 1} 条路由 resolve 规则引用了未定义 DNS「${rule.server}」`);
      }
    });
  }

  walkRules(content.dns?.rules, (rule, idx) => {
    if (rule && Object.hasOwn(rule, 'outbound')) {
      errors.push(`第 ${idx + 1} 条 DNS 规则包含已移除字段 outbound`);
    }
    for (const rsTag of ruleTagList(rule?.rule_set)) {
      if (!definedRules.has(rsTag)) {
        errors.push(`第 ${idx + 1} 条 DNS 规则引用了未定义规则集「${rsTag}」`);
      }
    }
    const action = typeof rule?.action === 'string' ? rule.action.trim() : '';
    if ((!action || action === 'route') && !rule?.server) {
      errors.push(`第 ${idx + 1} 条 DNS 规则缺少目标服务器 (server)`);
    }
    if (rule?.server && !dnsServerTags.has(rule.server)) {
      errors.push(`第 ${idx + 1} 条 DNS 规则引用了未定义服务器「${rule.server}」`);
    }
  });

  return [...new Set(errors)];
}

export function syncRuleSourceUrlWithFormat(url, format) {
  if (!url || typeof url !== 'string') return url;
  if (format === 'source') {
    return url.replace(/\.srs($|[?#])/, '.json$1');
  }
  return url.replace(/\.json($|[?#])/, '.srs$1');
}

export function inferRuleSourceUrl(sourceUrl, format) {
  const raw = typeof sourceUrl === 'string' ? sourceUrl.trim() : '';
  if (!raw) return null;
  const ext = format === 'source' ? 'json' : 'srs';
  if (raw.includes('@')) {
    const [repoPart, tag] = raw.split('@');
    const cleanRepo = repoPart.replace(/^https?:\/\/github\.com\//, '').replace(/\.git$/, '');
    if (cleanRepo && tag) {
      return `https://github.com/${cleanRepo}/releases/download/${tag}/{tag}.${ext}`;
    }
  }
  if (raw.includes('#')) {
    const [repoPart, branchAndPath] = raw.split('#');
    const cleanRepo = repoPart.replace(/^https?:\/\/github\.com\//, '').replace(/\.git$/, '');
    if (cleanRepo && branchAndPath) {
      return `https://raw.githubusercontent.com/${cleanRepo}/${branchAndPath}/{tag}.${ext}`;
    }
  }
  return null;
}

export function setRuleSourceType(content, index, nextType) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  const rs = next.rule_sets?.[index];
  if (!rs || typeof rs !== 'object' || (rs.type || 'remote') === nextType) return content;

  rs.type = nextType;
  if (nextType === 'local') {
    rs.tag = ruleTagList(rs.tag)[0] || 'local-rules';
    rs.format = rs.format || 'binary';
    rs.path = rs.path || '';
    delete rs.url;
    delete rs.http_client;
    delete rs.update_interval;
    delete rs.source_url;
    delete rs.tag_prefix;
    delete rs.category;
    delete rs.preset_id;
    delete rs.rules;
  } else if (nextType === 'inline') {
    rs.tag = ruleTagList(rs.tag)[0] || 'inline-rules';
    rs.rules = Array.isArray(rs.rules) ? rs.rules : [];
    delete rs.url;
    delete rs.path;
    delete rs.format;
    delete rs.http_client;
    delete rs.update_interval;
    delete rs.source_url;
    delete rs.tag_prefix;
    delete rs.category;
    delete rs.preset_id;
  } else {
    rs.tag = ruleTagList(rs.tag);
    rs.format = rs.format || 'binary';
    rs.url = rs.url || '';
    delete rs.path;
    delete rs.rules;
  }
  return next;
}

export function updateRuleSourceField(content, index, patch = {}) {
  if (!content || typeof content !== 'object' || Array.isArray(content)) return content;
  const next = cloneJson(content);
  const rs = next.rule_sets?.[index];
  if (!rs || typeof rs !== 'object') return content;

  if (Object.hasOwn(patch, 'name')) rs.name = String(patch.name ?? '');
  if (Object.hasOwn(patch, 'preset_id')) rs.preset_id = String(patch.preset_id ?? '');
  if (Object.hasOwn(patch, 'tag_prefix')) rs.tag_prefix = String(patch.tag_prefix ?? '');
  if (Object.hasOwn(patch, 'category')) rs.category = String(patch.category ?? '');
  if (Object.hasOwn(patch, 'path')) rs.path = String(patch.path ?? '');
  if (Object.hasOwn(patch, 'tag')) rs.tag = patch.tag;
  if (Object.hasOwn(patch, 'rules') && Array.isArray(patch.rules)) rs.rules = patch.rules;
  if (Object.hasOwn(patch, 'format')) {
    rs.format = patch.format === 'source' ? 'source' : 'binary';
    if (!Object.hasOwn(patch, 'url') && rs.url) {
      rs.url = syncRuleSourceUrlWithFormat(rs.url, rs.format);
    }
  }
  if (Object.hasOwn(patch, 'source_url')) {
    rs.source_url = String(patch.source_url ?? '');
    if (!Object.hasOwn(patch, 'url')) {
      const inferred = inferRuleSourceUrl(rs.source_url, rs.format || 'binary');
      if (inferred) rs.url = inferred;
    }
  }
  if (Object.hasOwn(patch, 'url')) rs.url = String(patch.url ?? '');
  if (Object.hasOwn(patch, 'update_interval')) {
    const interval = String(patch.update_interval ?? '').trim();
    if (interval) rs.update_interval = interval;
    else delete rs.update_interval;
  }
  return next;
}

export function parseInlineRuleSetJson(rawText) {
  try {
    const parsed = JSON.parse(String(rawText ?? ''));
    if (!Array.isArray(parsed)) {
      return { ok: false, rules: null, error: 'rules 必须为 JSON 数组' };
    }
    return { ok: true, rules: parsed, error: '' };
  } catch {
    return { ok: false, rules: null, error: 'JSON 格式错误' };
  }
}

export function collectRuleSourceImpacts(tags, content) {
  const refs = new Set();
  for (const tag of Array.isArray(tags) ? tags : []) {
    for (const item of findRulesUsingRuleTag(tag, content)) {
      refs.add(`${tag}: ${item}`);
    }
  }
  return [...refs];
}

export function allRemoteRuleSetsOmitHttpClient(content) {
  const sets = Array.isArray(content?.rule_sets) ? content.rule_sets : [];
  const remotes = sets.filter((item) => !item?.type || item.type === 'remote');
  return remotes.length > 0 && remotes.every((item) => !ruleSourceDetour(item));
}
