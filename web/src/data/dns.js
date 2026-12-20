import {
  fieldMeta,
  isLogicalRule,
  matchPhrase,
  matchConditionFromValue,
  writeMatchCondition,
  addCondition,
} from './routeRules.js';
import { domainResolverServerTag } from './templateDocument.js';
import { cloneJson, readOther } from './jsonUtils.js';

export const SERVER_TYPES = [
  'https',
  'h3',
  'tls',
  'quic',
  'tcp',
  'udp',
  'local',
  'hosts',
  'dhcp',
  'fakeip',
  'tailscale',
  'resolved',
];

export const ADDRESS_REQUIRED_SERVER_TYPES = new Set(['https', 'h3', 'tls', 'quic', 'tcp', 'udp']);

export function serverUsesAddress(type) {
  return ADDRESS_REQUIRED_SERVER_TYPES.has(String(type || '').trim());
}

export const STRATEGIES = [
  { id: 'prefer_ipv4', label: '优先 IPv4' },
  { id: 'prefer_ipv6', label: '优先 IPv6' },
  { id: 'ipv4_only', label: '仅 IPv4' },
  { id: 'ipv6_only', label: '仅 IPv6' },
];

export const RCODES = ['NOERROR', 'FORMERR', 'SERVFAIL', 'NXDOMAIN', 'NOTIMP', 'REFUSED'];

export const DNS_FLAGS = [
  { key: 'disable_cache', label: '禁用缓存' },
  { key: 'disable_expire', label: '禁用过期' },
  { key: 'reverse_mapping', label: '反向映射' },
];

export const DNS_RESULT_MODES = [
  { id: 'server', label: 'route (指定服务器)' },
  { id: 'reject', label: 'reject (拒绝)' },
  { id: 'predefined', label: 'predefined (预定义响应)' },
  { id: 'route-options', label: 'route-options' },
];

const SERVER_KEYS = [
  'tag',
  'type',
  'server',
  'server_port',
  'path',
  'interface',
  'inet4_range',
  'inet6_range',
  'detour',
  'domain_resolver',
];
const RESULT_KEYS = ['server', 'action', 'rcode', 'method'];
const RULE_OPTION_KEYS = ['strategy', 'disable_cache', 'rewrite_ttl', 'client_subnet'];
const FLAG_KEYS = new Set(DNS_FLAGS.map((flag) => flag.key));

function dnsBase(dns) {
  return dns && typeof dns === 'object' && !Array.isArray(dns) ? { ...dns } : {};
}

function otherError(draft) {
  try {
    readOther(draft);
    return '';
  } catch (err) {
    if (
      err &&
      (err.message === '其他字段必须是 JSON 对象' || err.message === '其他字段 JSON 不合法')
    ) {
      return err.message;
    }
    return '其他字段 JSON 不合法';
  }
}

function logicalError(rawText) {
  try {
    const parsed = JSON.parse(rawText || '');
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return '规则必须是 JSON 对象';
    }
    if (!Array.isArray(parsed.rules)) {
      return '逻辑规则必须包含 rules 数组';
    }
    return '';
  } catch {
    return 'JSON 不合法';
  }
}

function stripKeys(target, keys) {
  for (const key of keys) delete target[key];
}

function nonEmpty(value) {
  return value != null && String(value).trim() !== '';
}

export function tagOptions(tags, current) {
  const options = [];
  const seen = new Set();
  for (const tag of tags || []) {
    if (tag == null) continue;
    const value = String(tag).trim();
    if (!value || seen.has(value)) continue;
    seen.add(value);
    options.push({ value, defined: true, self: false });
  }
  if (current != null && String(current).trim() && !seen.has(String(current).trim())) {
    options.push({ value: String(current).trim(), defined: false, self: false });
  }
  return options;
}

export function serverTypeOptions(current) {
  const options = SERVER_TYPES.map((value) => ({ value, known: true }));
  if (current && !SERVER_TYPES.includes(current)) options.push({ value: current, known: false });
  return options;
}

export function strategyOptions(current) {
  const options = STRATEGIES.map((item) => ({ value: item.id, label: item.label, known: true }));
  if (current && !STRATEGIES.some((item) => item.id === current)) {
    options.push({ value: current, label: current, known: false });
  }
  return options;
}

