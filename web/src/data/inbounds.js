import { cloneJson, readOther } from './jsonUtils.js';

export const INBOUND_TYPES = [
  'tun',
  'mixed',
  'http',
  'socks',
  'tproxy',
  'redirect',
  'direct',
  'shadowsocks',
  'vmess',
  'vless',
  'trojan',
  'hysteria2',
  'tuic',
  'naive',
  'anytls',
];

export const LISTEN_INBOUND_TYPES = new Set([
  'mixed',
  'http',
  'socks',
  'tproxy',
  'redirect',
  'direct',
]);

export const TUN_STACKS = ['system', 'gvisor', 'mixed'];
export const ENDPOINT_TYPES = ['tailscale', 'wireguard'];

const REMOVED_INBOUND_FIELDS = ['sniff', 'sniff_override_destination', 'domain_strategy'];
const REMOVED_TUN_FIELDS = ['inet4_address', 'inet6_address'];

const TUN_KEYS = [
  'interface_name',
  'address',
  'mtu',
  'stack',
  'auto_route',
  'strict_route',
  'auto_redirect',
  'route_address',
  'route_exclude_address',
  'endpoint_independent_nat',
  'udp_timeout',
];

const LISTEN_KEYS = [
  'listen',
  'listen_port',
  'network',
  'override_address',
  'override_port',
  'tcp_fast_open',
  'tcp_multi_path',
  'udp_fragment',
  'udp_timeout',
];

const INBOUND_KNOWN = ['tag', 'type', ...TUN_KEYS, ...LISTEN_KEYS];

const TAILSCALE_KEYS = [
  'auth_key',
  'accept_routes',
  'state_directory',
  'ephemeral',
  'hostname',
  'advertise_routes',
  'advertise_exit_node',
  'exit_node',
  'exit_node_allow_lan_access',
  'control_url',
  'udp_timeout',
  'detour',
];

const WIREGUARD_KEYS = [
  'private_key',
  'address',
  'listen_port',
  'mtu',
  'name',
  'system',
  'udp_timeout',
  'workers',
  'peers',
];

const ENDPOINT_KNOWN = ['tag', 'type', ...TAILSCALE_KEYS, ...WIREGUARD_KEYS];

function asObject(value) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return {};
  return value;
}

function stripKeys(target, keys) {
  for (const key of keys) delete target[key];
}

function nonEmpty(value) {
  return value != null && String(value).trim() !== '';
}

function takeString(value) {
  if (value == null) return { text: '', owned: true };
  if (typeof value === 'string') return { text: value, owned: true };
  return { text: '', owned: false };
}

function takeFlag(value) {
  if (value == null) return { checked: false, owned: true };
  if (typeof value === 'boolean') return { checked: value === true, owned: true };
  return { checked: false, owned: false };
}

function takeScalar(value) {
  if (value == null || value === '') return { text: '', owned: true };
  if (typeof value === 'number' && Number.isFinite(value))
    return { text: String(value), owned: true };
  if (typeof value === 'string') return { text: value, owned: true };
  return { text: '', owned: false };
}

function takeAddress(value) {
  if (value == null) return { text: '', owned: true };
  if (typeof value === 'string') return { text: value.trim(), owned: true };
  if (
    Array.isArray(value) &&
    value.every((item) => item == null || typeof item === 'string' || typeof item === 'number')
  ) {
    return {
      text: value
        .map((item) => (item == null ? '' : String(item).trim()))
        .filter(Boolean)
        .join(', '),
      owned: true,
    };
  }
  return { text: '', owned: false };
}

function parsePort(text) {
  const raw = String(text ?? '').trim();
  if (!raw) return { ok: true, empty: true };
  if (!/^[0-9]+$/.test(raw)) return { ok: false };
  const value = Number(raw);
  if (!Number.isInteger(value) || value < 1 || value > 65535) return { ok: false };
  return { ok: true, empty: false, value };
}

function parsePositiveInt(text) {
  const raw = String(text ?? '').trim();
  if (!raw) return { ok: true, empty: true };
  if (!/^[0-9]+$/.test(raw)) return { ok: false };
  const value = Number(raw);
  if (!Number.isInteger(value) || value < 1) return { ok: false };
  return { ok: true, empty: false, value };
}

