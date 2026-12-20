import { cloneJson } from './jsonUtils.js';

export const DNS_OVERRIDE_SCALARS = [
  'strategy',
  'final',
  'disable_cache',
  'disable_expire',
  'reverse_mapping',
  'client_subnet',
  'cache_capacity',
];

const DNS_OVERRIDE_SET = new Set(DNS_OVERRIDE_SCALARS);

function isPlainObject(value) {
  return Boolean(value && typeof value === 'object' && !Array.isArray(value));
}

export function canonicalizeJson(value) {
  if (Array.isArray(value)) {
    return value.map(canonicalizeJson);
  }
  if (isPlainObject(value)) {
    const out = {};
    for (const key of Object.keys(value).sort()) {
      const entry = value[key];
      if (entry !== undefined) {
        out[key] = canonicalizeJson(entry);
      }
    }
    return out;
  }
  return value;
}

export function canonicalJsonKey(value) {
  return JSON.stringify(canonicalizeJson(value));
}

export function canonicalJsonEqual(left, right) {
  if (left === undefined || right === undefined) {
    return left === right;
  }
  return canonicalJsonKey(left) === canonicalJsonKey(right);
}

export function normalizeDnsServerPatchEntry(rawPatch) {
  if (!isPlainObject(rawPatch)) return null;
  const cleaned = {};
  for (const [key, value] of Object.entries(rawPatch)) {
    if (key === 'tag' || value === undefined) continue;
    cleaned[key] = value === null ? null : cloneJson(value);
  }
  return Object.keys(cleaned).length > 0 ? cleaned : null;
}

export function normalizeDnsServers(raw) {
  const suppress = [];
  const seenSuppress = new Set();
  for (const item of Array.isArray(raw?.suppress) ? raw.suppress : []) {
    if (typeof item !== 'string') continue;
    const tag = item.trim();
    if (!tag || seenSuppress.has(tag)) continue;
    seenSuppress.add(tag);
    suppress.push(tag);
  }

  const patch = {};
  if (isPlainObject(raw?.patch)) {
    for (const [rawTag, rawPatch] of Object.entries(raw.patch)) {
      const tag = String(rawTag || '').trim();
      if (!tag) continue;
      const cleaned = normalizeDnsServerPatchEntry(rawPatch);
      if (cleaned) patch[tag] = cleaned;
    }
  }

  const add = Array.isArray(raw?.add) ? raw.add.filter(isPlainObject).map(cloneJson) : [];
  return { suppress, patch, add };
}

export function compactDnsServers(servers) {
  const out = {};
  if (servers.suppress.length > 0) out.suppress = servers.suppress;
  if (Object.keys(servers.patch).length > 0) out.patch = servers.patch;
  if (servers.add.length > 0) out.add = servers.add;
  return out;
}

export function normalizeDnsScalars(rawScalars) {
  const scalars = {};
  if (!isPlainObject(rawScalars)) return scalars;
  for (const key of DNS_OVERRIDE_SCALARS) {
    if (!Object.hasOwn(rawScalars, key)) continue;
    const value = rawScalars[key];
    if (value === undefined) continue;
    scalars[key] = value === null ? null : cloneJson(value);
  }
  return scalars;
}

export function assertDnsScalarKey(key) {
  if (!DNS_OVERRIDE_SET.has(key)) {
    throw new Error(`不支持的 dns 标量覆写字段: ${key}`);
  }
}

export function isDnsScalarOverridden(overlay, key) {
  return Boolean(
    DNS_OVERRIDE_SET.has(key) && overlay?.dns?.scalars && Object.hasOwn(overlay.dns.scalars, key),
  );
}