export function rcodeOptions(current) {
  const options = RCODES.map((value) => ({ value, known: true }));
  if (current && !RCODES.includes(current)) options.push({ value: current, known: false });
  return options;
}

export function resolverOptions(tags, selfTag, current) {
  const self = selfTag != null ? String(selfTag).trim() : '';
  const options = tagOptions(tags, '').filter((option) => option.value !== self);
  const value = domainResolverServerTag(current) || (current != null ? String(current).trim() : '');
  if (!value) return options;
  if (value === self) {
    options.push({ value, defined: false, self: true });
    return options;
  }
  if (!options.some((option) => option.value === value)) {
    options.push({ value, defined: false, self: false });
  }
  return options;
}

export function missingTag(tag, defined) {
  const value = tag == null ? '' : String(tag).trim();
  if (!value) return '';
  return (defined || []).includes(value) ? '' : value;
}

export function resolverIssue(server, tags) {
  const resolver = domainResolverServerTag(server?.domain_resolver);
  if (!resolver) return '';
  if (resolver === (server?.tag || '')) return 'self';
  return (tags || []).includes(resolver) ? '' : 'missing';
}

export function duplicateServerTags(servers) {
  const counts = new Map();
  for (const server of servers || []) {
    const tag = server?.tag ? String(server.tag).trim() : '';
    if (!tag) continue;
    counts.set(tag, (counts.get(tag) || 0) + 1);
  }
  return [...counts.entries()].filter(([, count]) => count > 1).map(([tag]) => tag);
}

export function nextServerTag(tags) {
  const used = new Set((tags || []).map((tag) => String(tag)));
  let n = (tags || []).length + 1;
  let tag = `dns_${n}`;
  while (used.has(tag)) {
    n += 1;
    tag = `dns_${n}`;
  }
  return tag;
}

function summarizeDnsOutcome(rule) {
  const action = typeof rule.action === 'string' ? rule.action : '';
  let resultKind = 'server';
  let resultText = '未指定';
  let server = '';
  let rcode = '';

  if (action === 'reject') {
    resultKind = 'reject';
    resultText = rule.method === 'drop' ? 'reject (drop)' : 'reject';
  } else if (action === 'predefined') {
    resultKind = 'predefined';
    rcode = nonEmpty(rule.rcode) ? String(rule.rcode) : '';
    resultText = rcode ? `predefined ${rcode}` : 'predefined';
  } else if (action === 'route-options') {
    resultKind = 'other';
    resultText = 'route-options';
  } else if (action && action !== 'route') {
    resultKind = 'other';
    resultText = nonEmpty(rule.server) ? `action: ${action} → ${rule.server}` : `action: ${action}`;
  } else if (nonEmpty(rule.server)) {
    server = String(rule.server);
    resultText = server;
  }
  return { resultKind, resultText, server, rcode };
}

export function summarizeDnsRule(rule) {
  if (isLogicalRule(rule)) {
    let conditionsText = 'logical';
    if (rule.mode === 'or') conditionsText = 'logical (or)';
    else if (rule.mode === 'and') conditionsText = 'logical (and)';
    const outcome = summarizeDnsOutcome(rule);
    return {
      logical: true,
      conditionsText,
      ...outcome,
      unknown: false,
    };
  }

  if (!rule || typeof rule !== 'object' || Array.isArray(rule)) {
    return {
      logical: false,
      conditionsText: '',
      resultText: '',
      resultKind: 'none',
      server: '',
      rcode: '',
      unknown: false,
    };
  }

  const parts = [];
  let unknown = false;
  for (const [key, value] of Object.entries(rule)) {
    if (RESULT_KEYS.includes(key) || RULE_OPTION_KEYS.includes(key)) continue;
    if (!fieldMeta(key)) {
      unknown = true;
      continue;
    }
    if (key === 'invert') continue;
    const phrase = matchPhrase(key, value);
    if (phrase) parts.push(phrase);
  }

  let conditionsText = parts.join(' && ');
  if (rule.invert === true) {
    if (parts.length > 1) {
      conditionsText = `!(${conditionsText})`;
    } else if (conditionsText) {
      conditionsText = `!${conditionsText}`;
    } else {
      conditionsText = '!';
    }
  } else if (rule.invert === false) {
    conditionsText = conditionsText ? `${conditionsText} && invert false` : 'invert false';
  }

  const outcome = summarizeDnsOutcome(rule);

  return {
    logical: false,
    conditionsText,
    ...outcome,
    unknown,
  };
}

