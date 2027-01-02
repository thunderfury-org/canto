// Pure draft conversion, validation, dirty detection, and change classification
// for managed gateway configuration (work_dir/gateway.json).

export const MIN_ADMIN_PASSWORD_LEN = 8;
export const MAX_STARTUP_DELAY_SECS = 3600;

const DEFAULT_FWMARK = 0x67891;
const DEFAULT_ROUTING_MARK = 0x67890;

export function createDefaultGatewayDraft() {
  return {
    enabled: false,
    startupDelaySecs: 0,
    clashApiUiUrl: '',
    singbox: {
      binary: 'sing-box',
      source: '',
      configPath: './run/config.json',
      refreshIntervalSecs: 86400,
      hostsEnabled: true,
      hostsPathsText: '/etc/hosts',
      clashApiListen: '',
      update: {
        version: '1.14',
        autoDownload: false,
        keepBackup: false,
        target: '',
        downloadMirrorsText: '',
        apiBaseUrl: '',
      },
    },
    network: {
      enabled: false,
      ipv6: 'passthrough',
      bypassCn: true,
      tproxyPort: 7893,
      dnsPort: 1053,
      mixedPort: 7890,
      fwmark: formatHexMark(DEFAULT_FWMARK),
      routingMark: formatHexMark(DEFAULT_ROUTING_MARK),
      lanCidrsText: '',
      lanIpv6CidrsText: '',
      dockerCidrsText: '',
      dockerIpv6CidrsText: '',
      bypassMarksText: '',
      dnsBypassGidsText: '',
      cnIpUrlsText: '',
      cnIpv6UrlsText: '',
      cnIpRefreshIntervalSecs: 604800,
      rulePriority: 1000,
      lan: true,
      local: true,
      docker: false,
      tcp: true,
      udp: false,
      portsMode: 'common',
      customPortsText: '80, 443',
    },
  };
}

export function formatHexMark(value) {
  const num = Number(value);
  if (!Number.isInteger(num) || num < 0) return String(value ?? '');
  return `0x${num.toString(16)}`;
}

export function parseMarkU32(raw) {
  const text = String(raw ?? '').trim();
  if (!text) return null;
  if (/^0x[0-9a-f]+$/i.test(text)) {
    const num = Number.parseInt(text.slice(2), 16);
    return Number.isInteger(num) && num >= 0 && num <= 0xffffffff ? num : null;
  }
  if (/^\d+$/.test(text)) {
    const num = Number(text);
    return Number.isInteger(num) && num >= 0 && num <= 0xffffffff ? num : null;
  }
  return null;
}

export function parseListenPort(addr) {
  const trimmed = String(addr ?? '').trim();
  if (!trimmed) return null;
  let portStr = '';
  if (trimmed.startsWith('[')) {
    const idx = trimmed.indexOf(']:');
    if (idx === -1) return null;
    const host = trimmed.slice(1, idx);
    if (!host) return null;
    portStr = trimmed.slice(idx + 2);
  } else if (trimmed.startsWith(':')) {
    portStr = trimmed.slice(1);
  } else {
    const idx = trimmed.lastIndexOf(':');
    if (idx <= 0) return null;
    const host = trimmed.slice(0, idx);
    if (host.includes(':') || /\s/.test(host)) return null;
    portStr = trimmed.slice(idx + 1);
  }
  if (!/^\d+$/.test(portStr)) return null;
  const port = Number(portStr);
  return Number.isInteger(port) && port >= 1 && port <= 65535 ? port : null;
}

