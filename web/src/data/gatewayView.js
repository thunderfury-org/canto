import { formatDateTime } from './listUtils.js';

const LIFECYCLE_BADGES = {
  running: {
    state: 'running',
    label: '运行中',
    tone: 'emerald',
    badgeClass: 'bg-emerald-50 text-emerald-700 border-emerald-200',
    dotClass: 'bg-emerald-500',
  },
  stopped: {
    state: 'stopped',
    label: '已停止',
    tone: 'slate',
    badgeClass: 'bg-slate-100 text-slate-700 border-slate-200',
    dotClass: 'bg-slate-400',
  },
  error: {
    state: 'error',
    label: '异常',
    tone: 'rose',
    badgeClass: 'bg-rose-50 text-rose-700 border-rose-200',
    dotClass: 'bg-rose-500',
  },
  uninitialized: {
    state: 'uninitialized',
    label: '待初始化',
    tone: 'amber',
    badgeClass: 'bg-amber-50 text-amber-800 border-amber-200',
    dotClass: 'bg-amber-500',
  },
};

export function getLifecycleBadge(state) {
  return LIFECYCLE_BADGES[state] || LIFECYCLE_BADGES.uninitialized;
}

export function formatDurationCompact(secs) {
  if (secs == null) return '--';
  const total = Number(secs);
  if (!Number.isFinite(total) || total < 0) return '--';
  const days = Math.floor(total / 86400);
  const hours = Math.floor((total % 86400) / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = Math.floor(total % 60);
  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  if (minutes > 0) return `${minutes}m ${seconds}s`;
  return `${seconds}s`;
}

export function formatGatewayUptime(startedAt, nowMs = Date.now()) {
  if (!startedAt) return '--';
  const then = Date.parse(startedAt);
  if (Number.isNaN(then)) return '--';
  return formatDurationCompact(Math.max(0, Math.floor((nowMs - then) / 1000)));
}

export function formatGatewayTimestamp(value) {
  if (!value) return '暂无';
  return formatDateTime(value);
}

export function formatIntervalCompact(secs) {
  const value = Number(secs);
  if (!Number.isFinite(value) || value <= 0) return '';
  if (value % 3600 === 0) return `${value / 3600}h`;
  if (value % 60 === 0) return `${value / 60}m`;
  return `${value}s`;
}

export function formatScheduleMode(mode, intervalSecs = 0) {
  if (mode === 'periodic') {
    const interval = formatIntervalCompact(intervalSecs);
    return interval ? `周期刷新（${interval}）` : '周期刷新';
  }
  if (mode === 'backoff_retry') return '退避重试';
  if (mode === 'disabled') return '已禁用';
  return mode || '未知';
}

const REFRESH_OUTCOMES = {
  applied: { label: '已应用', tone: 'emerald', className: 'text-emerald-700' },
  not_modified: { label: '未变更 (304)', tone: 'slate', className: 'text-slate-600' },
  unchanged: { label: '内容未变', tone: 'slate', className: 'text-slate-600' },
  up_to_date: { label: '已是最新', tone: 'emerald', className: 'text-emerald-700' },
  rolled_back: { label: '已回滚', tone: 'amber', className: 'text-amber-800' },
  failed: { label: '失败', tone: 'rose', className: 'text-rose-700' },
};

export function formatRefreshOutcome(outcome) {
  if (!outcome) return { label: '暂无', tone: 'slate', className: 'text-slate-500' };
  return (
    REFRESH_OUTCOMES[outcome] || {
      label: String(outcome),
      tone: 'slate',
      className: 'text-slate-600',
    }
  );
}

const REFRESH_TRIGGERS = {
  periodic: '定时',
  manual: '手动',
  sighup: 'SIGHUP',
  netlink: 'Netlink',
};

export function formatRefreshTrigger(trigger) {
  if (!trigger) return '暂无';
  return REFRESH_TRIGGERS[trigger] || String(trigger);
}

const STARTUP_SOURCES = {
  live: '在线拉取',
  cache_fallback: '缓存回退',
  file: '本地文件',
};

export function formatStartupSource(source) {
  if (!source) return '暂无';
  return STARTUP_SOURCES[source] || String(source);
}

const SINGBOX_OPERATIONS = {
  install: '安装二进制',
  bootstrap: '启动安装',
  update: '二进制更新',
  rollback: '回滚',
};

export function formatSingBoxOperation(op) {
  if (!op) return '暂无';
  return SINGBOX_OPERATIONS[op] || String(op);
}

export function buildDiagnosticWarnings(diagnostics) {
  if (!diagnostics || typeof diagnostics !== 'object') return [];
  const defs = [
    ['fw4_syn_flood', diagnostics.fw4SynFloodWarning, 'fw4 syn_flood 拦截风险'],
    ['br_netfilter', diagnostics.brNetfilterWarning, 'br_netfilter 冲突风险'],
    ['ipv6_forwarding', diagnostics.ipv6ForwardingWarning, 'IPv6 转发未开启'],
    ['missing_sniff', diagnostics.missingSniffWarning, '缺少 sniff 规则'],
  ];
  const warnings = [];
  for (const [key, item, title] of defs) {
    if (!item || !item.message) continue;
    warnings.push({
      key,
      title,
      message: item.message,
      fixCommand: item.fixCommand || null,
    });
  }
  return warnings;
}

const IPV6_POLICY_LABELS = {
  passthrough: { label: 'IPv6: 直通', shortLabel: 'IPv6 直通', tone: 'slate' },
  tproxy: { label: 'IPv6: tproxy 捕获', shortLabel: 'IPv6 tproxy', tone: 'brand' },
  block: { label: 'IPv6: 防泄漏拦截', shortLabel: 'IPv6 防泄漏拦截', tone: 'amber' },
};

export function formatIpv6Policy(policy) {
  return IPV6_POLICY_LABELS[policy] || IPV6_POLICY_LABELS.passthrough;
}

export function buildCaptureIntentChips(intent) {
  if (!intent || typeof intent !== 'object') return [];
  if (!intent.enabled) {
    return [{ key: 'enabled', label: '仅代理（未启用捕获）', tone: 'slate' }];
  }
  const chips = [{ key: 'enabled', label: '已启用捕获', tone: 'emerald' }];
  if (intent.ipv6) {
    const v6 = formatIpv6Policy(intent.ipv6);
    chips.push({ key: 'ipv6', label: v6.label, tone: v6.tone });
  }
  if (intent.lan) chips.push({ key: 'lan', label: 'LAN', tone: 'brand' });
  if (intent.local) chips.push({ key: 'local', label: '本机', tone: 'brand' });
  if (intent.docker) chips.push({ key: 'docker', label: 'Docker', tone: 'brand' });
  if (intent.tcp) chips.push({ key: 'tcp', label: 'TCP', tone: 'slate' });
  if (intent.udp) chips.push({ key: 'udp', label: 'UDP', tone: 'slate' });
  if (intent.ports === 'all') {
    chips.push({ key: 'ports', label: '全部端口', tone: 'slate' });
  } else if (intent.ports === 'common') {
    chips.push({ key: 'ports', label: '常用端口', tone: 'slate' });
  } else if (Array.isArray(intent.ports) && intent.ports.length > 0) {
    chips.push({ key: 'ports', label: `端口: ${intent.ports.join(', ')}`, tone: 'slate' });
  }
  chips.push({
    key: 'bypassCn',
    label: intent.bypassCn ? '绕过大陆 IP' : '不绕过大陆 IP',
    tone: intent.bypassCn ? 'emerald' : 'amber',
  });
  return chips;
}

export function summarizeSingBoxStatus(singBox) {
  const s = singBox || {};
  const hasBackup = Boolean(s.hasBackup);
  const backupLabel = hasBackup
    ? s.backupVersion
      ? `有备份（${s.backupVersion}）`
      : '有备份'
    : '无备份';
  return {
    versionLabel: s.installedVersion || '未安装',
    managedLabel: s.managed ? 'canto 托管' : '外部提供',
    backupLabel,
    lastOperationLabel: formatSingBoxOperation(s.lastOperation),
    lastOutcome: formatRefreshOutcome(s.lastOutcome),
    canRollback: hasBackup && !s.inFlight,
  };
}

export function isExternalHttpUrl(raw) {
  if (!raw || typeof raw !== 'string') return false;
  try {
    const parsed = new URL(raw.trim());
    return parsed.protocol === 'http:' || parsed.protocol === 'https:';
  } catch {
    return false;
  }
}

const KNOWN_REASON_LABELS = {
  'gateway is not running': '网关未运行（待机态）',
  'network capture disabled (--no-network)': '已通过 --no-network 禁用流量捕获',
  'network.enabled is false': '流量捕获未启用（仅代理）',
  'network.bypass_cn is false': '未启用大陆 IP 绕过',
  'network.ipv6 is passthrough': 'IPv6 策略为直通（未启用大陆 IPv6 列表）',
  'CN IP bypass is disabled': '大陆 IP 绕过未启用',
};

export function formatGatewayReason(reason) {
  const text = String(reason ?? '').trim();
  if (!text) return '';
  return KNOWN_REASON_LABELS[text] || text;
}

export function validateWizardSourceStep(draft) {
  if (!String(draft?.singbox?.source ?? '').trim()) {
    return { source: '请先填写源地址（本地路径或 HTTP(S) URL）' };
  }
  return {};
}

export function summarizeWizardCaptureIntent(network) {
  const net = network || {};
  if (!net.enabled) return '关闭（仅代理，未启用捕获）';
  const scopes = [net.lan ? 'LAN' : '', net.local ? '本机' : '', net.docker ? 'Docker' : ''].filter(
    Boolean,
  );
  const protos = [net.tcp ? 'TCP' : '', net.udp ? 'UDP' : ''].filter(Boolean);
  const bypass = net.bypassCn ? '绕过大陆 IP' : '不绕过大陆 IP';
  const v6 = formatIpv6Policy(net.ipv6).shortLabel;
  return `启用（${scopes.join('/')} · ${protos.join('/')} · ${v6} · ${bypass}）`;
}

const RECOVERY_TRIGGERS = {
  startup_delay: '冷启动延迟',
  boot_failure: '冷启动失败',
  child_exit: '进程异常退出',
  runtime_failure: '运行期切换失败',
};

export function formatRecoveryTrigger(trigger) {
  if (!trigger) return '暂无';
  return RECOVERY_TRIGGERS[trigger] || String(trigger);
}

export function formatCountdownCompact(targetTimestamp, nowMs = Date.now()) {
  if (!targetTimestamp) return '';
  const targetMs = Date.parse(targetTimestamp);
  if (Number.isNaN(targetMs)) return '';
  const remainingSecs = Math.max(0, Math.ceil((targetMs - nowMs) / 1000));
  return formatDurationCompact(remainingSecs);
}

export function getRecoveryTiming(status) {
  const rec = status?.recovery || {};
  const mode = rec.mode === 'startup_delay' || rec.mode === 'backoff_retry' ? rec.mode : 'idle';
  const active = mode !== 'idle';
  return {
    mode,
    active,
    pollIntervalMs: active ? 3000 : 10000,
    clockIntervalMs: active ? 1000 : 15000,
  };
}

export function summarizeRecoveryState(status, nowMs = Date.now()) {
  const rec = status?.recovery || {};
  const timing = getRecoveryTiming(status);
  return {
    mode: timing.mode,
    active: timing.active,
    isStartupDelay: timing.mode === 'startup_delay',
    isBackoffRetry: timing.mode === 'backoff_retry',
    inFlight: Boolean(rec.inFlight),
    startupDelaySecs: Number(rec.startupDelaySecs) || 0,
    consecutiveFailures: Number(rec.consecutiveFailures) || 0,
    lastAttemptLabel: formatGatewayTimestamp(rec.lastAttemptAt),
    nextAttemptLabel: formatGatewayTimestamp(rec.nextAttemptAt),
    countdownLabel: timing.active ? formatCountdownCompact(rec.nextAttemptAt, nowMs) : '',
    triggerLabel: formatRecoveryTrigger(rec.lastTrigger),
    pollIntervalMs: timing.pollIntervalMs,
    clockIntervalMs: timing.clockIntervalMs,
  };
}

function normalizeCidrList(list) {
  if (!Array.isArray(list)) return [];
  const unique = new Set();
  for (const item of list) {
    const trimmed = String(item ?? '')
      .trim()
      .toLowerCase();
    if (trimmed) unique.add(trimmed);
  }
  return Array.from(unique).sort();
}

function stringArraysEqual(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

export function detectTopologyDrift(network, diagnostics) {
  const enabled = Boolean(network?.enabled);
  const liveIpv4 = normalizeCidrList(diagnostics?.lanIpv4Cidrs);
  const appliedIpv4 = normalizeCidrList(network?.appliedLanIpv4Cidrs);
  const liveIpv6 = normalizeCidrList(diagnostics?.lanIpv6Cidrs);
  const appliedIpv6 = normalizeCidrList(network?.appliedLanIpv6Cidrs);
  if (!enabled || !diagnostics || typeof diagnostics !== 'object') {
    return {
      drifted: false,
      ipv4Drifted: false,
      ipv6Drifted: false,
      liveIpv4,
      appliedIpv4,
      liveIpv6,
      appliedIpv6,
    };
  }
  const ipv4Drifted = !stringArraysEqual(liveIpv4, appliedIpv4);
  const ipv6Drifted = !stringArraysEqual(liveIpv6, appliedIpv6);
  return {
    drifted: ipv4Drifted || ipv6Drifted,
    ipv4Drifted,
    ipv6Drifted,
    liveIpv4,
    appliedIpv4,
    liveIpv6,
    appliedIpv6,
  };
}

export function summarizeNetworkStatus(network, diagnostics) {
  const net = network && typeof network === 'object' ? network : {};
  const enabled = Boolean(net.enabled);
  const watcherActive = Boolean(net.watcherActive);
  const watcherLabel = !enabled
    ? 'Netlink: 未启用'
    : watcherActive
      ? 'Netlink: 监听中'
      : 'Netlink: 不可用';
  return {
    enabled,
    watcherActive,
    watcherLabel,
    inFlight: Boolean(net.inFlight),
    lastAttemptLabel: formatGatewayTimestamp(net.lastAttemptAt),
    lastSuccessLabel: formatGatewayTimestamp(net.lastSuccessAt),
    lastAppliedLabel: formatGatewayTimestamp(net.lastAppliedAt),
    lastTriggerLabel: formatRefreshTrigger(net.lastTrigger),
    lastOutcome: formatRefreshOutcome(net.lastOutcome),
    lastReason: formatGatewayReason(net.lastReason),
    lastNftUpdated: Boolean(net.lastNftUpdated),
    lastPolicyRouteRepaired: Boolean(net.lastPolicyRouteRepaired),
    appliedIpv4: normalizeCidrList(net.appliedLanIpv4Cidrs),
    appliedIpv6: normalizeCidrList(net.appliedLanIpv6Cidrs),
    drift: detectTopologyDrift(net, diagnostics),
  };
}
