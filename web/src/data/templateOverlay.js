import { cloneJson, isPlainObject } from './jsonUtils.js';
import {
  DNS_OVERRIDE_SCALARS,
  applyDnsScalarsToTarget,
  assertDnsScalarKey,
  canonicalJsonEqual,
  canonicalJsonKey,
  canonicalizeJson,
  compactDnsServers,
  computeDnsServerPatch,
  getBaseDnsServers,
  initialDnsScalarOverrideValue,
  isDnsScalarOverridden,
  mergeDnsServerPatch,
  normalizeDnsScalars,
  normalizeDnsServerPatchEntry,
  normalizeDnsServers,
  synthesizeDnsServers,
} from './templateOverlayDns.js';

export {
  DNS_OVERRIDE_SCALARS,
  canonicalJsonEqual,
  canonicalJsonKey,
  canonicalizeJson,
  computeDnsServerPatch,
  getBaseDnsServers,
  isDnsScalarOverridden,
  mergeDnsServerPatch,
};

export const WHOLE_OVERRIDE_MODULES = [
  'inbounds',
  'endpoints',
  'log',
  'experimental',
  'ntp',
  'certificate',
  'services',
];

export const ROUTE_OVERRIDE_SCALARS = ['final', 'default_domain_resolver', 'auto_detect_interface'];

export const READONLY_INHERITED_SUBTABS = ['node_groups', 'policy_groups', 'rule_sets'];

const WHOLE_OVERRIDE_SET = new Set(WHOLE_OVERRIDE_MODULES);
const ROUTE_OVERRIDE_SET = new Set(ROUTE_OVERRIDE_SCALARS);
const READONLY_INHERITED_SET = new Set(READONLY_INHERITED_SUBTABS);
const ARRAY_MODULES = new Set(['inbounds', 'endpoints', 'services']);
const RULE_SCOPES = new Set(['route', 'dns']);
const RULE_POSITIONS = new Set(['prepend', 'append']);

function normalizeRuleList(raw) {
  const pickObjects = (list) =>
    Array.isArray(list) ? list.filter(isPlainObject).map(cloneJson) : [];
  return {
    prepend: pickObjects(raw?.prepend),
    append: pickObjects(raw?.append),
    suppress: pickObjects(raw?.suppress),
  };
}

function compactRuleList(rules) {
  const out = {};
  if (rules.prepend.length > 0) out.prepend = rules.prepend;
  if (rules.append.length > 0) out.append = rules.append;
  if (rules.suppress.length > 0) out.suppress = rules.suppress;
  return out;
}

export function isDerivedTemplate(template) {
  return typeof template?.baseTemplateId === 'string' && template.baseTemplateId.trim().length > 0;
}

export function isReadOnlyInheritedSubTab(template, subTab) {
  return isDerivedTemplate(template) && READONLY_INHERITED_SET.has(subTab);
}

export function overriddenModuleMap(overlay) {
  const map = {};
  for (const key of WHOLE_OVERRIDE_MODULES) {
    map[key] = isModuleOverridden(overlay, key);
  }
  return map;
}