export function dnsResultTone(summary) {
  if (!summary) return 'missing';
  if (summary.resultKind === 'reject') return 'reject';
  if (summary.resultKind === 'predefined') return 'predefined';
  if (summary.resultKind === 'other') return 'other';
  if (summary.resultKind === 'server') return summary.server ? 'server' : 'missing';
  return 'none';
}

function blankServerDraft() {
  return {
    tag: '',
    type: 'https',
    server: '',
    serverPort: '',
    path: '',
    interfaceName: '',
    inet4Range: '',
    inet6Range: '',
    detour: '',
    domainResolver: '',
    domainResolverExtra: null,
    otherText: '{}',
    otherExpanded: false,
  };
}

export function createServerDraft(server) {
  const source =
    server && typeof server === 'object' && !Array.isArray(server) ? cloneJson(server) : {};
  const other = {};
  for (const [key, value] of Object.entries(source)) {
    if (!SERVER_KEYS.includes(key)) other[key] = value;
  }

  const rawResolver = source.domain_resolver;
  let domainResolver = '';
  let domainResolverExtra = null;
  if (typeof rawResolver === 'string') {
    domainResolver = rawResolver.trim();
  } else if (rawResolver && typeof rawResolver === 'object' && !Array.isArray(rawResolver)) {
    domainResolver = typeof rawResolver.server === 'string' ? rawResolver.server.trim() : '';
    const extra = { ...rawResolver };
    delete extra.server;
    if (Object.keys(extra).length > 0) {
      domainResolverExtra = extra;
    }
  }

  const type = source.type != null && source.type !== '' ? String(source.type).trim() : 'https';
  const usesAddress = serverUsesAddress(type);

  return {
    tag: source.tag != null ? String(source.tag) : '',
    type,
    server: usesAddress && source.server != null ? String(source.server) : '',
    serverPort: usesAddress && source.server_port != null ? String(source.server_port) : '',
    path: (type === 'https' || type === 'h3') && source.path != null ? String(source.path) : '',
    interfaceName: type === 'dhcp' && source.interface != null ? String(source.interface) : '',
    inet4Range: type === 'fakeip' && source.inet4_range != null ? String(source.inet4_range) : '',
    inet6Range: type === 'fakeip' && source.inet6_range != null ? String(source.inet6_range) : '',
    detour: nonEmpty(source.detour) ? String(source.detour) : '',
    domainResolver,
    domainResolverExtra,
    otherText: JSON.stringify(other, null, 2),
    otherExpanded: Object.keys(other).length > 0,
  };
}

export function selectServerType(draft, nextType) {
  const next = cloneJson(draft) || blankServerDraft();
  const type = nextType ? String(nextType).trim() || 'https' : 'https';
  next.type = type;
  if (!serverUsesAddress(type)) {
    next.server = '';
    next.serverPort = '';
  }
  if (type !== 'https' && type !== 'h3') {
    next.path = '';
  }
  if (type !== 'dhcp') {
    next.interfaceName = '';
  }
  if (type !== 'fakeip') {
    next.inet4Range = '';
    next.inet6Range = '';
  }
  return next;
}

export function createNewServerDraft(existingTags) {
  return {
    ...blankServerDraft(),
    tag: nextServerTag(existingTags),
    type: 'https',
    server: '1.1.1.1',
  };
}

