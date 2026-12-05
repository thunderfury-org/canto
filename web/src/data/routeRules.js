import { cloneJson, readOther } from './jsonUtils.js';

export const MATCH_FIELDS = [
  { field: 'rule_set', label: 'rule_set', kind: 'tokens', emptyShape: 'array' },
  { field: 'domain', label: 'domain', kind: 'tokens', emptyShape: 'array' },
  { field: 'domain_suffix', label: 'domain_suffix', kind: 'tokens', emptyShape: 'array' },
  { field: 'domain_keyword', label: 'domain_keyword', kind: 'tokens', emptyShape: 'array' },
  { field: 'domain_regex', label: 'domain_regex', kind: 'tokens', emptyShape: 'array' },
  { field: 'query_type', label: 'query_type', kind: 'tokens', emptyShape: 'array', scope: 'dns' },
  { field: 'ip_cidr', label: 'ip_cidr', kind: 'tokens', emptyShape: 'array' },
  { field: 'source_ip_cidr', label: 'source_ip_cidr', kind: 'tokens', emptyShape: 'array' },
  { field: 'ip_is_private', label: 'ip_is_private', kind: 'boolean' },
  { field: 'source_ip_is_private', label: 'source_ip_is_private', kind: 'boolean' },
  { field: 'ip_accept_any', label: 'ip_accept_any', kind: 'boolean', scope: 'route' },
  { field: 'ip_version', label: 'ip_version', kind: 'ints' },
  { field: 'network', label: 'network', kind: 'tokens', emptyShape: 'string' },
  { field: 'network_type', label: 'network_type', kind: 'tokens', emptyShape: 'array' },
  { field: 'network_is_expensive', label: 'network_is_expensive', kind: 'boolean' },
  { field: 'network_is_constrained', label: 'network_is_constrained', kind: 'boolean' },
  { field: 'port', label: 'port', kind: 'ports' },
  { field: 'port_range', label: 'port_range', kind: 'tokens', emptyShape: 'array' },
  { field: 'source_port', label: 'source_port', kind: 'ports' },
  { field: 'source_port_range', label: 'source_port_range', kind: 'tokens', emptyShape: 'array' },
  { field: 'protocol', label: 'protocol', kind: 'tokens', emptyShape: 'string' },
  { field: 'clash_mode', label: 'clash_mode', kind: 'tokens', emptyShape: 'string' },
  { field: 'wifi_ssid', label: 'wifi_ssid', kind: 'tokens', emptyShape: 'array' },
  { field: 'wifi_bssid', label: 'wifi_bssid', kind: 'tokens', emptyShape: 'array' },
  { field: 'inbound', label: 'inbound', kind: 'tokens', emptyShape: 'array' },
  { field: 'auth_user', label: 'auth_user', kind: 'tokens', emptyShape: 'array' },
  { field: 'client', label: 'client', kind: 'tokens', emptyShape: 'array' },
  { field: 'process_name', label: 'process_name', kind: 'tokens', emptyShape: 'array' },
  { field: 'process_path', label: 'process_path', kind: 'tokens', emptyShape: 'array' },
  { field: 'process_path_regex', label: 'process_path_regex', kind: 'tokens', emptyShape: 'array' },
  { field: 'package_name', label: 'package_name', kind: 'tokens', emptyShape: 'array' },
  { field: 'user', label: 'user', kind: 'tokens', emptyShape: 'array' },
  { field: 'user_id', label: 'user_id', kind: 'ints' },
  {
    field: 'rule_set_ip_cidr_match_source',
    label: 'rule_set_ip_cidr_match_source',
    kind: 'boolean',
  },
  {
    field: 'preferred_by',
    label: 'preferred_by',
    kind: 'tokens',
    emptyShape: 'array',
    scope: 'route',
  },
  {
    field: 'client_subnet',
    label: 'client_subnet',
    kind: 'tokens',
    emptyShape: 'string',
    scope: 'dns',
  },
  { field: 'invert', label: 'invert', kind: 'boolean' },
];

export function matchFieldsFor(scope = 'route') {
  return MATCH_FIELDS.filter((item) => !item.scope || item.scope === scope);
}