function parseAddressList(text) {
  return String(text ?? '')
    .split(/[\s,，、]+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

function writeString(obj, key, text) {
  const value = String(text ?? '').trim();
  if (value) obj[key] = value;
  else delete obj[key];
}

function writeFlag(obj, key, checked) {
  if (checked === true) obj[key] = true;
  else delete obj[key];
}

function writeAddressList(obj, key, text) {
  const items = parseAddressList(text);
  if (items.length > 0) obj[key] = items;
  else delete obj[key];
}

function writePortField(obj, key, text) {
  const parsed = parsePort(text);
  if (!parsed.ok) throw new Error('端口必须是 1-65535 的整数');
  if (parsed.empty) delete obj[key];
  else obj[key] = parsed.value;
}

function writePositiveInt(obj, key, text, label) {
  const parsed = parsePositiveInt(text);
  if (!parsed.ok) throw new Error(`${label} 必须是正整数`);
  if (parsed.empty) delete obj[key];
  else obj[key] = parsed.value;
}

function otherFrom(source, owned) {
  const other = {};
  for (const [key, value] of Object.entries(source)) {
    if (owned.has(key)) continue;
    other[key] = cloneJson(value);
  }
  return other;
}

function nextTag(tags, base) {
  const used = new Set((tags || []).map((tag) => String(tag)));
  if (!used.has(base)) return base;
  let n = 2;
  let tag = `${base}-${n}`;
  while (used.has(tag)) {
    n += 1;
    tag = `${base}-${n}`;
  }
  return tag;
}

export function typeOptions(known, current) {
  const options = known.map((value) => ({ value, known: true }));
  if (current && !known.includes(current)) options.push({ value: current, known: false });
  return options;
}

export function duplicateTags(items) {
  const counts = new Map();
  for (const item of items || []) {
    const tag = item?.tag ? String(item.tag).trim() : '';
    if (!tag) continue;
    counts.set(tag, (counts.get(tag) || 0) + 1);
  }
  return [...counts.entries()].filter(([, count]) => count > 1).map(([tag]) => tag);
}

export function inboundFamily(type) {
  if (type === 'tun') return 'tun';
  if (LISTEN_INBOUND_TYPES.has(type)) return 'listen';
  return 'other';
}

export function endpointFamily(type) {
  if (type === 'tailscale' || type === 'wireguard') return type;
  return 'other';
}

function isKnownInbound(type) {
  return INBOUND_TYPES.includes(type);
}

function isKnownEndpoint(type) {
  return ENDPOINT_TYPES.includes(type);
}

function inboundFamilyKeys(type) {
  if (type === 'tun') return TUN_KEYS;
  if (isKnownInbound(type)) return LISTEN_KEYS;
  return [];
}

function endpointFamilyKeys(type) {
  if (type === 'tailscale') return TAILSCALE_KEYS;
  if (type === 'wireguard') return WIREGUARD_KEYS;
  return [];
}

export function summarizeInbound(inbound) {
  const type = inbound?.type ? String(inbound.type) : '';
  const tag = inbound?.tag ? String(inbound.tag).trim() : '';
  let summary = '未设置';
  if (type === 'tun') {
    const iface = nonEmpty(inbound?.interface_name) ? String(inbound.interface_name).trim() : '';
    const address = Array.isArray(inbound?.address)
      ? inbound.address.map((item) => String(item).trim()).filter(Boolean)
      : [];
    const parts = [];
    if (iface) parts.push(iface);
    if (address.length > 0) parts.push(address.join(', '));
    if (nonEmpty(inbound?.stack)) parts.push(`stack:${inbound.stack}`);
    summary = parts.join(' · ') || '未设置接口';
  } else if (inboundFamily(type) === 'listen') {
    const listen = nonEmpty(inbound?.listen) ? String(inbound.listen).trim() : '';
    const port = inbound?.listen_port;
    const hasPort = port != null && String(port).trim() !== '';
    if (listen && hasPort) summary = `${listen}:${port}`;
    else if (hasPort) summary = `端口 ${port}`;
    else if (listen) summary = listen;
    else summary = '未设置监听';
  } else if (type) {
    summary = '自定义字段';
  }
  return { tag, type, summary };
}

export function summarizeEndpoint(endpoint) {
  const type = endpoint?.type ? String(endpoint.type) : '';
  const tag = endpoint?.tag ? String(endpoint.tag).trim() : '';
  let summary = '自定义字段';
  if (type === 'tailscale') {
    const parts = [nonEmpty(endpoint?.auth_key) ? '密钥已设置' : '密钥未设置'];
    if (endpoint?.accept_routes === true) parts.push('接受路由');
    if (nonEmpty(endpoint?.hostname)) parts.push(String(endpoint.hostname));
    summary = parts.join(' · ');
  } else if (type === 'wireguard') {
    const parts = [nonEmpty(endpoint?.private_key) ? '密钥已设置' : '密钥未设置'];
    if (Array.isArray(endpoint?.address) && endpoint.address.length > 0) {
      parts.push(endpoint.address.map((item) => String(item)).join(', '));
    }
    if (endpoint?.listen_port != null && String(endpoint.listen_port).trim() !== '') {
      parts.push(`端口 ${endpoint.listen_port}`);
    }
    if (Array.isArray(endpoint?.peers) && endpoint.peers.length > 0) {
      parts.push(`${endpoint.peers.length} 个 Peer`);
    }
    summary = parts.join(' · ');
  }
  return { tag, type, summary };
}

function blankInboundDraft() {
  return {
    tag: '',
    type: 'mixed',
    interfaceName: '',
    interfaceOwned: true,
    addressText: '',
    addressOwned: true,
    mtu: '',
    mtuOwned: true,
    stack: '',
    stackOwned: true,
    autoRoute: false,
    autoRouteOwned: true,
    strictRoute: false,
    strictRouteOwned: true,
    autoRedirect: false,
    autoRedirectOwned: true,
    routeAddressText: '',
    routeAddressOwned: true,
    routeExcludeAddressText: '',
    routeExcludeAddressOwned: true,
    endpointIndependentNat: false,
    endpointIndependentNatOwned: true,
    listen: '',
    listenOwned: true,
    listenPort: '',
    portOwned: true,
    network: '',
    networkOwned: true,
    overrideAddress: '',
    overrideAddressOwned: true,
    overridePort: '',
    overridePortOwned: true,
    tcpFastOpen: false,
    tcpFastOpenOwned: true,
    tcpMultiPath: false,
    tcpMultiPathOwned: true,
    udpFragment: false,
    udpFragmentOwned: true,
    udpTimeout: '',
    udpTimeoutOwned: true,
    otherText: '{}',
    otherExpanded: false,
  };
}

export function createInboundDraft(inbound) {
  const source = asObject(inbound);
  const type = typeof source.type === 'string' ? source.type : '';
  const iface = takeString(source.interface_name);
  const address = takeAddress(source.address);
  const mtu = takeScalar(source.mtu);
  const stack = takeString(source.stack);
  const autoRoute = takeFlag(source.auto_route);
  const strictRoute = takeFlag(source.strict_route);
  const autoRedirect = takeFlag(source.auto_redirect);
  const routeAddress = takeAddress(source.route_address);
  const routeExcludeAddress = takeAddress(source.route_exclude_address);
  const endpointIndependentNat = takeFlag(source.endpoint_independent_nat);
  const listen = takeString(source.listen);
  const port = takeScalar(source.listen_port);
  const network = takeString(source.network);
  const overrideAddress = takeString(source.override_address);
  const overridePort = takeScalar(source.override_port);
  const tcpFastOpen = takeFlag(source.tcp_fast_open);
  const tcpMultiPath = takeFlag(source.tcp_multi_path);
  const udpFragment = takeFlag(source.udp_fragment);
  const udpTimeout = takeString(source.udp_timeout);

  const family = inboundFamily(type);
  const owned = new Set(['tag', 'type']);
  if (family === 'tun') {
    if (iface.owned) owned.add('interface_name');
    if (address.owned) owned.add('address');
    if (mtu.owned) owned.add('mtu');
    if (stack.owned) owned.add('stack');
    if (autoRoute.owned) owned.add('auto_route');
    if (strictRoute.owned) owned.add('strict_route');
    if (autoRedirect.owned) owned.add('auto_redirect');
    if (routeAddress.owned) owned.add('route_address');
    if (routeExcludeAddress.owned) owned.add('route_exclude_address');
    if (endpointIndependentNat.owned) owned.add('endpoint_independent_nat');
    if (udpTimeout.owned) owned.add('udp_timeout');
  } else if (family === 'listen') {
    if (listen.owned) owned.add('listen');
    if (port.owned) owned.add('listen_port');
    if (network.owned) owned.add('network');
    if (overrideAddress.owned) owned.add('override_address');
    if (overridePort.owned) owned.add('override_port');
    if (tcpFastOpen.owned) owned.add('tcp_fast_open');
    if (tcpMultiPath.owned) owned.add('tcp_multi_path');
    if (udpFragment.owned) owned.add('udp_fragment');
    if (udpTimeout.owned) owned.add('udp_timeout');
  }
  const other = otherFrom(source, owned);
  return {
    ...blankInboundDraft(),
    tag: source.tag != null ? String(source.tag) : '',
    type,
    interfaceName: iface.text,
    interfaceOwned: iface.owned,
    addressText: address.text,
    addressOwned: address.owned,
    mtu: mtu.text,
    mtuOwned: mtu.owned,
    stack: stack.text,
    stackOwned: stack.owned,
    autoRoute: autoRoute.checked,
    autoRouteOwned: autoRoute.owned,
    strictRoute: strictRoute.checked,
    strictRouteOwned: strictRoute.owned,
    autoRedirect: autoRedirect.checked,
    autoRedirectOwned: autoRedirect.owned,
    routeAddressText: routeAddress.text,
    routeAddressOwned: routeAddress.owned,
    routeExcludeAddressText: routeExcludeAddress.text,
    routeExcludeAddressOwned: routeExcludeAddress.owned,
    endpointIndependentNat: endpointIndependentNat.checked,
    endpointIndependentNatOwned: endpointIndependentNat.owned,
    listen: listen.text,
    listenOwned: listen.owned,
    listenPort: port.text,
    portOwned: port.owned,
    network: network.text,
    networkOwned: network.owned,
    overrideAddress: overrideAddress.text,
    overrideAddressOwned: overrideAddress.owned,
    overridePort: overridePort.text,
    overridePortOwned: overridePort.owned,
    tcpFastOpen: tcpFastOpen.checked,
    tcpFastOpenOwned: tcpFastOpen.owned,
    tcpMultiPath: tcpMultiPath.checked,
    tcpMultiPathOwned: tcpMultiPath.owned,
    udpFragment: udpFragment.checked,
    udpFragmentOwned: udpFragment.owned,
    udpTimeout: udpTimeout.text,
    udpTimeoutOwned: udpTimeout.owned,
    otherText: JSON.stringify(other, null, 2),
    otherExpanded: Object.keys(other).length > 0,
  };
}

export function createNewInboundDraft(tags) {
  return {
    ...blankInboundDraft(),
    tag: nextTag(tags, 'mixed-in'),
    type: 'mixed',
    listen: '0.0.0.0',
    listenPort: '7890',
  };
}

function materializeInbound(draft) {
  if (!draft || typeof draft !== 'object') throw new Error('没有草稿');
  const other = readOther(draft);
  const type = String(draft.type || '');
  for (const removed of REMOVED_INBOUND_FIELDS) {
    if (Object.hasOwn(other, removed)) {
      throw new Error(`入站包含 sing-box 1.14 已移除字段 ${removed}`);
    }
  }
  if (type === 'tun') {
    for (const removed of REMOVED_TUN_FIELDS) {
      if (Object.hasOwn(other, removed)) {
        throw new Error(`TUN 入站包含已移除字段 ${removed}，请使用 address`);
      }
    }
  }

  if (
    other.tls &&
    typeof other.tls === 'object' &&
    !Array.isArray(other.tls) &&
    Object.hasOwn(other.tls, 'acme')
  ) {
    throw new Error('inbound.tls 包含 sing-box 1.14 已移除字段 acme');
  }
  const family = inboundFamily(type);
  const owned = ['tag', 'type'];
  if (family === 'tun') {
    if (draft.interfaceOwned !== false) owned.push('interface_name');
    if (draft.addressOwned !== false) owned.push('address');
    if (draft.mtuOwned !== false) owned.push('mtu');
    if (draft.stackOwned !== false) owned.push('stack');
    if (draft.autoRouteOwned !== false) owned.push('auto_route');
    if (draft.strictRouteOwned !== false) owned.push('strict_route');
    if (draft.autoRedirectOwned !== false) owned.push('auto_redirect');
    if (draft.routeAddressOwned !== false) owned.push('route_address');
    if (draft.routeExcludeAddressOwned !== false) owned.push('route_exclude_address');
    if (draft.endpointIndependentNatOwned !== false) owned.push('endpoint_independent_nat');
    if (draft.udpTimeoutOwned !== false) owned.push('udp_timeout');
  } else if (family === 'listen') {
    if (draft.listenOwned !== false) owned.push('listen');
    if (draft.portOwned !== false) owned.push('listen_port');
    if (draft.networkOwned !== false) owned.push('network');
    if (draft.overrideAddressOwned !== false) owned.push('override_address');
    if (draft.overridePortOwned !== false) owned.push('override_port');
    if (draft.tcpFastOpenOwned !== false) owned.push('tcp_fast_open');
    if (draft.tcpMultiPathOwned !== false) owned.push('tcp_multi_path');
    if (draft.udpFragmentOwned !== false) owned.push('udp_fragment');
    if (draft.udpTimeoutOwned !== false) owned.push('udp_timeout');
  }
  stripKeys(other, owned);
  const obj = other;
  const tag = String(draft.tag || '').trim();
  if (tag) obj.tag = tag;
  else delete obj.tag;
  if (type) obj.type = type;
  else delete obj.type;
  if (family === 'tun') {
    if (draft.interfaceOwned !== false) writeString(obj, 'interface_name', draft.interfaceName);
    if (draft.addressOwned !== false) writeAddressList(obj, 'address', draft.addressText);
    if (draft.mtuOwned !== false) writePositiveInt(obj, 'mtu', draft.mtu, 'MTU');
    if (draft.stackOwned !== false) writeString(obj, 'stack', draft.stack);
    if (draft.autoRouteOwned !== false) writeFlag(obj, 'auto_route', draft.autoRoute);
    if (draft.strictRouteOwned !== false) writeFlag(obj, 'strict_route', draft.strictRoute);
    if (draft.autoRedirectOwned !== false) writeFlag(obj, 'auto_redirect', draft.autoRedirect);
    if (draft.routeAddressOwned !== false)
      writeAddressList(obj, 'route_address', draft.routeAddressText);
    if (draft.routeExcludeAddressOwned !== false)
      writeAddressList(obj, 'route_exclude_address', draft.routeExcludeAddressText);
    if (draft.endpointIndependentNatOwned !== false)
      writeFlag(obj, 'endpoint_independent_nat', draft.endpointIndependentNat);
    if (draft.udpTimeoutOwned !== false) writeString(obj, 'udp_timeout', draft.udpTimeout);
  } else if (family === 'listen') {
    if (draft.listenOwned !== false) writeString(obj, 'listen', draft.listen);
    if (draft.portOwned !== false) writePortField(obj, 'listen_port', draft.listenPort);
    if (draft.networkOwned !== false) writeString(obj, 'network', draft.network);
    if (draft.overrideAddressOwned !== false)
      writeString(obj, 'override_address', draft.overrideAddress);
    if (draft.overridePortOwned !== false) writePortField(obj, 'override_port', draft.overridePort);
    if (draft.tcpFastOpenOwned !== false) writeFlag(obj, 'tcp_fast_open', draft.tcpFastOpen);
    if (draft.tcpMultiPathOwned !== false) writeFlag(obj, 'tcp_multi_path', draft.tcpMultiPath);
    if (draft.udpFragmentOwned !== false) writeFlag(obj, 'udp_fragment', draft.udpFragment);
    if (draft.udpTimeoutOwned !== false) writeString(obj, 'udp_timeout', draft.udpTimeout);
  }
  return obj;
}

export function inboundDraftError(draft) {
  if (!draft) return '没有草稿';
  if (!String(draft.tag || '').trim()) return '标签不能为空';
  try {
    materializeInbound(draft);
    return '';
  } catch (err) {
    return err instanceof Error ? err.message : '草稿不合法';
  }
}

export function applyInboundDraft(draft) {
  const error = inboundDraftError(draft);
  if (error) throw new Error(error);
  return materializeInbound(draft);
}

export function selectInboundType(draft, nextType) {
  const full = materializeInbound(draft);
  const type = String(nextType || '');
  if (type) full.type = type;
  else delete full.type;
  if (isKnownInbound(type)) {
    const keep = new Set(['tag', 'type', ...inboundFamilyKeys(type)]);
    for (const key of INBOUND_KNOWN) {
      if (!keep.has(key)) delete full[key];
    }
  }
  return createInboundDraft(full);
}

function blankEndpointDraft() {
  return {
    tag: '',
    type: 'tailscale',
    authKey: '',
    authOwned: true,
    acceptRoutes: false,
    acceptOwned: true,
    stateDirectory: '',
    stateDirectoryOwned: true,
    ephemeral: false,
    ephemeralOwned: true,
    hostname: '',
    hostnameOwned: true,
    advertiseRoutesText: '',
    advertiseRoutesOwned: true,
    advertiseExitNode: false,
    advertiseExitNodeOwned: true,
    exitNode: '',
    exitNodeOwned: true,
    exitNodeAllowLanAccess: false,
    exitNodeAllowLanAccessOwned: true,
    controlUrl: '',
    controlUrlOwned: true,
    detour: '',
    detourOwned: true,
    privateKey: '',
    privateOwned: true,
    addressText: '',
    addressOwned: true,
    listenPort: '',
    portOwned: true,
    mtu: '',
    mtuOwned: true,
    wgName: '',
    wgNameOwned: true,
    wgSystem: false,
    wgSystemOwned: true,
    workers: '',
    workersOwned: true,
    peersText: '[]',
    peersOwned: true,
    udpTimeout: '',
    udpTimeoutOwned: true,
    otherText: '{}',
    otherExpanded: false,
  };
}

export function createEndpointDraft(endpoint) {
  const source = asObject(endpoint);
  const type = typeof source.type === 'string' ? source.type : '';
  const auth = takeString(source.auth_key);
  const accept = takeFlag(source.accept_routes);
  const stateDir = takeString(source.state_directory);
  const ephemeral = takeFlag(source.ephemeral);
  const hostname = takeString(source.hostname);
  const advertiseRoutes = takeAddress(source.advertise_routes);
  const advertiseExitNode = takeFlag(source.advertise_exit_node);
  const exitNode = takeString(source.exit_node);
  const exitNodeAllowLan = takeFlag(source.exit_node_allow_lan_access);
  const controlUrl = takeString(source.control_url);
  const detour = takeString(source.detour);
  const privateKey = takeString(source.private_key);
  const address = takeAddress(source.address);
  const port = takeScalar(source.listen_port);
  const mtu = takeScalar(source.mtu);
  const wgName = takeString(source.name);
  const wgSystem = takeFlag(source.system);
  const workers = takeScalar(source.workers);
  const udpTimeout = takeString(source.udp_timeout);

  const peersValid = source.peers == null || Array.isArray(source.peers);
  const peersText = peersValid
    ? JSON.stringify(Array.isArray(source.peers) ? source.peers : [], null, 2)
    : '[]';

  const family = endpointFamily(type);
  const owned = new Set(['tag', 'type']);
  if (family === 'tailscale') {
    if (auth.owned) owned.add('auth_key');
    if (accept.owned) owned.add('accept_routes');
    if (stateDir.owned) owned.add('state_directory');
    if (ephemeral.owned) owned.add('ephemeral');
    if (hostname.owned) owned.add('hostname');
    if (advertiseRoutes.owned) owned.add('advertise_routes');
    if (advertiseExitNode.owned) owned.add('advertise_exit_node');
    if (exitNode.owned) owned.add('exit_node');
    if (exitNodeAllowLan.owned) owned.add('exit_node_allow_lan_access');
    if (controlUrl.owned) owned.add('control_url');
    if (udpTimeout.owned) owned.add('udp_timeout');
    if (detour.owned) owned.add('detour');
  } else if (family === 'wireguard') {
    if (privateKey.owned) owned.add('private_key');
    if (address.owned) owned.add('address');
    if (port.owned) owned.add('listen_port');
    if (mtu.owned) owned.add('mtu');
    if (wgName.owned) owned.add('name');
    if (wgSystem.owned) owned.add('system');
    if (workers.owned) owned.add('workers');
    if (udpTimeout.owned) owned.add('udp_timeout');
    if (peersValid) owned.add('peers');
  }
  const other = otherFrom(source, owned);
  return {
    ...blankEndpointDraft(),
    tag: source.tag != null ? String(source.tag) : '',
    type,
    authKey: auth.text,
    authOwned: auth.owned,
    acceptRoutes: accept.checked,
    acceptOwned: accept.owned,
    stateDirectory: stateDir.text,
    stateDirectoryOwned: stateDir.owned,
    ephemeral: ephemeral.checked,
    ephemeralOwned: ephemeral.owned,
    hostname: hostname.text,
    hostnameOwned: hostname.owned,
    advertiseRoutesText: advertiseRoutes.text,
    advertiseRoutesOwned: advertiseRoutes.owned,
    advertiseExitNode: advertiseExitNode.checked,
    advertiseExitNodeOwned: advertiseExitNode.owned,
    exitNode: exitNode.text,
    exitNodeOwned: exitNode.owned,
    exitNodeAllowLanAccess: exitNodeAllowLan.checked,
    exitNodeAllowLanAccessOwned: exitNodeAllowLan.owned,
    controlUrl: controlUrl.text,
    controlUrlOwned: controlUrl.owned,
    detour: detour.text,
    detourOwned: detour.owned,
    privateKey: privateKey.text,
    privateOwned: privateKey.owned,
    addressText: address.text,
    addressOwned: address.owned,
    listenPort: port.text,
    portOwned: port.owned,
    mtu: mtu.text,
    mtuOwned: mtu.owned,
    wgName: wgName.text,
    wgNameOwned: wgName.owned,
    wgSystem: wgSystem.checked,
    wgSystemOwned: wgSystem.owned,
    workers: workers.text,
    workersOwned: workers.owned,
    peersText,
    peersOwned: peersValid,
    udpTimeout: udpTimeout.text,
    udpTimeoutOwned: udpTimeout.owned,
    otherText: JSON.stringify(other, null, 2),
    otherExpanded: Object.keys(other).length > 0,
  };
}

export function createNewEndpointDraft(tags) {
  return {
    ...blankEndpointDraft(),
    tag: nextTag(tags, 'ts-ep'),
    type: 'tailscale',
    acceptRoutes: true,
  };
}

function parsePeersText(rawText) {
  const trimmed = String(rawText ?? '').trim();
  if (!trimmed) return [];
  let parsed;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    throw new Error('Peers JSON 不合法');
  }
  if (
    !Array.isArray(parsed) ||
    parsed.some((p) => !p || typeof p !== 'object' || Array.isArray(p))
  ) {
    throw new Error('Peers 必须是 JSON 对象数组');
  }
  return parsed;
}

function materializeEndpoint(draft) {
  if (!draft || typeof draft !== 'object') throw new Error('没有草稿');
  const other = readOther(draft);
  const type = String(draft.type || '');
  const family = endpointFamily(type);
  const owned = ['tag', 'type'];
  if (family === 'tailscale') {
    if (draft.authOwned !== false) owned.push('auth_key');
    if (draft.acceptOwned !== false) owned.push('accept_routes');
    if (draft.stateDirectoryOwned !== false) owned.push('state_directory');
    if (draft.ephemeralOwned !== false) owned.push('ephemeral');
    if (draft.hostnameOwned !== false) owned.push('hostname');
    if (draft.advertiseRoutesOwned !== false) owned.push('advertise_routes');
    if (draft.advertiseExitNodeOwned !== false) owned.push('advertise_exit_node');
    if (draft.exitNodeOwned !== false) owned.push('exit_node');
    if (draft.exitNodeAllowLanAccessOwned !== false) owned.push('exit_node_allow_lan_access');
    if (draft.controlUrlOwned !== false) owned.push('control_url');
    if (draft.udpTimeoutOwned !== false) owned.push('udp_timeout');
    if (draft.detourOwned !== false) owned.push('detour');
  } else if (family === 'wireguard') {
    if (draft.privateOwned !== false) owned.push('private_key');
    if (draft.addressOwned !== false) owned.push('address');
    if (draft.portOwned !== false) owned.push('listen_port');
    if (draft.mtuOwned !== false) owned.push('mtu');
    if (draft.wgNameOwned !== false) owned.push('name');
    if (draft.wgSystemOwned !== false) owned.push('system');
    if (draft.workersOwned !== false) owned.push('workers');
    if (draft.udpTimeoutOwned !== false) owned.push('udp_timeout');
    if (draft.peersOwned !== false) owned.push('peers');
  }
  stripKeys(other, owned);
  const obj = other;
  const tag = String(draft.tag || '').trim();
  if (tag) obj.tag = tag;
  else delete obj.tag;
  if (type) obj.type = type;
  else delete obj.type;
  if (family === 'tailscale') {
    if (draft.authOwned !== false) writeString(obj, 'auth_key', draft.authKey);
    if (draft.acceptOwned !== false) writeFlag(obj, 'accept_routes', draft.acceptRoutes);
    if (draft.stateDirectoryOwned !== false)
      writeString(obj, 'state_directory', draft.stateDirectory);
    if (draft.ephemeralOwned !== false) writeFlag(obj, 'ephemeral', draft.ephemeral);
    if (draft.hostnameOwned !== false) writeString(obj, 'hostname', draft.hostname);
    if (draft.advertiseRoutesOwned !== false)
      writeAddressList(obj, 'advertise_routes', draft.advertiseRoutesText);
    if (draft.advertiseExitNodeOwned !== false)
      writeFlag(obj, 'advertise_exit_node', draft.advertiseExitNode);
    if (draft.exitNodeOwned !== false) writeString(obj, 'exit_node', draft.exitNode);
    if (draft.exitNodeAllowLanAccessOwned !== false)
      writeFlag(obj, 'exit_node_allow_lan_access', draft.exitNodeAllowLanAccess);
    if (draft.controlUrlOwned !== false) writeString(obj, 'control_url', draft.controlUrl);
    if (draft.udpTimeoutOwned !== false) writeString(obj, 'udp_timeout', draft.udpTimeout);
    if (draft.detourOwned !== false) writeString(obj, 'detour', draft.detour);
  } else if (family === 'wireguard') {
    if (draft.privateOwned !== false) writeString(obj, 'private_key', draft.privateKey);
    if (draft.addressOwned !== false) writeAddressList(obj, 'address', draft.addressText);
    if (draft.portOwned !== false) writePortField(obj, 'listen_port', draft.listenPort);
    if (draft.mtuOwned !== false) writePositiveInt(obj, 'mtu', draft.mtu, 'MTU');
    if (draft.wgNameOwned !== false) writeString(obj, 'name', draft.wgName);
    if (draft.wgSystemOwned !== false) writeFlag(obj, 'system', draft.wgSystem);
    if (draft.workersOwned !== false) writePositiveInt(obj, 'workers', draft.workers, 'Workers');
    if (draft.udpTimeoutOwned !== false) writeString(obj, 'udp_timeout', draft.udpTimeout);
    if (draft.peersOwned !== false) {
      const peers = parsePeersText(draft.peersText);
      if (peers.length > 0) obj.peers = peers;
      else delete obj.peers;
    }
  }
  return obj;
}

export function endpointDraftError(draft) {
  if (!draft) return '没有草稿';
  if (!String(draft.tag || '').trim()) return '标签不能为空';
  try {
    materializeEndpoint(draft);
    return '';
  } catch (err) {
    return err instanceof Error ? err.message : '草稿不合法';
  }
}

export function applyEndpointDraft(draft) {
  const error = endpointDraftError(draft);
  if (error) throw new Error(error);
  return materializeEndpoint(draft);
}

export function selectEndpointType(draft, nextType) {
  const full = materializeEndpoint(draft);
  const type = String(nextType || '');
  if (type) full.type = type;
  else delete full.type;
  if (isKnownEndpoint(type)) {
    const keep = new Set(['tag', 'type', ...endpointFamilyKeys(type)]);
    for (const key of ENDPOINT_KNOWN) {
      if (!keep.has(key)) delete full[key];
    }
  }
  return createEndpointDraft(full);
}