export function applyServerDraft(draft) {
  if (!draft || typeof draft !== 'object') throw new Error('没有草稿');
  const other = readOther(draft);
  stripKeys(other, SERVER_KEYS);
  const server = other;
  const tag = String(draft.tag || '').trim();
  if (!tag) throw new Error('标签不能为空');
  server.tag = tag;
  server.type = draft.type ? String(draft.type).trim() || 'https' : 'https';
  const usesAddress = serverUsesAddress(server.type);

  const address = String(draft.server || '').trim();
  if (usesAddress && address) server.server = address;
  else delete server.server;

  const portText = String(draft.serverPort ?? '').trim();
  if (usesAddress && portText) {
    if (!/^[0-9]+$/.test(portText)) throw new Error('端口必须是 1-65535 的整数');
    const port = Number(portText);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      throw new Error('端口必须是 1-65535 的整数');
    }
    server.server_port = port;
  } else {
    delete server.server_port;
  }

  const path = String(draft.path || '').trim();
  if (path && (server.type === 'https' || server.type === 'h3')) server.path = path;
  else delete server.path;

  const iface = String(draft.interfaceName || '').trim();
  if (iface && server.type === 'dhcp') server.interface = iface;
  else delete server.interface;

  const inet4 = String(draft.inet4Range || '').trim();
  if (inet4 && server.type === 'fakeip') server.inet4_range = inet4;
  else delete server.inet4_range;

  const inet6 = String(draft.inet6Range || '').trim();
  if (inet6 && server.type === 'fakeip') server.inet6_range = inet6;
  else delete server.inet6_range;

  const detour = String(draft.detour || '').trim();
  if (detour) server.detour = detour;
  else delete server.detour;

  const resolver = String(draft.domainResolver || '').trim();
  if (resolver) {
    if (
      draft.domainResolverExtra &&
      typeof draft.domainResolverExtra === 'object' &&
      Object.keys(draft.domainResolverExtra).length > 0
    ) {
      server.domain_resolver = { server: resolver, ...cloneJson(draft.domainResolverExtra) };
    } else {
      server.domain_resolver = resolver;
    }
  } else {
    delete server.domain_resolver;
  }

  return server;
}

export function serverDraftError(draft) {
  if (!draft) return '没有草稿';
  if (!String(draft.tag || '').trim()) return '标签不能为空';
  const type = String(draft.type || 'https').trim();
  if (serverUsesAddress(type)) {
    if (!String(draft.server || '').trim()) {
      return `${type} 类型 DNS 服务器需要填写地址 (server)`;
    }
    const portText = String(draft.serverPort ?? '').trim();
    if (portText) {
      if (!/^[0-9]+$/.test(portText)) return '端口必须是 1-65535 的整数';
      const port = Number(portText);
      if (!Number.isInteger(port) || port < 1 || port > 65535) {
        return '端口必须是 1-65535 的整数';
      }
    }
  }
  return otherError(draft);
}

function blankRuleDraft() {
  return {
    logical: false,
    rawText: '',
    conditions: [],
    resultMode: 'server',
    server: '',
    rcode: '',
    method: '',
    preserveRouteAction: false,
    strategy: '',
    disableCache: false,
    rewriteTtl: '',
    clientSubnet: '',
    otherText: '{}',
    otherExpanded: false,
  };
}

export function createDnsRuleDraft(rule) {
  const source = rule && typeof rule === 'object' && !Array.isArray(rule) ? cloneJson(rule) : {};
  if (isLogicalRule(source)) {
    return {
      ...blankRuleDraft(),
      logical: true,
      rawText: JSON.stringify(source, null, 2),
    };
  }

  const conditions = [];
  const other = {};
  for (const [key, value] of Object.entries(source)) {
    if (RESULT_KEYS.includes(key) || RULE_OPTION_KEYS.includes(key)) continue;
    if (fieldMeta(key)) {
      const condition = matchConditionFromValue(key, value);
      if (condition) conditions.push(condition);
    } else {
      other[key] = value;
    }
  }

  const action = typeof source.action === 'string' ? source.action : '';
  let resultMode = 'server';
  let rcode = '';
  let method = '';
  let preserveRouteAction = false;
  if (action === 'reject') {
    resultMode = 'reject';
    method = typeof source.method === 'string' ? source.method : '';
  } else if (action === 'predefined') {
    resultMode = 'predefined';
    rcode = nonEmpty(source.rcode) ? String(source.rcode) : '';
  } else if (action === 'route-options') {
    resultMode = 'route-options';
  } else if (action === 'route') {
    resultMode = 'server';
    preserveRouteAction = true;
  } else if (action) {
    resultMode = 'other';
    other.action = action;
    if (nonEmpty(source.rcode)) other.rcode = source.rcode;
    if (nonEmpty(source.server)) other.server = source.server;
  }

  return {
    ...blankRuleDraft(),
    conditions,
    resultMode,
    server: nonEmpty(source.server) ? String(source.server) : '',
    rcode,
    method,
    preserveRouteAction,
    strategy: typeof source.strategy === 'string' ? source.strategy : '',
    disableCache: source.disable_cache === true,
    rewriteTtl: source.rewrite_ttl != null ? String(source.rewrite_ttl) : '',
    clientSubnet: typeof source.client_subnet === 'string' ? source.client_subnet : '',
    otherText: JSON.stringify(other, null, 2),
    otherExpanded: Object.keys(other).length > 0,
  };
}