export function normalizeOverlay(overlay) {
  const modules = {};
  const rawModules = overlay?.modules;
  if (isPlainObject(rawModules)) {
    for (const [key, value] of Object.entries(rawModules)) {
      if (!WHOLE_OVERRIDE_SET.has(key)) continue;
      if (value === undefined) continue;
      modules[key] = value === null ? null : cloneJson(value);
    }
  }

  const out = { modules };

  const rawRoute = overlay?.route;
  if (isPlainObject(rawRoute)) {
    const routeOut = {};
    if (isPlainObject(rawRoute.scalars)) {
      const scalars = {};
      for (const key of ROUTE_OVERRIDE_SCALARS) {
        if (!Object.hasOwn(rawRoute.scalars, key)) continue;
        const value = rawRoute.scalars[key];
        if (value === undefined) continue;
        scalars[key] = value === null ? null : cloneJson(value);
      }
      if (Object.keys(scalars).length > 0) {
        routeOut.scalars = scalars;
      }
    }
    const routeRules = compactRuleList(normalizeRuleList(rawRoute.rules));
    if (Object.keys(routeRules).length > 0) {
      routeOut.rules = routeRules;
    }
    if (Object.keys(routeOut).length > 0) {
      out.route = routeOut;
    }
  }

  const rawDns = overlay?.dns;
  if (isPlainObject(rawDns)) {
    const dnsOut = {};
    const scalars = normalizeDnsScalars(rawDns.scalars);
    if (Object.keys(scalars).length > 0) {
      dnsOut.scalars = scalars;
    }
    const dnsServers = compactDnsServers(normalizeDnsServers(rawDns.servers));
    if (Object.keys(dnsServers).length > 0) {
      dnsOut.servers = dnsServers;
    }
    const dnsRules = compactRuleList(normalizeRuleList(rawDns.rules));
    if (Object.keys(dnsRules).length > 0) {
      dnsOut.rules = dnsRules;
    }
    if (Object.keys(dnsOut).length > 0) {
      out.dns = dnsOut;
    }
  }

  return out;
}

function extractNormalizedRouteOverlay(normalized) {
  return {
    scalars: normalized.route?.scalars ? cloneJson(normalized.route.scalars) : {},
    rules: normalizeRuleList(normalized.route?.rules),
  };
}

function extractNormalizedDnsOverlay(normalized) {
  return {
    scalars: normalized.dns?.scalars ? cloneJson(normalized.dns.scalars) : {},
    servers: normalizeDnsServers(normalized.dns?.servers),
    rules: normalizeRuleList(normalized.dns?.rules),
  };
}

export function readRouteOverlay(overlay) {
  return extractNormalizedRouteOverlay(normalizeOverlay(overlay));
}

export function readDnsOverlay(overlay) {
  return extractNormalizedDnsOverlay(normalizeOverlay(overlay));
}

function assertRuleScope(scope) {
  if (!RULE_SCOPES.has(scope)) {
    throw new Error(`不支持的规则 Overlay 作用域: ${scope}`);
  }
}

function assertRulePosition(position) {
  if (!RULE_POSITIONS.has(position)) {
    throw new Error(`不支持的规则插入位置: ${position}`);
  }
}

function assertRouteScalarKey(key) {
  if (!ROUTE_OVERRIDE_SET.has(key)) {
    throw new Error(`不支持的 route 标量覆写字段: ${key}`);
  }
}

function withRouteOverlay(overlay, routeOverlay) {
  const normalized = normalizeOverlay(overlay);
  return normalizeOverlay({
    ...normalized,
    route: routeOverlay,
  });
}

function withDnsOverlay(overlay, dnsOverlay) {
  const normalized = normalizeOverlay(overlay);
  return normalizeOverlay({
    ...normalized,
    dns: dnsOverlay,
  });
}

function updateScopeRules(overlay, scope, updater) {
  assertRuleScope(scope);
  if (scope === 'route') {
    const route = readRouteOverlay(overlay);
    return withRouteOverlay(overlay, {
      ...route,
      rules: updater(route.rules),
    });
  }
  const dns = readDnsOverlay(overlay);
  return withDnsOverlay(overlay, {
    ...dns,
    rules: updater(dns.rules),
  });
}

export function isRouteScalarOverridden(overlay, key) {
  return Boolean(
    ROUTE_OVERRIDE_SET.has(key) &&
    overlay?.route?.scalars &&
    Object.hasOwn(overlay.route.scalars, key),
  );
}

export function setRouteScalarOverride(overlay, key, value) {
  assertRouteScalarKey(key);
  const route = readRouteOverlay(overlay);
  return withRouteOverlay(overlay, {
    ...route,
    scalars: {
      ...route.scalars,
      [key]: value === null || value === undefined ? null : cloneJson(value),
    },
  });
}