export const RESULT_MODES = [
  { id: 'outbound', label: 'route (出站)' },
  { id: 'reject', label: 'reject (拒绝)' },
  { id: 'hijack-dns', label: 'hijack-dns' },
  { id: 'sniff', label: 'sniff (嗅探)' },
  { id: 'resolve', label: 'resolve (解析)' },
  { id: 'route-options', label: 'route-options' },
  { id: 'bypass', label: 'bypass (绕过)' },
];

export const REJECT_METHODS = [
  { id: '', label: '默认 (default)' },
  { id: 'default', label: 'default' },
  { id: 'drop', label: 'drop (静默丢弃)' },
];

const FIELD_BY_NAME = new Map(MATCH_FIELDS.map((field) => [field.field, field]));
const DEDICATED_ACTIONS = new Set(['sniff', 'hijack-dns', 'reject', 'bypass', 'route-options']);
const ACTION_LABEL = {
  sniff: 'sniff',
  'hijack-dns': 'hijack-dns',
  reject: 'reject',
  bypass: 'bypass',
  'route-options': 'route-options',
  resolve: 'resolve',
};

export function fieldMeta(field) {
  return FIELD_BY_NAME.get(field) || null;
}

export function isLogicalRule(rule) {
  return Boolean(
    rule &&
    typeof rule === 'object' &&
    !Array.isArray(rule) &&
    (rule.type === 'logical' || Array.isArray(rule.rules)),
  );
}

function displayValue(value) {
  if (Array.isArray(value)) return value.map((item) => String(item)).join(', ');
  if (value == null) return '';
  return String(value);
}

function conditionPhrase(field, value) {
  const meta = FIELD_BY_NAME.get(field);
  if (!meta) return '';
  if (meta.kind === 'boolean') {
    if (field === 'invert') return '';
    return value === false ? `!${field}` : field;
  }
  const rendered = displayValue(value);
  return rendered ? `${field} ${rendered}` : field;
}

function summarizeRouteOutcome(rule) {
  const action = typeof rule.action === 'string' ? rule.action : '';
  let resultKind = 'none';
  let resultText = '';
  let outbound = '';

  if (action === 'resolve') {
    resultKind = 'action';
    resultText = rule.server ? `resolve → ${rule.server}` : 'resolve';
  } else if (DEDICATED_ACTIONS.has(action)) {
    resultKind = action;
    if (action === 'reject' && rule.method === 'drop') {
      resultText = 'reject (drop)';
    } else {
      resultText = ACTION_LABEL[action];
    }
  } else if (action && action !== 'route') {
    resultKind = 'other';
    resultText = rule.outbound ? `动作 ${action} → ${rule.outbound}` : `动作 ${action}`;
  } else if (rule.outbound) {
    resultKind = 'outbound';
    outbound = String(rule.outbound);
    resultText = outbound;
  } else if (action === 'route') {
    resultKind = 'outbound';
    resultText = '未指定';
  }
  return { resultKind, resultText, outbound };
}