export function preferredDnsServer(dns) {
  return nonEmpty(dns?.final) ? String(dns.final) : '';
}

export function createNewDnsRuleDraft(preferredServer) {
  const draft = {
    ...blankRuleDraft(),
    server: preferredServer ? String(preferredServer) : '',
  };
  return addCondition(draft, 'rule_set');
}

export function createNewLogicalDnsRuleDraft(preferredServer) {
  return {
    ...blankRuleDraft(),
    logical: true,
    rawText: JSON.stringify(
      {
        type: 'logical',
        mode: 'and',
        rules: [{ domain_suffix: ['example.com'] }],
        server: preferredServer ? String(preferredServer) : 'dns_direct',
      },
      null,
      2,
    ),
  };
}

export function selectDnsResultMode(draft, mode) {
  const next = cloneJson(draft) || blankRuleDraft();
  next.resultMode = mode;
  if (mode !== 'server') next.preserveRouteAction = false;
  let other = {};
  try {
    other = readOther(next);
  } catch {
    if (mode !== 'predefined') next.rcode = '';
    if (mode !== 'reject') next.method = '';
    if (mode === 'reject' || mode === 'predefined' || mode === 'route-options') next.server = '';
    return next;
  }

  if (mode === 'predefined' && !nonEmpty(next.rcode) && nonEmpty(other.rcode)) {
    next.rcode = String(other.rcode);
  }
  if (mode === 'server' && !nonEmpty(next.server) && nonEmpty(other.server)) {
    next.server = String(other.server);
  }
  if (mode !== 'predefined') next.rcode = '';
  if (mode !== 'reject') next.method = '';
  if (mode === 'reject' || mode === 'predefined' || mode === 'route-options') next.server = '';

  if (mode !== 'other') stripKeys(other, RESULT_KEYS);
  next.otherText = JSON.stringify(other, null, 2);
  next.otherExpanded = Object.keys(other).length > 0;
  return next;
}

export function applyDnsRuleDraft(draft) {
  if (!draft || typeof draft !== 'object') throw new Error('没有草稿');
  if (draft.logical) {
    const parsed = JSON.parse(draft.rawText || '');
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      throw new Error('规则必须是 JSON 对象');
    }
    return parsed;
  }

  const other = readOther(draft);
  if (draft.resultMode !== 'other') stripKeys(other, RESULT_KEYS);
  stripKeys(other, RULE_OPTION_KEYS);
  const rule = other;
  for (const cond of draft.conditions || []) {
    const written = writeMatchCondition(cond);
    if (written === undefined) delete rule[cond.field];
    else rule[cond.field] = written;
  }

  if (nonEmpty(draft.strategy)) rule.strategy = String(draft.strategy).trim();
  else delete rule.strategy;
  if (draft.disableCache === true) rule.disable_cache = true;
  else delete rule.disable_cache;
  const ttlText = String(draft.rewriteTtl ?? '').trim();
  if (ttlText) {
    if (!/^[0-9]+$/.test(ttlText)) throw new Error('rewrite_ttl 必须是非负整数');
    rule.rewrite_ttl = Number(ttlText);
  } else {
    delete rule.rewrite_ttl;
  }
  if (nonEmpty(draft.clientSubnet)) rule.client_subnet = String(draft.clientSubnet).trim();
  else delete rule.client_subnet;

  if (draft.resultMode === 'reject') {
    rule.action = 'reject';
    delete rule.server;
    delete rule.rcode;
    if (nonEmpty(draft.method)) rule.method = String(draft.method).trim();
    else delete rule.method;
    return rule;
  }

  delete rule.method;

  if (draft.resultMode === 'predefined') {
    if (!nonEmpty(draft.rcode)) throw new Error('需要选择 rcode');
    rule.action = 'predefined';
    rule.rcode = String(draft.rcode);
    delete rule.server;
    return rule;
  }

  if (draft.resultMode === 'route-options') {
    rule.action = 'route-options';
    delete rule.server;
    delete rule.rcode;
    return rule;
  }

  if (draft.resultMode === 'server') {
    if (draft.preserveRouteAction) rule.action = 'route';
    else delete rule.action;
    delete rule.rcode;
    if (nonEmpty(draft.server)) rule.server = String(draft.server);
    else delete rule.server;
  }

  return rule;
}