export function beginRouteScalarOverride(overlay, baseContent, key) {
  assertRouteScalarKey(key);
  const baseRoute = baseContent?.route;
  let initialValue = null;
  if (key === 'final') {
    initialValue = typeof baseRoute?.final === 'string' ? baseRoute.final : null;
  } else if (key === 'default_domain_resolver') {
    initialValue =
      baseRoute?.default_domain_resolver != null
        ? cloneJson(baseRoute.default_domain_resolver)
        : null;
  } else if (key === 'auto_detect_interface') {
    initialValue =
      typeof baseRoute?.auto_detect_interface === 'boolean'
        ? baseRoute.auto_detect_interface
        : false;
  }
  return setRouteScalarOverride(overlay, key, initialValue);
}

export function clearRouteScalarOverride(overlay, key) {
  assertRouteScalarKey(key);
  const route = readRouteOverlay(overlay);
  if (!Object.hasOwn(route.scalars, key)) {
    return normalizeOverlay(overlay);
  }
  const scalars = { ...route.scalars };
  delete scalars[key];
  return withRouteOverlay(overlay, { ...route, scalars });
}

export function setDnsScalarOverride(overlay, key, value) {
  assertDnsScalarKey(key);
  const dns = readDnsOverlay(overlay);
  return withDnsOverlay(overlay, {
    ...dns,
    scalars: {
      ...dns.scalars,
      [key]: value === null || value === undefined ? null : cloneJson(value),
    },
  });
}

export function beginDnsScalarOverride(overlay, baseContent, key) {
  return setDnsScalarOverride(overlay, key, initialDnsScalarOverrideValue(baseContent, key));
}

export function clearDnsScalarOverride(overlay, key) {
  assertDnsScalarKey(key);
  const dns = readDnsOverlay(overlay);
  if (!Object.hasOwn(dns.scalars, key)) {
    return normalizeOverlay(overlay);
  }
  const scalars = { ...dns.scalars };
  delete scalars[key];
  return withDnsOverlay(overlay, { ...dns, scalars });
}

function updateDnsServers(overlay, updater) {
  const dns = readDnsOverlay(overlay);
  return withDnsOverlay(overlay, {
    ...dns,
    servers: updater(dns.servers),
  });
}

export function isBaseDnsServerSuppressed(overlay, tag) {
  const target = String(tag || '').trim();
  if (!target) return false;
  return readDnsOverlay(overlay).servers.suppress.includes(target);
}

export function isBaseDnsServerPatched(overlay, tag) {
  const target = String(tag || '').trim();
  if (!target) return false;
  return Object.hasOwn(readDnsOverlay(overlay).servers.patch, target);
}

export function suppressBaseDnsServer(overlay, tag) {
  const target = String(tag || '').trim();
  if (!target) throw new Error('被屏蔽的 DNS 服务器 Tag 不能为空');
  return updateDnsServers(overlay, (servers) => {
    const patch = { ...servers.patch };
    delete patch[target];
    const suppress = servers.suppress.includes(target)
      ? servers.suppress
      : [...servers.suppress, target];
    return { ...servers, suppress, patch };
  });
}

export function unsuppressBaseDnsServer(overlay, tag) {
  const target = String(tag || '').trim();
  if (!target) return normalizeOverlay(overlay);
  return updateDnsServers(overlay, (servers) => ({
    ...servers,
    suppress: servers.suppress.filter((item) => item !== target),
  }));
}

export function setDnsServerPatch(overlay, tag, patchObj) {
  const target = String(tag || '').trim();
  if (!target) throw new Error('被局部覆写的 DNS 服务器 Tag 不能为空');
  const cleaned = normalizeDnsServerPatchEntry(patchObj);
  return updateDnsServers(overlay, (servers) => {
    const patch = { ...servers.patch };
    if (cleaned) patch[target] = cleaned;
    else delete patch[target];
    return {
      ...servers,
      suppress: servers.suppress.filter((item) => item !== target),
      patch,
    };
  });
}

export function clearDnsServerPatch(overlay, tag) {
  const target = String(tag || '').trim();
  if (!target) return normalizeOverlay(overlay);
  return updateDnsServers(overlay, (servers) => {
    if (!Object.hasOwn(servers.patch, target)) return servers;
    const patch = { ...servers.patch };
    delete patch[target];
    return { ...servers, patch };
  });
}