export function summarizeRouteRule(rule) {
  if (isLogicalRule(rule)) {
    let conditionsText = 'logical';
    if (rule.mode === 'or') conditionsText = 'logical (or)';
    else if (rule.mode === 'and') conditionsText = 'logical (and)';
    const { resultKind, resultText, outbound } = summarizeRouteOutcome(rule);
    const sentence = resultText ? `${conditionsText} → ${resultText}` : conditionsText;
    return {
      logical: true,
      sentence,
      conditionsText,
      resultText,
      resultKind,
      outbound,
      unknown: false,
    };
  }

  if (!rule || typeof rule !== 'object' || Array.isArray(rule)) {
    return {
      logical: false,
      sentence: '无匹配条件',
      conditionsText: '',
      resultText: '',
      resultKind: 'none',
      outbound: '',
      unknown: false,
    };
  }

  const parts = [];
  let unknown = false;
  for (const [key, value] of Object.entries(rule)) {
    if (key === 'outbound' || key === 'action' || key === 'method' || key === 'server') continue;
    if (!FIELD_BY_NAME.has(key)) {
      unknown = true;
      continue;
    }
    if (key === 'invert') continue;
    const phrase = conditionPhrase(key, value);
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

  const { resultKind, resultText, outbound } = summarizeRouteOutcome(rule);

  let sentence = '无匹配条件';
  if (!conditionsText && resultKind === 'outbound' && resultText) {
    sentence = `→ ${resultText}`;
  } else if (!conditionsText && resultText) {
    sentence = resultText;
  } else if (conditionsText && resultText) {
    sentence = `${conditionsText} → ${resultText}`;
  } else if (conditionsText) {
    sentence = conditionsText;
  }

  return {
    logical: false,
    sentence,
    conditionsText,
    resultText,
    resultKind,
    outbound,
    unknown,
  };
}

export function resultTone(summary) {
  if (!summary) return 'missing';
  if (summary.resultKind === 'reject') return 'reject';
  if (
    summary.resultKind === 'sniff' ||
    summary.resultKind === 'hijack-dns' ||
    summary.resultKind === 'bypass' ||
    summary.resultKind === 'route-options' ||
    summary.resultKind === 'action'
  ) {
    return 'action';
  }
  if (summary.resultKind === 'other') return 'other';
  if (summary.resultKind === 'outbound') {
    if (!summary.outbound) return 'missing';
    if (summary.outbound === '直连' || summary.outbound === 'direct') return 'direct';
    return 'outbound';
  }
  return 'none';
}

export function ruleSetTags(rule) {
  if (!rule) return [];
  const tags = [];
  const collect = (item) => {
    if (!item || typeof item !== 'object') return;
    if (item.rule_set != null && item.rule_set !== '') {
      const raw = Array.isArray(item.rule_set) ? item.rule_set : [item.rule_set];
      for (const tag of raw) {
        const s = String(tag).trim();
        if (s) tags.push(s);
      }
    }
    if (isLogicalRule(item) && Array.isArray(item.rules)) {
      for (const sub of item.rules) collect(sub);
    }
  };
  collect(rule);
  return [...new Set(tags)];
}

export function findUndefinedRuleTags(rule, definedTags) {
  const defined = new Set(definedTags || []);
  return ruleSetTags(rule).filter((tag) => !defined.has(tag));
}

function tokenList(value) {
  if (Array.isArray(value)) return value.map((item) => String(item));
  if (value == null || value === '') return [];
  return [String(value)];
}

function cleanTokens(tokens) {
  return (Array.isArray(tokens) ? tokens : []).map((token) => String(token).trim()).filter(Boolean);
}

function sameList(tokens, original) {
  if (original === undefined) return false;
  const current = tokenList(original);
  if (current.length !== tokens.length) return false;
  return current.every((item, index) => item === tokens[index]);
}

function conditionFromValue(field, value) {
  const meta = FIELD_BY_NAME.get(field);
  if (!meta) return null;
  if (meta.kind === 'boolean') {
    return { field, kind: 'boolean', bool: value === true, original: value };
  }
  return {
    field,
    kind: meta.kind,
    tokens: tokenList(value),
    original: cloneJson(value),
  };
}

function blankCondition(field) {
  const meta = FIELD_BY_NAME.get(field);
  if (!meta) return null;
  if (meta.kind === 'boolean') {
    return { field, kind: 'boolean', bool: true, original: undefined };
  }
  return { field, kind: meta.kind, tokens: [], original: undefined };
}

export function createDraft(rule) {
  const source = rule && typeof rule === 'object' && !Array.isArray(rule) ? cloneJson(rule) : {};
  if (isLogicalRule(source)) {
    return {
      logical: true,
      rawText: JSON.stringify(source, null, 2),
      conditions: [],
      resultMode: 'outbound',
      outbound: '',
      method: '',
      server: '',
      preserveRouteAction: false,
      otherText: '{}',
      otherExpanded: false,
    };
  }

  const conditions = [];
  const other = {};
  const action = typeof source.action === 'string' ? source.action : '';
  const ownedActionFields = new Set(['outbound', 'action']);
  if (action === 'reject') ownedActionFields.add('method');
  if (action === 'resolve') ownedActionFields.add('server');

  for (const [key, value] of Object.entries(source)) {
    if (ownedActionFields.has(key)) continue;
    if (FIELD_BY_NAME.has(key)) {
      const condition = conditionFromValue(key, value);
      if (condition) conditions.push(condition);
    } else {
      other[key] = value;
    }
  }

  let resultMode = 'outbound';
  let preserveRouteAction = false;
  if (action === 'resolve') {
    resultMode = 'resolve';
  } else if (DEDICATED_ACTIONS.has(action)) {
    resultMode = action;
  } else if (action === 'route') {
    preserveRouteAction = true;
  } else if (action) {
    resultMode = 'other';
    other.action = action;
  }

  return {
    logical: false,
    rawText: '',
    conditions,
    resultMode,
    outbound: source.outbound != null && source.outbound !== '' ? String(source.outbound) : '',
    method: action === 'reject' && typeof source.method === 'string' ? source.method : '',
    server: action === 'resolve' && typeof source.server === 'string' ? source.server : '',
    preserveRouteAction,
    otherText: JSON.stringify(other, null, 2),
    otherExpanded: Object.keys(other).length > 0,
  };
}

export function createNewDraft(preferredOutbound) {
  const outbound = preferredOutbound ? String(preferredOutbound) : '默认策略';
  return {
    logical: false,
    rawText: '',
    conditions: [blankCondition('rule_set')],
    resultMode: 'outbound',
    outbound,
    method: '',
    server: '',
    preserveRouteAction: false,
    otherText: '{}',
    otherExpanded: false,
  };
}

export function createNewLogicalRouteDraft(preferredOutbound) {
  const outbound = preferredOutbound ? String(preferredOutbound) : '默认策略';
  return {
    logical: true,
    rawText: JSON.stringify(
      {
        type: 'logical',
        mode: 'and',
        rules: [{ domain_suffix: ['example.com'] }],
        outbound,
      },
      null,
      2,
    ),
    conditions: [],
    resultMode: 'outbound',
    outbound: '',
    method: '',
    server: '',
    preserveRouteAction: false,
    otherText: '{}',
    otherExpanded: false,
  };
}

function validatePortsCondition(cond) {
  const tokens = cleanTokens(cond.tokens);
  for (const token of tokens) {
    if (!/^[0-9]+$/.test(token)) {
      return `${cond.field} 端口 "${token}" 必须是 1-65535 的整数`;
    }
    const number = Number(token);
    if (!Number.isInteger(number) || number < 1 || number > 65535) {
      return `${cond.field} 端口 "${token}" 超出范围 (1-65535)`;
    }
  }
  return '';
}

function validateIntsCondition(cond) {
  const tokens = cleanTokens(cond.tokens);
  for (const token of tokens) {
    if (!/^[0-9]+$/.test(token)) {
      return `${cond.field} 值 "${token}" 必须是整数`;
    }
  }
  return '';
}

function writePorts(cond, { portRange = true } = {}) {
  const tokens = cleanTokens(cond.tokens);
  if (tokens.length === 0) return undefined;
  const nums = tokens.map((token) => {
    if (!/^[0-9]+$/.test(token)) return token;
    const number = Number(token);
    if (!Number.isInteger(number)) return token;
    if (portRange && (number < 1 || number > 65535)) return token;
    return number;
  });
  if (cond.original !== undefined && sameList(tokens, cond.original)) {
    return cloneJson(cond.original);
  }
  if (typeof cond.original === 'number' && nums.length === 1 && typeof nums[0] === 'number') {
    return nums[0];
  }
  if (Array.isArray(cond.original)) return nums;
  if (nums.length === 1 && typeof nums[0] === 'number') return nums[0];
  return nums;
}

function writeTokens(cond) {
  const tokens = cleanTokens(cond.tokens);
  if (tokens.length === 0) return undefined;
  if (cond.original !== undefined && sameList(tokens, cond.original)) {
    return cloneJson(cond.original);
  }
  if (typeof cond.original === 'string' && tokens.length === 1) return tokens[0];
  if (Array.isArray(cond.original)) return tokens.slice();
  const meta = FIELD_BY_NAME.get(cond.field);
  if (meta?.emptyShape === 'string' && tokens.length === 1) return tokens[0];
  return tokens.slice();
}

function writeCondition(cond) {
  if (!cond || !FIELD_BY_NAME.has(cond.field)) return undefined;
  if (cond.kind === 'boolean') return cond.bool === true;
  if (cond.kind === 'ports') return writePorts(cond, { portRange: true });
  if (cond.kind === 'ints') return writePorts(cond, { portRange: false });
  return writeTokens(cond);
}

export function matchConditionFromValue(field, value) {
  return conditionFromValue(field, value);
}

export function writeMatchCondition(cond) {
  return writeCondition(cond);
}

export function matchPhrase(field, value) {
  return conditionPhrase(field, value);
}

export function applyDraft(draft) {
  if (!draft || typeof draft !== 'object') {
    throw new Error('没有草稿');
  }
  if (draft.logical) {
    const parsed = JSON.parse(draft.rawText || '');
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      throw new Error('规则必须是 JSON 对象');
    }
    return parsed;
  }

  const rule = cloneJson(readOther(draft));
  for (const cond of draft.conditions || []) {
    const written = writeCondition(cond);
    if (written === undefined) delete rule[cond.field];
    else rule[cond.field] = written;
  }

  if (draft.resultMode === 'resolve') {
    rule.action = 'resolve';
    delete rule.outbound;
    delete rule.method;
    const server = String(draft.server || '').trim();
    if (server) rule.server = server;
    else delete rule.server;
    return rule;
  }

  if (DEDICATED_ACTIONS.has(draft.resultMode)) {
    rule.action = draft.resultMode;
    delete rule.outbound;
    delete rule.server;
    if (draft.resultMode === 'reject' && draft.method) {
      rule.method = draft.method;
    } else {
      delete rule.method;
    }
    return rule;
  }

  delete rule.method;
  delete rule.server;

  if (draft.resultMode === 'outbound') {
    if (draft.preserveRouteAction) rule.action = 'route';
    else delete rule.action;
    if (draft.outbound) rule.outbound = draft.outbound;
    else delete rule.outbound;
    return rule;
  }

  if (draft.outbound) rule.outbound = draft.outbound;
  else delete rule.outbound;
  return rule;
}