export function dnsRuleDraftError(draft) {
  if (!draft) return '没有草稿';
  if (draft.logical) return logicalError(draft.rawText);
  const ttlText = String(draft.rewriteTtl ?? '').trim();
  if (ttlText && !/^[0-9]+$/.test(ttlText)) {
    return 'rewrite_ttl 必须是非负整数';
  }
  const other = otherError(draft);
  if (other) return other;
  if (draft.resultMode === 'server' && !nonEmpty(draft.server)) return '需要选择 DNS 服务器';
  if (draft.resultMode === 'predefined' && !nonEmpty(draft.rcode)) return '需要选择 rcode';
  return '';
}

export function dnsRuleDraftWarning(draft) {
  if (!draft || draft.logical || dnsRuleDraftError(draft)) return '';
  try {
    const summary = summarizeDnsRule(applyDnsRuleDraft(draft));
    if (!summary.conditionsText) return '没有匹配条件，会命中全部查询';
  } catch {
    return '';
  }
  return '';
}

export function withDnsServers(dns, servers) {
  const next = dnsBase(dns);
  next.servers = Array.isArray(servers) ? servers : [];
  return next;
}

export function withDnsRules(dns, rules) {
  const next = dnsBase(dns);
  next.rules = Array.isArray(rules) ? rules : [];
  return next;
}

export function withDnsFinal(dns, finalValue) {
  const next = dnsBase(dns);
  if (nonEmpty(finalValue)) next.final = String(finalValue);
  else delete next.final;
  return next;
}

export function withDnsStrategy(dns, strategy) {
  const next = dnsBase(dns);
  if (nonEmpty(strategy)) next.strategy = String(strategy);
  else delete next.strategy;
  return next;
}

export function withDnsFlag(dns, key, value) {
  const next = dnsBase(dns);
  if (!FLAG_KEYS.has(key)) return next;
  next[key] = value === true;
  return next;
}

export function withDnsClientSubnet(dns, subnet) {
  const next = dnsBase(dns);
  if (nonEmpty(subnet)) next.client_subnet = String(subnet).trim();
  else delete next.client_subnet;
  return next;
}

export function validateDnsCacheCapacityInput(raw) {
  const text = String(raw ?? '').trim();
  if (!text) return { ok: true, value: null, error: '' };
  if (!/^[0-9]+$/.test(text)) {
    return { ok: false, value: null, error: 'cache_capacity 必须为非负整数' };
  }
  return { ok: true, value: Number(text), error: '' };
}

export function describeDnsServerDisplay(server) {
  const serverType = server?.type || 'https';
  const usesAddress = serverUsesAddress(serverType);
  const invalidServerField = Boolean(
    !usesAddress &&
    ((server?.server != null && String(server.server).trim() !== '') ||
      server?.server_port != null),
  );
  let displayAddress = '无地址';
  if (usesAddress) {
    displayAddress = server?.server
      ? `${server.server}${server.server_port ? `:${server.server_port}` : ''}${server.path || ''}`
      : '无地址';
  } else if (serverType === 'fakeip') {
    displayAddress = server?.inet4_range || server?.inet6_range || 'fakeip';
  } else if (serverType === 'dhcp') {
    displayAddress = server?.interface || 'auto';
  }
  const domainResolverLabel =
    typeof server?.domain_resolver === 'string'
      ? server.domain_resolver
      : server?.domain_resolver?.server || '';
  return {
    serverType,
    usesAddress,
    invalidServerField,
    displayAddress,
    domainResolverLabel,
  };
}

export function withDnsCacheCapacity(dns, rawCapacity) {
  const next = dnsBase(dns);
  const check = validateDnsCacheCapacityInput(rawCapacity);
  if (!check.ok) return next;
  if (check.value === null) {
    delete next.cache_capacity;
  } else {
    next.cache_capacity = check.value;
  }
  return next;
}