export function addOverlayDnsServer(overlay, server) {
  if (!isPlainObject(server)) throw new Error('DNS 服务器条目必须为 JSON 对象');
  return updateDnsServers(overlay, (servers) => ({
    ...servers,
    add: [...servers.add, cloneJson(server)],
  }));
}

export function replaceOverlayDnsServer(overlay, index, server) {
  if (!isPlainObject(server)) throw new Error('DNS 服务器条目必须为 JSON 对象');
  return updateDnsServers(overlay, (servers) => {
    const add = [...servers.add];
    if (index < 0 || index >= add.length) return servers;
    add[index] = cloneJson(server);
    return { ...servers, add };
  });
}

export function removeOverlayDnsServer(overlay, index) {
  return updateDnsServers(overlay, (servers) => {
    const add = [...servers.add];
    if (index < 0 || index >= add.length) return servers;
    add.splice(index, 1);
    return { ...servers, add };
  });
}

export function validateDerivedDnsServerTag(overlay, baseContent, tag, editingAddIndex = -1) {
  const nextTag = String(tag || '').trim();
  if (!nextTag) {
    return { ok: false, error: 'DNS 服务器 Tag 不能为空' };
  }
  const { suppress, add } = readDnsOverlay(overlay).servers;
  const suppressedSet = new Set(suppress);
  for (const baseServer of getBaseDnsServers(baseContent)) {
    const baseTag = String(baseServer?.tag || '').trim();
    if (baseTag === nextTag && !suppressedSet.has(baseTag)) {
      return {
        ok: false,
        error: `与未屏蔽的基础 DNS 服务器 Tag「${nextTag}」重名（如需替换请先屏蔽原服务器）`,
      };
    }
  }
  for (let i = 0; i < add.length; i += 1) {
    if (i === editingAddIndex) continue;
    const addTag = String(add[i]?.tag || '').trim();
    if (addTag === nextTag) {
      return { ok: false, error: `与本端新增 DNS 服务器 Tag「${nextTag}」重名` };
    }
  }
  return { ok: true, error: '' };
}

export function buildDerivedDnsServerRows(overlay, baseContent) {
  const { suppress, patch, add } = readDnsOverlay(overlay).servers;
  const suppressedSet = new Set(suppress);
  const rows = [];
  const counts = new Map();
  const nextRowKey = (prefix, tag, idx) => {
    const baseKey = `${prefix}:${tag || `#${idx}`}`;
    const occ = (counts.get(baseKey) || 0) + 1;
    counts.set(baseKey, occ);
    return `${baseKey}#${occ}`;
  };

  getBaseDnsServers(baseContent).forEach((baseServer, index) => {
    const tag = String(baseServer?.tag || '').trim();
    const suppressed = Boolean(tag && suppressedSet.has(tag));
    const patched = Boolean(!suppressed && tag && Object.hasOwn(patch, tag));
    const server = patched ? mergeDnsServerPatch(baseServer, patch[tag]) : cloneJson(baseServer);
    rows.push({
      zone: 'base',
      zoneIndex: index,
      addIndex: -1,
      status: suppressed ? 'suppressed' : patched ? 'patched' : 'inherited',
      suppressed,
      patched,
      server,
      baseServer: cloneJson(baseServer),
      rowKey: nextRowKey('b', tag, index),
    });
  });

  add.forEach((addServer, index) => {
    const tag = String(addServer?.tag || '').trim();
    rows.push({
      zone: 'add',
      zoneIndex: index,
      addIndex: index,
      status: 'added',
      suppressed: false,
      patched: false,
      server: cloneJson(addServer),
      baseServer: null,
      rowKey: nextRowKey('a', tag, index),
    });
  });

  return rows;
}

export function findStaleDnsServerOverlays(overlay, baseContent) {
  const baseTags = new Set(
    getBaseDnsServers(baseContent)
      .map((srv) => String(srv?.tag || '').trim())
      .filter(Boolean),
  );
  const { suppress, patch } = readDnsOverlay(overlay).servers;
  return {
    suppress: suppress.filter((tag) => !baseTags.has(tag)),
    patch: Object.keys(patch).filter((tag) => !baseTags.has(tag)),
  };
}

