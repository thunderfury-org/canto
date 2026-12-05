import { cloneJson, readOther } from './jsonUtils.js';

export const LOG_LEVELS = ['trace', 'debug', 'info', 'warn', 'error', 'fatal', 'panic'];

export const CLASH_MODES = [
  { id: 'rule', label: 'rule (规则模式)' },
  { id: 'global', label: 'global (全局代理)' },
  { id: 'direct', label: 'direct (全部直连)' },
];

export const DEFAULT_CLASH_API = {
  external_controller: '127.0.0.1:9090',
  external_ui: 'ui',
  secret: '',
  external_ui_download_url:
    'https://github.com/Zephyruso/zashboard/releases/latest/download/dist.zip',
  default_mode: 'rule',
};

const LOG_KEYS = ['disabled', 'level', 'timestamp', 'output'];
const CLASH_KEYS = [
  'external_controller',
  'external_ui',
  'secret',
  'external_ui_download_url',
  'external_ui_download_detour',
  'default_mode',
  'access_control_allow_origin',
  'access_control_allow_private_network',
];
const CACHE_KEYS = ['enabled', 'path', 'cache_id', 'store_fakeip', 'store_dns'];

function asObject(value) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  return value;
}

function cloneObject(value) {
  const source = asObject(value);
  return source ? cloneJson(source) : {};
}

function emptyToNull(value) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  return Object.keys(value).length > 0 ? value : null;
}

function otherText(source, known) {
  const other = {};
  for (const [key, value] of Object.entries(asObject(source) || {})) {
    if (known.includes(key)) continue;
    other[key] = value;
  }
  return JSON.stringify(other, null, 2);
}

export function logLevelOptions(current) {
  const options = LOG_LEVELS.map((value) => ({ value, known: true }));
  if (current && !LOG_LEVELS.includes(current)) options.push({ value: current, known: false });
  return options;
}

export function clashModeOptions(current) {
  const options = CLASH_MODES.map((item) => ({ value: item.id, label: item.label, known: true }));
  if (current && !CLASH_MODES.some((item) => item.id === current)) {
    options.push({ value: current, label: current, known: false });
  }
  return options;
}

export function logOtherText(log) {
  return otherText(log, LOG_KEYS);
}

export function clashOtherText(experimental) {
  return otherText(asObject(experimental)?.clash_api, CLASH_KEYS);
}

export function cacheOtherText(experimental) {
  return otherText(asObject(experimental)?.cache_file, CACHE_KEYS);
}

export function sectionJsonText(value, fallbackEmpty = '{}') {
  if (value == null) return fallbackEmpty;
  return JSON.stringify(value, null, 2);
}

export function withLogDisabled(log, disabled) {
  const next = cloneObject(log);
  if (disabled === true) next.disabled = true;
  else delete next.disabled;
  return emptyToNull(next);
}

export function withLogLevel(log, level) {
  const next = cloneObject(log);
  const value = String(level ?? '').trim();
  if (value) next.level = value;
  else delete next.level;
  return emptyToNull(next);
}

export function withLogTimestamp(log, checked) {
  const next = cloneObject(log);
  if (checked === true) next.timestamp = true;
  else delete next.timestamp;
  return emptyToNull(next);
}

export function withLogOutput(log, output) {
  const next = cloneObject(log);
  const value = String(output ?? '').trim();
  if (value) next.output = value;
  else delete next.output;
  return emptyToNull(next);
}

export function withLogOther(log, text) {
  const other = readOther(text);
  for (const key of LOG_KEYS) delete other[key];
  const next = cloneObject(log);
  for (const key of Object.keys(next)) {
    if (!LOG_KEYS.includes(key)) delete next[key];
  }
  Object.assign(next, other);
  return emptyToNull(next);
}

export function enableClashApi(experimental) {
  const next = cloneObject(experimental);
  next.clash_api = cloneJson(DEFAULT_CLASH_API);
  return next;
}

export function disableClashApi(experimental) {
  const next = cloneObject(experimental);
  delete next.clash_api;
  return emptyToNull(next);
}