function splitLines(text) {
  return String(text ?? '')
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

function splitTokens(text) {
  return String(text ?? '')
    .split(/[\s,;]+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

function trimOptional(value) {
  const trimmed = String(value ?? '').trim();
  return trimmed ? trimmed : undefined;
}

function parsePortList(text) {
  const tokens = splitTokens(text);
  if (tokens.length === 0) return { ports: [], error: '自定义端口列表不能为空' };
  const ports = [];
  for (const token of tokens) {
    if (!/^\d+$/.test(token)) {
      return { ports: [], error: `无效端口号: ${token}` };
    }
    const port = Number(token);
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
      return { ports: [], error: `端口号必须在 1–65535 之间: ${token}` };
    }
    if (!ports.includes(port)) ports.push(port);
  }
  ports.sort((a, b) => a - b);
  return { ports, error: '' };
}

function parseGidList(text) {
  const tokens = splitTokens(text);
  const gids = [];
  for (const token of tokens) {
    if (!/^\d+$/.test(token)) {
      return { gids: [], error: `无效 GID: ${token}` };
    }
    const gid = Number(token);
    if (!Number.isInteger(gid) || gid < 0 || gid > 0xffffffff) {
      return { gids: [], error: `GID 必须为非负整数: ${token}` };
    }
    if (!gids.includes(gid)) gids.push(gid);
  }
  return { gids, error: '' };
}

export function configToDraft(apiConfig) {
  const base = createDefaultGatewayDraft();
  if (!apiConfig || typeof apiConfig !== 'object') return base;
  const sb = apiConfig.singbox || {};
  const upd = sb.update || {};
  const net = apiConfig.network || {};

  let portsMode = 'common';
  let customPortsText = '80, 443';
  if (net.ports === 'all') {
    portsMode = 'all';
  } else if (Array.isArray(net.ports)) {
    portsMode = 'custom';
    customPortsText = net.ports.join(', ');
  }

  return {
    enabled: Boolean(apiConfig.enabled),
    startupDelaySecs: Number(apiConfig.startupDelaySecs ?? base.startupDelaySecs),
    clashApiUiUrl: String(apiConfig.clashApiUiUrl ?? ''),
    singbox: {
      binary: String(sb.binary ?? base.singbox.binary),
      source: String(sb.source ?? ''),
      configPath: String(sb.configPath ?? base.singbox.configPath),
      refreshIntervalSecs: Number(sb.refreshIntervalSecs ?? base.singbox.refreshIntervalSecs),
      hostsEnabled: sb.hostsEnabled ?? base.singbox.hostsEnabled,
      hostsPathsText: Array.isArray(sb.hostsPaths)
        ? sb.hostsPaths.join('\n')
        : base.singbox.hostsPathsText,
      clashApiListen: String(sb.clashApiListen ?? ''),
      update: {
        version: String(upd.version ?? base.singbox.update.version),
        autoDownload: Boolean(upd.autoDownload),
        keepBackup: Boolean(upd.keepBackup),
        target: String(upd.target ?? ''),
        downloadMirrorsText: Array.isArray(upd.downloadMirrors)
          ? upd.downloadMirrors.join('\n')
          : '',
        apiBaseUrl: String(upd.apiBaseUrl ?? ''),
      },
    },
    network: {
      enabled: Boolean(net.enabled),
      ipv6:
        net.ipv6 === 'tproxy' || net.ipv6 === 'block' || net.ipv6 === 'passthrough'
          ? net.ipv6
          : base.network.ipv6,
      bypassCn: net.bypassCn ?? base.network.bypassCn,
      tproxyPort: Number(net.tproxyPort ?? base.network.tproxyPort),
      dnsPort: Number(net.dnsPort ?? base.network.dnsPort),
      mixedPort: Number(net.mixedPort ?? base.network.mixedPort),
      fwmark: net.fwmark !== undefined ? formatHexMark(net.fwmark) : formatHexMark(DEFAULT_FWMARK),
      routingMark:
        net.routingMark !== undefined
          ? formatHexMark(net.routingMark)
          : formatHexMark(DEFAULT_ROUTING_MARK),
      lanCidrsText: Array.isArray(net.lanCidrs) ? net.lanCidrs.join('\n') : '',
      lanIpv6CidrsText: Array.isArray(net.lanIpv6Cidrs) ? net.lanIpv6Cidrs.join('\n') : '',
      dockerCidrsText: Array.isArray(net.dockerCidrs) ? net.dockerCidrs.join('\n') : '',
      dockerIpv6CidrsText: Array.isArray(net.dockerIpv6Cidrs) ? net.dockerIpv6Cidrs.join('\n') : '',
      bypassMarksText: Array.isArray(net.bypassMarks) ? net.bypassMarks.join('\n') : '',
      dnsBypassGidsText: Array.isArray(net.dnsBypassGids) ? net.dnsBypassGids.join(', ') : '',
      cnIpUrlsText: Array.isArray(net.cnIpUrls) ? net.cnIpUrls.join('\n') : '',
      cnIpv6UrlsText: Array.isArray(net.cnIpv6Urls) ? net.cnIpv6Urls.join('\n') : '',
      cnIpRefreshIntervalSecs: Number(
        net.cnIpRefreshIntervalSecs ?? base.network.cnIpRefreshIntervalSecs,
      ),
      rulePriority: Number(net.rulePriority ?? base.network.rulePriority),
      lan: net.lan ?? base.network.lan,
      local: net.local ?? base.network.local,
      docker: net.docker ?? base.network.docker,
      tcp: net.tcp ?? base.network.tcp,
      udp: net.udp ?? base.network.udp,
      portsMode,
      customPortsText,
    },
  };
}

export function draftToApiConfig(draft) {
  const sb = draft?.singbox || {};
  const upd = sb.update || {};
  const net = draft?.network || {};

  /** @type {'common' | 'all' | number[]} */
  let ports = 'common';
  if (net.portsMode === 'all') {
    ports = 'all';
  } else if (net.portsMode === 'custom') {
    ports = parsePortList(net.customPortsText).ports;
  }

  const fwmark = parseMarkU32(net.fwmark) ?? DEFAULT_FWMARK;
  const routingMark = parseMarkU32(net.routingMark) ?? DEFAULT_ROUTING_MARK;
  const gids = parseGidList(net.dnsBypassGidsText).gids;

  const update = {
    version: String(upd.version ?? '1.14').trim() || '1.14',
    autoDownload: Boolean(upd.autoDownload),
    keepBackup: Boolean(upd.keepBackup),
    downloadMirrors: splitLines(upd.downloadMirrorsText),
  };
  const target = trimOptional(upd.target);
  if (target !== undefined) update.target = target;
  const apiBaseUrl = trimOptional(upd.apiBaseUrl);
  if (apiBaseUrl !== undefined) update.apiBaseUrl = apiBaseUrl;

  const singbox = {
    binary: String(sb.binary ?? '').trim(),
    source: String(sb.source ?? '').trim(),
    configPath: String(sb.configPath ?? '').trim(),
    refreshIntervalSecs: Math.max(0, Number(sb.refreshIntervalSecs) || 0),
    hostsEnabled: Boolean(sb.hostsEnabled),
    hostsPaths: splitLines(sb.hostsPathsText),
    update,
  };
  const clashApiListen = trimOptional(sb.clashApiListen);
  if (clashApiListen !== undefined) singbox.clashApiListen = clashApiListen;

  const network = {
    enabled: Boolean(net.enabled),
    ipv6:
      net.ipv6 === 'tproxy' || net.ipv6 === 'block' || net.ipv6 === 'passthrough'
        ? net.ipv6
        : 'passthrough',
    bypassCn: Boolean(net.bypassCn),
    tproxyPort: Number(net.tproxyPort),
    dnsPort: Number(net.dnsPort),
    mixedPort: Number(net.mixedPort),
    fwmark,
    routingMark,
    lanCidrs: splitLines(net.lanCidrsText),
    lanIpv6Cidrs: splitLines(net.lanIpv6CidrsText),
    dockerCidrs: splitLines(net.dockerCidrsText),
    dockerIpv6Cidrs: splitLines(net.dockerIpv6CidrsText),
    bypassMarks: splitLines(net.bypassMarksText),
    dnsBypassGids: gids,
    cnIpUrls: splitLines(net.cnIpUrlsText),
    cnIpv6Urls: splitLines(net.cnIpv6UrlsText),
    cnIpRefreshIntervalSecs: Math.max(0, Number(net.cnIpRefreshIntervalSecs) || 0),
    rulePriority: Number(net.rulePriority),
    lan: Boolean(net.lan),
    local: Boolean(net.local),
    docker: Boolean(net.docker),
    tcp: Boolean(net.tcp),
    udp: Boolean(net.udp),
    ports,
  };

  const out = {
    enabled: Boolean(draft?.enabled),
    startupDelaySecs: Math.max(0, Number(draft?.startupDelaySecs) || 0),
    singbox,
    network,
  };
  const clashApiUiUrl = trimOptional(draft?.clashApiUiUrl);
  if (clashApiUiUrl !== undefined) out.clashApiUiUrl = clashApiUiUrl;
  return out;
}

export function isGatewayDraftDirty(draft, saved) {
  if (!draft || !saved) return false;
  const dNet = draft.network || {};
  const sNet = saved.network || {};
  if (
    (Boolean(validateStartupDelaySecs(draft.startupDelaySecs)) &&
      String(draft.startupDelaySecs ?? '').trim() !==
        String(saved.startupDelaySecs ?? '').trim()) ||
    (parseMarkU32(dNet.fwmark) === null &&
      String(dNet.fwmark ?? '').trim() !== String(sNet.fwmark ?? '').trim()) ||
    (parseMarkU32(dNet.routingMark) === null &&
      String(dNet.routingMark ?? '').trim() !== String(sNet.routingMark ?? '').trim()) ||
    (dNet.portsMode === 'custom' &&
      Boolean(parsePortList(dNet.customPortsText).error) &&
      String(dNet.customPortsText ?? '').trim() !== String(sNet.customPortsText ?? '').trim()) ||
    (Boolean(parseGidList(dNet.dnsBypassGidsText).error) &&
      String(dNet.dnsBypassGidsText ?? '').trim() !== String(sNet.dnsBypassGidsText ?? '').trim())
  ) {
    return true;
  }
  return JSON.stringify(draftToApiConfig(draft)) !== JSON.stringify(draftToApiConfig(saved));
}

function isIpv4Cidr(value) {
  const parts = value.split('/');
  if (parts.length !== 2) return false;
  const [ip, prefixStr] = parts;
  if (!/^\d+$/.test(prefixStr)) return false;
  const prefix = Number(prefixStr);
  if (prefix < 0 || prefix > 32) return false;
  const octets = ip.split('.');
  if (octets.length !== 4) return false;
  return octets.every((octet) => {
    if (!/^\d+$/.test(octet)) return false;
    if (octet.length > 1 && octet.startsWith('0')) return false;
    const n = Number(octet);
    return n >= 0 && n <= 255;
  });
}

function isValidIpv6Address(ip) {
  if (!ip || ip.includes(':::')) return false;
  const halves = ip.split('::');
  if (halves.length > 2) return false;
  const expand = (segment) => (segment ? segment.split(':') : []);
  const left = expand(halves[0]);
  const right = halves.length === 2 ? expand(halves[1]) : [];
  const all = [...left, ...right];
  if (!all.every((part) => /^[0-9a-f]{1,4}$/i.test(part))) return false;
  if (halves.length === 2) return all.length < 8;
  return all.length === 8;
}

function isIpv6Cidr(value) {
  const parts = value.split('/');
  if (parts.length !== 2) return false;
  const [ip, prefixStr] = parts;
  if (!/^\d+$/.test(prefixStr)) return false;
  const prefix = Number(prefixStr);
  return prefix >= 0 && prefix <= 128 && isValidIpv6Address(ip);
}

function validateHttpUrl(raw, { allowQuery = true } = {}) {
  if (/\s/.test(raw)) return 'URL 不能包含空白字符';
  try {
    const parsed = new URL(raw);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      return '仅支持 http:// 或 https:// 地址';
    }
    if (!parsed.hostname) return 'URL 缺少主机名';
    if (!allowQuery && (parsed.search || parsed.hash)) {
      return '不能包含查询参数或 # 片段';
    }
    return '';
  } catch {
    return 'URL 格式不正确';
  }
}

function validateMarkMatchEntry(raw) {
  const parts = raw.split('/');
  if (parts.length > 2) return `无效 mark 格式: ${raw}`;
  const value = parseMarkU32(parts[0]);
  if (value === null) return `无效 mark 值: ${raw}`;
  if (parts.length === 2) {
    const mask = parseMarkU32(parts[1]);
    if (mask === null || mask === 0) return `无效 mark 掩码: ${raw}`;
    if ((value & ~mask) !== 0) return `mark 值超出掩码位范围: ${raw}`;
  }
  return '';
}

function validatePort(value, label) {
  const num = Number(value);
  if (!Number.isInteger(num) || num < 1 || num > 65535) {
    return `${label}必须在 1–65535 之间`;
  }
  return '';
}

function validateNonNegativeInt(value, label) {
  if (value === '' || value === null || value === undefined) {
    return `${label}需为非负整数`;
  }
  const num = Number(value);
  if (!Number.isInteger(num) || num < 0) {
    return `${label}需为非负整数`;
  }
  return '';
}

export function validateStartupDelaySecs(value) {
  if (value === '' || value === null || value === undefined || String(value).trim() === '') {
    return `冷启动延迟需为 0–${MAX_STARTUP_DELAY_SECS} 之间的整数`;
  }
  const num = Number(value);
  if (!Number.isInteger(num) || num < 0 || num > MAX_STARTUP_DELAY_SECS) {
    return `冷启动延迟需为 0–${MAX_STARTUP_DELAY_SECS} 之间的整数`;
  }
  return '';
}

export function validateGatewayDraft(draft, { requireSource = false } = {}) {
  /** @type {Record<string, string>} */
  const errors = {};
  const sb = draft?.singbox || {};
  const upd = sb.update || {};
  const net = draft?.network || {};

  const delayErr = validateStartupDelaySecs(draft?.startupDelaySecs);
  if (delayErr) errors.startupDelaySecs = delayErr;

  if (!String(sb.binary ?? '').trim()) errors.binary = '请填写 sing-box 二进制路径';
  if (!String(sb.configPath ?? '').trim()) errors.configPath = '请填写运行时配置输出路径';
  if (requireSource && !String(sb.source ?? '').trim()) {
    errors.source = '请填写源地址（本地路径或 HTTP(S) URL）';
  }

  const srcRefreshErr = validateNonNegativeInt(sb.refreshIntervalSecs, '源配置刷新周期');
  if (srcRefreshErr) errors.refreshIntervalSecs = srcRefreshErr;
  const cnRefreshErr = validateNonNegativeInt(net.cnIpRefreshIntervalSecs, '大陆 IP 刷新周期');
  if (cnRefreshErr) errors.cnIpRefreshIntervalSecs = cnRefreshErr;

  const clashListen = String(sb.clashApiListen ?? '').trim();
  if (clashListen && parseListenPort(clashListen) === null) {
    errors.clashApiListen = 'clash_api 监听地址无效（示例：0.0.0.0:9090 或 [::]:9090）';
  }

  const uiUrl = String(draft?.clashApiUiUrl ?? '').trim();
  if (uiUrl) {
    const err = validateHttpUrl(uiUrl, { allowQuery: true });
    if (err) errors.clashApiUiUrl = `外部面板地址无效：${err}`;
  }

  const apiBase = String(upd.apiBaseUrl ?? '').trim();
  if (apiBase) {
    const err = validateHttpUrl(apiBase, { allowQuery: false });
    if (err) errors.apiBaseUrl = `API 基础地址无效：${err}`;
  }

  for (const mirror of splitLines(upd.downloadMirrorsText)) {
    const err = validateHttpUrl(mirror, { allowQuery: false });
    if (err) {
      errors.downloadMirrors = `下载镜像无效（${mirror}）：${err}`;
      break;
    }
  }

  const mixedErr = validatePort(net.mixedPort, 'mixed 端口');
  if (mixedErr) errors.mixedPort = mixedErr;
  const tproxyErr = validatePort(net.tproxyPort, 'tproxy 端口');
  if (tproxyErr) errors.tproxyPort = tproxyErr;
  const dnsErr = validatePort(net.dnsPort, 'DNS 端口');
  if (dnsErr) errors.dnsPort = dnsErr;

  const priority = Number(net.rulePriority);
  if (!Number.isInteger(priority) || priority < 2 || priority > 32765) {
    errors.rulePriority = '策略路由优先级必须在 2–32765 之间';
  }

  const fwmark = parseMarkU32(net.fwmark);
  const routingMark = parseMarkU32(net.routingMark);
  if (fwmark === null) errors.fwmark = 'fwmark 需为非负整数或 0x 十六进制值';
  if (routingMark === null) errors.routingMark = 'routing_mark 需为非负整数或 0x 十六进制值';
  if (fwmark !== null && routingMark !== null && fwmark === routingMark) {
    errors.fwmark = 'fwmark 与 routing_mark 不能相同';
  }

  if (!net.lan && !net.local && !net.docker) {
    errors.captureScope = '至少启用 LAN、本机或 Docker 之一';
  }
  if (!net.tcp && !net.udp) {
    errors.captureProtocol = '至少启用 TCP 或 UDP 之一';
  }
  if (net.portsMode === 'custom') {
    const parsed = parsePortList(net.customPortsText);
    if (parsed.error) errors.customPorts = parsed.error;
  }

  if (
    net.ipv6 !== undefined &&
    net.ipv6 !== 'passthrough' &&
    net.ipv6 !== 'tproxy' &&
    net.ipv6 !== 'block'
  ) {
    errors.ipv6 = 'IPv6 策略必须为 passthrough、tproxy 或 block';
  }

  for (const cidr of splitLines(net.lanCidrsText)) {
    if (!isIpv4Cidr(cidr)) {
      errors.lanCidrs = `无效 IPv4 CIDR: ${cidr}`;
      break;
    }
  }
  for (const cidr of splitLines(net.lanIpv6CidrsText)) {
    if (!isIpv6Cidr(cidr)) {
      errors.lanIpv6Cidrs = `无效 IPv6 CIDR: ${cidr}`;
      break;
    }
  }
  for (const cidr of splitLines(net.dockerCidrsText)) {
    if (!isIpv4Cidr(cidr)) {
      errors.dockerCidrs = `无效 Docker IPv4 CIDR: ${cidr}`;
      break;
    }
  }
  for (const cidr of splitLines(net.dockerIpv6CidrsText)) {
    if (!isIpv6Cidr(cidr)) {
      errors.dockerIpv6Cidrs = `无效 Docker IPv6 CIDR: ${cidr}`;
      break;
    }
  }
  for (const mark of splitLines(net.bypassMarksText)) {
    const err = validateMarkMatchEntry(mark);
    if (err) {
      errors.bypassMarks = err;
      break;
    }
  }
  const gidRes = parseGidList(net.dnsBypassGidsText);
  if (gidRes.error) errors.dnsBypassGids = gidRes.error;

  for (const url of splitLines(net.cnIpUrlsText)) {
    const err = validateHttpUrl(url, { allowQuery: true });
    if (err) {
      errors.cnIpUrls = `大陆 IP 列表 URL 无效（${url}）：${err}`;
      break;
    }
  }
  for (const url of splitLines(net.cnIpv6UrlsText)) {
    const err = validateHttpUrl(url, { allowQuery: true });
    if (err) {
      errors.cnIpv6Urls = `大陆 IPv6 列表 URL 无效（${url}）：${err}`;
      break;
    }
  }

  return errors;
}

export function classifyGatewayConfigChange(saved, draft) {
  if (!saved || !draft) {
    return {
      requiresConfirm: false,
      affectsNetwork: false,
      affectsSourceOrRuntime: false,
      summaryItems: [],
    };
  }
  const prev = draftToApiConfig(saved);
  const next = draftToApiConfig(draft);
  const summaryItems = [];
  let affectsSourceOrRuntime = false;
  let affectsNetwork = false;

  const pushRuntime = (condition, label) => {
    if (condition) {
      affectsSourceOrRuntime = true;
      summaryItems.push(label);
    }
  };
  const pushNetwork = (condition, label) => {
    if (condition) {
      affectsNetwork = true;
      summaryItems.push(label);
    }
  };

  pushRuntime(
    prev.singbox.source !== next.singbox.source,
    '源地址变更（将拉取预检并重启 sing-box）',
  );
  pushRuntime(
    prev.singbox.binary !== next.singbox.binary,
    'sing-box 二进制路径变更（将重启 sing-box）',
  );
  pushRuntime(
    prev.singbox.configPath !== next.singbox.configPath,
    '运行时配置输出路径变更（将重启 sing-box）',
  );
  pushRuntime(
    prev.singbox.hostsEnabled !== next.singbox.hostsEnabled ||
      JSON.stringify(prev.singbox.hostsPaths) !== JSON.stringify(next.singbox.hostsPaths),
    'hosts 覆盖参数变更（将重启 sing-box）',
  );
  pushRuntime(
    prev.singbox.clashApiListen !== next.singbox.clashApiListen,
    'clash_api 监听地址变更（将更新端口保护并重启 sing-box）',
  );
  pushRuntime(
    prev.network.mixedPort !== next.network.mixedPort ||
      prev.network.tproxyPort !== next.network.tproxyPort ||
      prev.network.dnsPort !== next.network.dnsPort,
    '监听端口变更（将更新 nftables 并重启 sing-box）',
  );
  pushRuntime(
    prev.network.routingMark !== next.network.routingMark,
    'routing_mark 变更（将重启 sing-box）',
  );

  pushNetwork(
    prev.network.enabled !== next.network.enabled,
    next.network.enabled
      ? '启用透明代理流量捕获（将下发 nftables 与策略路由）'
      : '关闭透明代理流量捕获（将撤销 nftables 与策略路由）',
  );
  pushNetwork(
    prev.network.lan !== next.network.lan ||
      prev.network.local !== next.network.local ||
      prev.network.docker !== next.network.docker,
    '劫持范围变更（将原子更新 nftables）',
  );
  pushNetwork(
    prev.network.tcp !== next.network.tcp || prev.network.udp !== next.network.udp,
    'TCP / UDP 劫持协议变更（将原子更新 nftables）',
  );
  pushNetwork(
    JSON.stringify(prev.network.ports) !== JSON.stringify(next.network.ports),
    '劫持端口范围变更（将原子更新 nftables）',
  );
  pushNetwork(
    prev.network.ipv6 !== next.network.ipv6,
    'IPv6 策略变更（将原子更新 nftables 与 IPv6 策略路由）',
  );
  pushNetwork(
    prev.network.bypassCn !== next.network.bypassCn ||
      JSON.stringify(prev.network.cnIpUrls) !== JSON.stringify(next.network.cnIpUrls) ||
      JSON.stringify(prev.network.cnIpv6Urls) !== JSON.stringify(next.network.cnIpv6Urls),
    '大陆 IP 绕过参数变更（将原子更新 nftables）',
  );
  pushNetwork(
    JSON.stringify(prev.network.lanCidrs) !== JSON.stringify(next.network.lanCidrs) ||
      JSON.stringify(prev.network.lanIpv6Cidrs) !== JSON.stringify(next.network.lanIpv6Cidrs) ||
      JSON.stringify(prev.network.dockerCidrs) !== JSON.stringify(next.network.dockerCidrs) ||
      JSON.stringify(prev.network.dockerIpv6Cidrs) !==
        JSON.stringify(next.network.dockerIpv6Cidrs) ||
      JSON.stringify(prev.network.bypassMarks) !== JSON.stringify(next.network.bypassMarks) ||
      JSON.stringify(prev.network.dnsBypassGids) !== JSON.stringify(next.network.dnsBypassGids),
    '网络 CIDR / 绕过规则变更（将原子更新 nftables）',
  );
  pushNetwork(
    prev.network.rulePriority !== next.network.rulePriority ||
      prev.network.fwmark !== next.network.fwmark,
    'fwmark / 策略路由优先级变更（将原子更新策略路由与 nftables）',
  );

  return {
    requiresConfirm: affectsSourceOrRuntime || affectsNetwork,
    affectsNetwork,
    affectsSourceOrRuntime,
    summaryItems,
  };
}

export function buildGatewayConfigConfirmOptions(impact) {
  return {
    title: impact.affectsSourceOrRuntime ? '确认保存并应用（将重启 sing-box）' : '确认更新网络规则',
    message: impact.affectsSourceOrRuntime
      ? '保存后将先预检并切换配置，随后重启 sing-box 子进程。健康观察失败会自动回滚。'
      : '保存后将原子更新策略路由与 table inet canto，不会重启 sing-box。',
    tone: impact.affectsSourceOrRuntime ? 'danger' : 'warning',
    confirmText: '保存并应用',
    cancelText: '取消',
    impacts: {
      title: '即将生效的变更',
      items: impact.summaryItems,
    },
  };
}

export const ADVANCED_GATEWAY_FIELD_IDS = {
  startupDelaySecs: 'gw-startup-delay-secs',
  mixedPort: 'gw-mixed-port',
  tproxyPort: 'gw-tproxy-port',
  dnsPort: 'gw-dns-port',
  lanCidrs: 'gw-lan-cidrs',
  lanIpv6Cidrs: 'gw-lan-ipv6-cidrs',
  dockerCidrs: 'gw-docker-cidrs',
  dockerIpv6Cidrs: 'gw-docker-ipv6-cidrs',
  fwmark: 'gw-fwmark',
  routingMark: 'gw-routing-mark',
  rulePriority: 'gw-rule-priority',
  bypassMarks: 'gw-bypass-marks',
  dnsBypassGids: 'gw-dns-gids',
  binary: 'gw-binary',
  configPath: 'gw-config-path',
};

export function validatePasswordPair(password, confirmPassword) {
  const pwd = String(password ?? '').trim();
  const confirmPwd = String(confirmPassword ?? '').trim();
  if (pwd.length < MIN_ADMIN_PASSWORD_LEN) {
    return `密码长度至少为 ${MIN_ADMIN_PASSWORD_LEN} 位`;
  }
  if (pwd !== confirmPwd) {
    return '两次输入的密码不一致';
  }
  return '';
}

export function isSingBoxVersionSupported(version) {
  const text = String(version ?? '')
    .trim()
    .replace(/^v/i, '');
  const match = text.match(/^(\d+)\.(\d+)(?:\.(\d+))?/);
  if (!match) return false;
  const major = Number(match[1]);
  const minor = Number(match[2]);
  return major > 1 || (major === 1 && minor >= 14);
}

export { resolveStudioSubscriptionUrl } from './profileShare.js';

export function normalizeDiagnosticWarnings(warnings) {
  if (!Array.isArray(warnings)) return [];
  const result = [];
  for (const item of warnings) {
    if (typeof item === 'string') {
      const message = item.trim();
      if (message) result.push({ message, fixCommand: '' });
      continue;
    }
    if (item && typeof item === 'object') {
      const message = String(item.message ?? '').trim();
      if (!message) continue;
      const fixCommand = String(item.fixCommand ?? '').trim();
      result.push({ message, fixCommand });
    }
  }
  return result;
}