export function clearStaleDnsServerOverlays(overlay, baseContent) {
  const baseTags = new Set(
    getBaseDnsServers(baseContent)
      .map((srv) => String(srv?.tag || '').trim())
      .filter(Boolean),
  );
  return updateDnsServers(overlay, (servers) => {
    const patch = {};
    for (const [tag, value] of Object.entries(servers.patch)) {
      if (baseTags.has(tag)) patch[tag] = value;
    }
    return {
      ...servers,
      suppress: servers.suppress.filter((tag) => baseTags.has(tag)),
      patch,
    };
  });
}

export function getOverlayRuleList(overlay, scope) {
  assertRuleScope(scope);
  return scope === 'route' ? readRouteOverlay(overlay).rules : readDnsOverlay(overlay).rules;
}

export function getBaseRulesForScope(baseContent, scope) {
  assertRuleScope(scope);
  const rules = baseContent?.[scope]?.rules;
  return Array.isArray(rules) ? rules.filter(isPlainObject).map(cloneJson) : [];
}

export function isBaseRuleSuppressed(overlay, scope, rule) {
  const { suppress } = getOverlayRuleList(overlay, scope);
  return suppress.some((sup) => canonicalJsonEqual(sup, rule));
}

export function suppressBaseRule(overlay, scope, rule) {
  if (!isPlainObject(rule)) {
    throw new Error('被屏蔽的基础规则必须为 JSON 对象');
  }
  if (isBaseRuleSuppressed(overlay, scope, rule)) {
    return normalizeOverlay(overlay);
  }
  return updateScopeRules(overlay, scope, (rules) => ({
    ...rules,
    suppress: [...rules.suppress, canonicalizeJson(rule)],
  }));
}

export function unsuppressBaseRule(overlay, scope, rule) {
  return updateScopeRules(overlay, scope, (rules) => ({
    ...rules,
    suppress: rules.suppress.filter((sup) => !canonicalJsonEqual(sup, rule)),
  }));
}

export function findStaleSuppressions(overlay, scope, baseContent) {
  const { suppress } = getOverlayRuleList(overlay, scope);
  const baseRules = getBaseRulesForScope(baseContent, scope);
  return suppress.filter((sup) => !baseRules.some((baseRule) => canonicalJsonEqual(baseRule, sup)));
}

export function clearStaleSuppressions(overlay, scope, baseContent) {
  const baseRules = getBaseRulesForScope(baseContent, scope);
  return updateScopeRules(overlay, scope, (rules) => ({
    ...rules,
    suppress: rules.suppress.filter((sup) =>
      baseRules.some((baseRule) => canonicalJsonEqual(baseRule, sup)),
    ),
  }));
}

export function addOverlayRule(overlay, scope, position, rule) {
  assertRulePosition(position);
  if (!isPlainObject(rule)) {
    throw new Error('规则条目必须为 JSON 对象');
  }
  return updateScopeRules(overlay, scope, (rules) => ({
    ...rules,
    [position]: [...rules[position], cloneJson(rule)],
  }));
}

export function replaceOverlayRule(overlay, scope, position, index, rule) {
  assertRulePosition(position);
  if (!isPlainObject(rule)) {
    throw new Error('规则条目必须为 JSON 对象');
  }
  return updateScopeRules(overlay, scope, (rules) => {
    const list = [...rules[position]];
    if (index < 0 || index >= list.length) return rules;
    list[index] = cloneJson(rule);
    return { ...rules, [position]: list };
  });
}

export function removeOverlayRule(overlay, scope, position, index) {
  assertRulePosition(position);
  return updateScopeRules(overlay, scope, (rules) => {
    const list = [...rules[position]];
    if (index < 0 || index >= list.length) return rules;
    list.splice(index, 1);
    return { ...rules, [position]: list };
  });
}

export function moveOverlayRule(overlay, scope, position, index, direction) {
  return reorderOverlayRule(overlay, scope, position, index, index + direction);
}