export function withClashField(experimental, key, value) {
  if (!CLASH_KEYS.includes(key)) throw new Error('未知 Clash 字段');
  const next = cloneObject(experimental);
  const clash = cloneObject(next.clash_api);
  if (key === 'access_control_allow_private_network') {
    if (value === true) clash[key] = true;
    else delete clash[key];
  } else if (key === 'access_control_allow_origin') {
    const items = Array.isArray(value)
      ? value.map((v) => String(v).trim()).filter(Boolean)
      : String(value ?? '')
          .split(/[\s,，]+/)
          .map((v) => v.trim())
          .filter(Boolean);
    if (items.length > 0) clash[key] = items;
    else delete clash[key];
  } else {
    const text = String(value ?? '').trim();
    if (text) clash[key] = text;
    else delete clash[key];
  }
  if (Object.keys(clash).length === 0) delete next.clash_api;
  else next.clash_api = clash;
  return emptyToNull(next);
}

export function withClashOther(experimental, text) {
  const other = readOther(text);
  for (const key of CLASH_KEYS) delete other[key];
  const next = cloneObject(experimental);
  const clash = cloneObject(next.clash_api);
  for (const key of Object.keys(clash)) {
    if (!CLASH_KEYS.includes(key)) delete clash[key];
  }
  Object.assign(clash, other);
  if (Object.keys(clash).length === 0) delete next.clash_api;
  else next.clash_api = clash;
  return emptyToNull(next);
}

export function withCacheEnabled(experimental, checked) {
  const next = cloneObject(experimental);
  const cache = cloneObject(next.cache_file);
  if (checked === true) cache.enabled = true;
  else delete cache.enabled;
  if (Object.keys(cache).length === 0) delete next.cache_file;
  else next.cache_file = cache;
  return emptyToNull(next);
}

export function withCacheField(experimental, key, value) {
  if (!CACHE_KEYS.includes(key) || key === 'enabled') throw new Error('未知 Cache 字段');
  const next = cloneObject(experimental);
  const cache = cloneObject(next.cache_file);
  if (key === 'store_fakeip' || key === 'store_dns') {
    if (value === true) cache[key] = true;
    else delete cache[key];
  } else {
    const text = String(value ?? '').trim();
    if (text) cache[key] = text;
    else delete cache[key];
  }
  if (Object.keys(cache).length === 0) delete next.cache_file;
  else next.cache_file = cache;
  return emptyToNull(next);
}

export function withCacheOther(experimental, text) {
  const other = readOther(text);
  for (const key of CACHE_KEYS) delete other[key];
  if (Object.hasOwn(other, 'store_rdrc') || Object.hasOwn(other, 'rdrc_timeout')) {
    throw new Error('cache_file 包含 sing-box 1.14 已移除字段 store_rdrc/rdrc_timeout');
  }
  const next = cloneObject(experimental);
  const existing = asObject(next.cache_file) || {};
  const cache = { ...other };
  for (const key of CACHE_KEYS) {
    if (Object.hasOwn(existing, key)) cache[key] = existing[key];
  }
  if (Object.keys(cache).length === 0) delete next.cache_file;
  else next.cache_file = cache;
  return emptyToNull(next);
}

export function withExperimentalSection(experimental, sectionKey, text) {
  if (!['v2ray_api', 'debug'].includes(sectionKey)) throw new Error('未知 experimental 分区');
  const parsed = readOther(text);
  const next = cloneObject(experimental);
  if (Object.keys(parsed).length === 0) {
    delete next[sectionKey];
  } else {
    next[sectionKey] = parsed;
  }
  return emptyToNull(next);
}

export function parseTopLevelModuleJson(key, text) {
  const trimmed = String(text ?? '').trim();
  if (!trimmed) return null;
  let parsed;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error(`${key} JSON 不合法`);
  }
  if (key === 'services') {
    if (!Array.isArray(parsed)) throw new Error('services 必须是 JSON 数组');
    return parsed.length > 0 ? parsed : null;
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error(`${key} 必须是 JSON 对象`);
  }
  return Object.keys(parsed).length > 0 ? parsed : null;
}