export function draftError(draft) {
  if (!draft) return '没有草稿';
  if (draft.logical) {
    try {
      const parsed = JSON.parse(draft.rawText || '');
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
  for (const cond of draft.conditions || []) {
    if (cond.kind === 'ports') {
      const err = validatePortsCondition(cond);
      if (err) return err;
    } else if (cond.kind === 'ints') {
      const err = validateIntsCondition(cond);
      if (err) return err;
    }
  }
  if (draft.resultMode === 'outbound' && !String(draft.outbound || '').trim()) {
    return '请选择目标出站';
  }
  try {
    readOther(draft);
    return '';
  } catch (err) {
    if (err && err.message === '其他字段必须是 JSON 对象') return err.message;
    return '其他字段 JSON 不合法';
  }
}

export function draftWarning(draft) {
  if (!draft || draft.logical || draftError(draft)) return '';
  try {
    const summary = summarizeRouteRule(applyDraft(draft));
    if (summary.resultKind === 'outbound' && !summary.conditionsText) {
      return '没有匹配条件，会命中全部流量';
    }
  } catch {
    return '';
  }
  return '';
}

export function selectResultMode(draft, mode) {
  const next = cloneJson(draft);
  next.resultMode = mode;
  if (mode !== 'outbound') next.preserveRouteAction = false;
  if (mode !== 'reject') next.method = '';
  if (mode !== 'resolve') next.server = '';
  if (mode !== 'other' && next.otherText) {
    try {
      const other = JSON.parse(next.otherText);
      if (other && typeof other === 'object' && !Array.isArray(other) && 'action' in other) {
        delete other.action;
        next.otherText = JSON.stringify(other, null, 2);
        next.otherExpanded = Object.keys(other).length > 0;
      }
    } catch {
      // Leave invalid JSON for draftError to block completion.
    }
  }
  return next;
}

export function addCondition(draft, field) {
  const next = cloneJson(draft);
  if (!FIELD_BY_NAME.has(field)) return next;
  if ((next.conditions || []).some((cond) => cond.field === field)) return next;
  next.conditions = [...(next.conditions || []), blankCondition(field)];
  return next;
}

export function removeCondition(draft, field) {
  const next = cloneJson(draft);
  next.conditions = (next.conditions || []).filter((cond) => cond.field !== field);
  return next;
}

export function outboundOptions({
  policyTags = [],
  nodeGroupTags = [],
  endpointTags = [],
  current = '',
} = {}) {
  const options = [];
  const seen = new Set();
  const push = (tag, type) => {
    if (tag == null) return;
    const value = String(tag).trim();
    if (!value || seen.has(value)) return;
    seen.add(value);
    options.push({ value, type, defined: type !== 'unknown' });
  };
  for (const tag of policyTags) push(tag, 'policy');
  for (const tag of nodeGroupTags) push(tag, 'node_group');
  for (const tag of endpointTags) push(tag, 'endpoint');
  if (current != null && String(current).trim() && !seen.has(String(current).trim())) {
    push(current, 'unknown');
  }
  return options;
}

function ruleList(rules) {
  return Array.isArray(rules) ? rules.slice() : [];
}

export function appendRule(rules, rule) {
  const list = ruleList(rules);
  list.push(rule);
  return list;
}

export function replaceRule(rules, index, rule) {
  const list = ruleList(rules);
  if (index < 0 || index >= list.length) return list;
  list[index] = rule;
  return list;
}

export function removeRule(rules, index) {
  return ruleList(rules).filter((_, itemIndex) => itemIndex !== index);
}

export function moveRule(rules, index, direction) {
  const list = ruleList(rules);
  const target = index + direction;
  if (index < 0 || target < 0 || index >= list.length || target >= list.length) return list;
  const [item] = list.splice(index, 1);
  list.splice(target, 0, item);
  return list;
}

export function reorderRule(rules, from, to) {
  const list = ruleList(rules);
  if (from < 0 || to < 0 || from >= list.length || to >= list.length || from === to) return list;
  const [item] = list.splice(from, 1);
  list.splice(to, 0, item);
  return list;
}

function routeBase(route) {
  return route && typeof route === 'object' && !Array.isArray(route) ? { ...route } : {};
}

export function withRules(route, rules) {
  const next = routeBase(route);
  next.rules = Array.isArray(rules) ? rules : [];
  return next;
}

export function withFinal(route, finalValue) {
  const next = routeBase(route);
  if (finalValue) next.final = finalValue;
  else delete next.final;
  return next;
}

export function readDomainResolver(route) {
  const raw = route?.default_domain_resolver;
  if (typeof raw === 'string') {
    return { server: raw.trim(), clientSubnet: '', strategy: '' };
  }
  if (raw && typeof raw === 'object' && !Array.isArray(raw)) {
    return {
      server: typeof raw.server === 'string' ? raw.server.trim() : '',
      clientSubnet: typeof raw.client_subnet === 'string' ? raw.client_subnet : '',
      strategy: typeof raw.strategy === 'string' ? raw.strategy : '',
    };
  }
  return { server: '', clientSubnet: '', strategy: '' };
}

export function withDomainResolver(route, patch = {}) {
  const next = routeBase(route);
  const current =
    typeof next.default_domain_resolver === 'string'
      ? next.default_domain_resolver.trim()
        ? { server: next.default_domain_resolver.trim() }
        : {}
      : next.default_domain_resolver &&
          typeof next.default_domain_resolver === 'object' &&
          !Array.isArray(next.default_domain_resolver)
        ? { ...next.default_domain_resolver }
        : {};
  if (Object.prototype.hasOwnProperty.call(patch, 'server')) {
    if (patch.server) current.server = patch.server;
    else delete current.server;
  }
  if (Object.prototype.hasOwnProperty.call(patch, 'clientSubnet')) {
    if (patch.clientSubnet) current.client_subnet = patch.clientSubnet;
    else delete current.client_subnet;
  }
  if (Object.prototype.hasOwnProperty.call(patch, 'strategy')) {
    if (patch.strategy) current.strategy = patch.strategy;
    else delete current.strategy;
  }
  if (Object.keys(current).length === 0) delete next.default_domain_resolver;
  else next.default_domain_resolver = current;
  return next;
}

export function withAutoDetect(route, enabled) {
  const next = routeBase(route);
  next.auto_detect_interface = Boolean(enabled);
  return next;
}