export function initialDnsScalarOverrideValue(baseContent, key) {
  assertDnsScalarKey(key);
  const baseDns = baseContent?.dns;
  if (key === 'strategy' || key === 'final' || key === 'client_subnet') {
    return typeof baseDns?.[key] === 'string' && baseDns[key] ? baseDns[key] : null;
  }
  if (key === 'disable_cache' || key === 'disable_expire' || key === 'reverse_mapping') {
    return typeof baseDns?.[key] === 'boolean' ? baseDns[key] : false;
  }
  if (key === 'cache_capacity') {
    return typeof baseDns?.cache_capacity === 'number' &&
      Number.isInteger(baseDns.cache_capacity) &&
      baseDns.cache_capacity >= 0
      ? baseDns.cache_capacity
      : null;
  }
  return null;
}

export function getBaseDnsServers(baseContent) {
  const servers = baseContent?.dns?.servers;
  return Array.isArray(servers) ? servers.filter(isPlainObject).map(cloneJson) : [];
}

export function mergeDnsServerPatch(baseServer, patchObj) {
  const merged = isPlainObject(baseServer) ? cloneJson(baseServer) : {};
  if (!isPlainObject(patchObj)) return merged;
  for (const [key, value] of Object.entries(patchObj)) {
    if (key === 'tag' || value === undefined) continue;
    if (value === null) {
      delete merged[key];
    } else {
      merged[key] = cloneJson(value);
    }
  }
  return merged;
}

function domainResolversSemanticallyEqual(baseVal, editedVal) {
  if (canonicalJsonEqual(baseVal, editedVal)) return true;
  if (
    isPlainObject(baseVal) &&
    Object.keys(baseVal).length === 1 &&
    typeof baseVal.server === 'string' &&
    typeof editedVal === 'string'
  ) {
    return baseVal.server.trim() === editedVal.trim();
  }
  return false;
}

export function computeDnsServerPatch(baseServer, editedServer) {
  const base = isPlainObject(baseServer) ? baseServer : {};
  const edited = isPlainObject(editedServer) ? editedServer : {};
  const patch = {};
  for (const key of Object.keys(edited)) {
    if (key === 'tag' || edited[key] === undefined) continue;
    const isSame =
      Object.hasOwn(base, key) &&
      (key === 'domain_resolver'
        ? domainResolversSemanticallyEqual(base[key], edited[key])
        : canonicalJsonEqual(base[key], edited[key]));
    if (!isSame) {
      patch[key] = cloneJson(edited[key]);
    }
  }
  for (const key of Object.keys(base)) {
    if (key === 'tag') continue;
    if (!Object.hasOwn(edited, key)) {
      patch[key] = null;
    }
  }
  return patch;
}

export function applyDnsServersOverlayList(baseServers, serversOverlay) {
  const suppressedSet = new Set(serversOverlay.suppress);
  const next = [];
  for (const server of baseServers) {
    if (!isPlainObject(server)) {
      next.push(cloneJson(server));
      continue;
    }
    const tag = String(server.tag || '').trim();
    if (tag && suppressedSet.has(tag)) continue;
    const patchObj = tag ? serversOverlay.patch[tag] : null;
    next.push(patchObj ? mergeDnsServerPatch(server, patchObj) : cloneJson(server));
  }
  next.push(...serversOverlay.add.map(cloneJson));
  return next;
}

export function synthesizeDnsServers(targetMap, serversOverlay, hasServersOverlay) {
  if (!hasServersOverlay) return;
  const hadServers = Object.hasOwn(targetMap, 'servers');
  const baseServers = Array.isArray(targetMap.servers) ? targetMap.servers : [];
  const nextServers = applyDnsServersOverlayList(baseServers, serversOverlay);
  if (hadServers || nextServers.length > 0) {
    targetMap.servers = nextServers;
  }
}

export function applyDnsScalarsToTarget(dnsObj, scalars, { coerceBooleans = false } = {}) {
  for (const key of DNS_OVERRIDE_SCALARS) {
    if (!Object.hasOwn(scalars || {}, key)) continue;
    const value = scalars[key];
    if (value == null) {
      delete dnsObj[key];
    } else if (
      coerceBooleans &&
      (key === 'disable_cache' || key === 'disable_expire' || key === 'reverse_mapping')
    ) {
      dnsObj[key] = Boolean(value);
    } else {
      dnsObj[key] = cloneJson(value);
    }
  }
}