export function resolveEffectiveRoute(overlay, baseContent, fallbackRoute = null) {
  const baseRouteObj = isPlainObject(baseContent?.route) ? cloneJson(baseContent.route) : {};
  const { scalars } = readRouteOverlay(overlay);

  for (const key of ROUTE_OVERRIDE_SCALARS) {
    if (!Object.hasOwn(scalars, key)) continue;
    const value = scalars[key];
    if (value == null) {
      delete baseRouteObj[key];
    } else if (key === 'auto_detect_interface') {
      baseRouteObj[key] = Boolean(value);
    } else {
      baseRouteObj[key] = cloneJson(value);
    }
  }

  return Object.keys(baseRouteObj).length > 0 ? baseRouteObj : fallbackRoute;
}

export function resolveEffectiveDns(overlay, baseContent, fallbackDns = null) {
  const baseDnsObj = isPlainObject(baseContent?.dns) ? cloneJson(baseContent.dns) : {};
  const { scalars, servers } = readDnsOverlay(overlay);

  applyDnsScalarsToTarget(baseDnsObj, scalars, { coerceBooleans: true });

  synthesizeDnsServers(baseDnsObj, servers, Boolean(normalizeOverlay(overlay).dns?.servers));

  return Object.keys(baseDnsObj).length > 0 ? baseDnsObj : fallbackDns;
}

export function buildDerivedRuleRows(overlay, baseContent, scope) {
  assertRuleScope(scope);
  const { prepend, append } = getOverlayRuleList(overlay, scope);
  const baseRules = getBaseRulesForScope(baseContent, scope);
  const rows = [];
  const counts = new Map();
  const nextRowKey = (prefix, rule) => {
    const baseKey = `${prefix}:${canonicalJsonKey(rule)}`;
    const occ = (counts.get(baseKey) || 0) + 1;
    counts.set(baseKey, occ);
    return `${baseKey}#${occ}`;
  };

  let execSeq = 0;
  prepend.forEach((rule, index) => {
    execSeq += 1;
    rows.push({
      zone: 'prepend',
      zoneIndex: index,
      execNumber: execSeq,
      suppressed: false,
      rule,
      rowKey: nextRowKey('p', rule),
    });
  });

  baseRules.forEach((rule, index) => {
    const suppressed = isBaseRuleSuppressed(overlay, scope, rule);
    if (!suppressed) execSeq += 1;
    rows.push({
      zone: 'base',
      zoneIndex: index,
      execNumber: suppressed ? null : execSeq,
      suppressed,
      rule,
      rowKey: nextRowKey('b', rule),
    });
  });

  append.forEach((rule, index) => {
    execSeq += 1;
    rows.push({
      zone: 'append',
      zoneIndex: index,
      execNumber: execSeq,
      suppressed: false,
      rule,
      rowKey: nextRowKey('a', rule),
    });
  });

  return rows;
}

export function reorderOverlayRule(overlay, scope, position, fromIndex, toIndex) {
  assertRulePosition(position);
  return updateScopeRules(overlay, scope, (rules) => {
    const list = [...rules[position]];
    if (
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= list.length ||
      toIndex >= list.length ||
      fromIndex === toIndex
    ) {
      return rules;
    }
    const [item] = list.splice(fromIndex, 1);
    list.splice(toIndex, 0, item);
    return { ...rules, [position]: list };
  });
}

export function isModuleOverridden(overlay, key) {
  return Boolean(
    WHOLE_OVERRIDE_SET.has(key) && overlay?.modules && Object.hasOwn(overlay.modules, key),
  );
}

function defaultModuleValue(key) {
  return ARRAY_MODULES.has(key) ? [] : {};
}

function synthesizeRuleList(baseRules, ruleOverlay) {
  const unsuppressed = baseRules.filter(
    (rule) => !ruleOverlay.suppress.some((sup) => canonicalJsonEqual(rule, sup)),
  );
  return [
    ...ruleOverlay.prepend.map(cloneJson),
    ...unsuppressed.map(cloneJson),
    ...ruleOverlay.append.map(cloneJson),
  ];
}

function synthesizeScopeRules(targetMap, baseRulesOverlay, hasRuleOverlay) {
  if (!hasRuleOverlay) return;
  const hadRules = Object.hasOwn(targetMap, 'rules');
  const baseRules = Array.isArray(targetMap.rules) ? targetMap.rules : [];
  const nextRules = synthesizeRuleList(baseRules, baseRulesOverlay);
  if (hadRules || nextRules.length > 0) {
    targetMap.rules = nextRules;
  }
}

export function synthesizeTemplateContent(baseContent, overlay) {
  const next = isPlainObject(baseContent) ? cloneJson(baseContent) : {};
  const normalized = normalizeOverlay(overlay);
  for (const [key, value] of Object.entries(normalized.modules)) {
    if (value == null) {
      delete next[key];
    } else {
      next[key] = cloneJson(value);
    }
  }

  if (normalized.route) {
    const routeOverlay = extractNormalizedRouteOverlay(normalized);
    const hadRoute = Object.hasOwn(next, 'route');
    const routeObj = isPlainObject(next.route) ? cloneJson(next.route) : {};

    for (const [key, value] of Object.entries(routeOverlay.scalars)) {
      if (value == null) {
        delete routeObj[key];
      } else {
        routeObj[key] = cloneJson(value);
      }
    }

    synthesizeScopeRules(routeObj, routeOverlay.rules, Boolean(normalized.route.rules));

    if (hadRoute || Object.keys(routeObj).length > 0) {
      next.route = routeObj;
    }
  }

  if (normalized.dns) {
    const dnsOverlay = extractNormalizedDnsOverlay(normalized);
    const hadDns = Object.hasOwn(next, 'dns');
    const dnsObj = isPlainObject(next.dns) ? cloneJson(next.dns) : {};

    applyDnsScalarsToTarget(dnsObj, dnsOverlay.scalars);

    synthesizeDnsServers(dnsObj, dnsOverlay.servers, Boolean(normalized.dns.servers));
    synthesizeScopeRules(dnsObj, dnsOverlay.rules, Boolean(normalized.dns.rules));

    if (hadDns || Object.keys(dnsObj).length > 0) {
      next.dns = dnsObj;
    }
  }

  return next;
}

export function setModuleOverride(overlay, key, value) {
  if (!WHOLE_OVERRIDE_SET.has(key)) {
    throw new Error(`不支持整块覆写的模块: ${key}`);
  }
  const normalized = normalizeOverlay(overlay);
  return {
    ...normalized,
    modules: {
      ...normalized.modules,
      [key]:
        value === null ? null : cloneJson(value === undefined ? defaultModuleValue(key) : value),
    },
  };
}

export function beginModuleOverride(overlay, baseContent, key) {
  if (!WHOLE_OVERRIDE_SET.has(key)) {
    throw new Error(`不支持整块覆写的模块: ${key}`);
  }
  const existingBase = baseContent?.[key];
  const initialValue = existingBase != null ? cloneJson(existingBase) : defaultModuleValue(key);
  return setModuleOverride(overlay, key, initialValue);
}

export function clearModuleOverride(overlay, key) {
  const normalized = normalizeOverlay(overlay);
  if (!Object.hasOwn(normalized.modules, key)) {
    return normalized;
  }
  const modules = { ...normalized.modules };
  delete modules[key];
  return { ...normalized, modules };
}

export function baseTemplateOf(template, templates) {
  if (!isDerivedTemplate(template)) return null;
  const baseId = template.baseTemplateId.trim();
  return (templates || []).find((item) => item?.id === baseId) || null;
}

export function findDerivedTemplates(baseId, templates) {
  if (!baseId) return [];
  return (templates || []).filter((item) => item?.baseTemplateId === baseId);
}

export function countDerivedTemplates(baseId, templates) {
  return findDerivedTemplates(baseId, templates).length;
}

export function defaultDerivedName(baseTemplate) {
  const baseName = String(baseTemplate?.name || '').trim() || '配置模板';
  return `${baseName} (派生)`;
}
