import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  getLifecycleBadge,
  formatGatewayUptime,
  formatGatewayReason,
  formatGatewayTimestamp,
  formatScheduleMode,
  formatRefreshOutcome,
  formatRefreshTrigger,
  formatStartupSource,
  formatIpv6Policy,
  buildDiagnosticWarnings,
  buildCaptureIntentChips,
  summarizeSingBoxStatus,
  summarizeWizardCaptureIntent,
  validateWizardSourceStep,
  isExternalHttpUrl,
  formatRecoveryTrigger,
  formatCountdownCompact,
  getRecoveryTiming,
  summarizeRecoveryState,
  detectTopologyDrift,
  summarizeNetworkStatus,
} from '../src/data/gatewayView.js';

test('getLifecycleBadge maps all 4 states to light-slate console tones', () => {
  const running = getLifecycleBadge('running');
  assert.equal(running.state, 'running');
  assert.equal(running.label, '运行中');
  assert.equal(running.tone, 'emerald');
  assert.match(running.badgeClass, /emerald/);
  assert.match(running.dotClass, /emerald/);

  const stopped = getLifecycleBadge('stopped');
  assert.equal(stopped.state, 'stopped');
  assert.equal(stopped.label, '已停止');
  assert.equal(stopped.tone, 'slate');
  assert.match(stopped.badgeClass, /slate/);

  const error = getLifecycleBadge('error');
  assert.equal(error.state, 'error');
  assert.equal(error.label, '异常');
  assert.equal(error.tone, 'rose');
  assert.match(error.badgeClass, /rose/);

  const uninit = getLifecycleBadge('uninitialized');
  assert.equal(uninit.state, 'uninitialized');
  assert.equal(uninit.label, '待初始化');
  assert.equal(uninit.tone, 'amber');
  assert.match(uninit.badgeClass, /amber/);

  assert.equal(getLifecycleBadge('mystery').state, 'uninitialized');
});

test('formatGatewayUptime formats elapsed duration from startedAt timestamp', () => {
  const now = Date.parse('2026-12-29T03:05:10Z');
  assert.equal(formatGatewayUptime('2026-12-29T03:05:00Z', now), '10s');
  assert.equal(formatGatewayUptime('2026-12-29T03:00:00Z', now), '5m 10s');
  assert.equal(formatGatewayUptime('2026-12-29T01:00:10Z', now), '2h 5m');
  assert.equal(formatGatewayUptime('2026-12-27T01:05:10Z', now), '2d 2h');
  assert.equal(formatGatewayUptime('2026-12-29T05:00:00Z', now), '0s');
  assert.equal(formatGatewayUptime(null, now), '--');
  assert.equal(formatGatewayUptime('not-a-date', now), '--');
});

test('formatGatewayTimestamp and schedule/outcome/trigger/startup labels stay crisp', () => {
  assert.equal(formatGatewayTimestamp(null), '暂无');
  assert.equal(formatGatewayTimestamp(''), '暂无');
  assert.equal(formatGatewayTimestamp('2026-12-29T01:02:03Z'), '2026-12-29 01:02:03');

  assert.equal(formatScheduleMode('periodic', 1800), '周期刷新（30m）');
  assert.equal(formatScheduleMode('backoff_retry', 300), '退避重试');
  assert.equal(formatScheduleMode('disabled', 0), '已禁用');

  assert.equal(formatRefreshOutcome('applied').label, '已应用');
  assert.equal(formatRefreshOutcome('applied').tone, 'emerald');
  assert.equal(formatRefreshOutcome('not_modified').label, '未变更 (304)');
  assert.equal(formatRefreshOutcome('unchanged').label, '内容未变');
  assert.equal(formatRefreshOutcome('failed').label, '失败');
  assert.equal(formatRefreshOutcome('failed').tone, 'rose');
  assert.equal(formatRefreshOutcome(null).label, '暂无');

  assert.equal(formatRefreshTrigger('periodic'), '定时');
  assert.equal(formatRefreshTrigger('manual'), '手动');
  assert.equal(formatRefreshTrigger('sighup'), 'SIGHUP');
  assert.equal(formatRefreshTrigger('netlink'), 'Netlink');
  assert.equal(formatRefreshTrigger(null), '暂无');

  assert.equal(formatStartupSource('live'), '在线拉取');
  assert.equal(formatStartupSource('cache_fallback'), '缓存回退');
  assert.equal(formatStartupSource('file'), '本地文件');
});

test('buildDiagnosticWarnings preserves fixCommand and orders host/runtime warnings', () => {
  const warnings = buildDiagnosticWarnings({
    fw4SynFloodWarning: {
      message: 'fw4 syn_flood enabled',
      fixCommand: 'nft add rule ... && fw4 reload',
    },
    brNetfilterWarning: {
      message: 'br_netfilter enabled on br-lan',
      fixCommand: 'sysctl -w net.bridge.bridge-nf-call-iptables=0',
    },
    ipv6ForwardingWarning: {
      message: 'net.ipv6.conf.all.forwarding is 0',
      fixCommand: 'sysctl -w net.ipv6.conf.all.forwarding=1',
    },
    missingSniffWarning: {
      message: 'route.rules missing sniff',
    },
  });

  assert.equal(warnings.length, 4);
  assert.deepEqual(
    warnings.map((w) => w.key),
    ['fw4_syn_flood', 'br_netfilter', 'ipv6_forwarding', 'missing_sniff'],
  );
  assert.equal(warnings[0].fixCommand, 'nft add rule ... && fw4 reload');
  assert.equal(warnings[1].title, 'br_netfilter 冲突风险');
  assert.equal(warnings[2].title, 'IPv6 转发未开启');
  assert.equal(warnings[2].fixCommand, 'sysctl -w net.ipv6.conf.all.forwarding=1');
  assert.equal(warnings[3].fixCommand, null);
  assert.deepEqual(buildDiagnosticWarnings(null), []);
});

test('buildCaptureIntentChips summarizes enabled/disabled targets, protocols, ports, and bypassCn', () => {
  const active = buildCaptureIntentChips({
    enabled: true,
    ipv6: 'tproxy',
    lan: true,
    local: false,
    docker: true,
    tcp: true,
    udp: true,
    ports: [80, 443],
    bypassCn: true,
  });
  assert.deepEqual(
    active.map((c) => c.label),
    [
      '已启用捕获',
      'IPv6: tproxy 捕获',
      'LAN',
      'Docker',
      'TCP',
      'UDP',
      '端口: 80, 443',
      '绕过大陆 IP',
    ],
  );
  assert.deepEqual(active[1], { key: 'ipv6', label: 'IPv6: tproxy 捕获', tone: 'brand' });

  const blockV6 = buildCaptureIntentChips({
    enabled: true,
    ipv6: 'block',
    lan: true,
    local: false,
    docker: false,
    tcp: true,
    udp: true,
    ports: 'common',
    bypassCn: true,
  });
  assert.deepEqual(blockV6[1], { key: 'ipv6', label: 'IPv6: 防泄漏拦截', tone: 'amber' });

  const passthroughV6 = buildCaptureIntentChips({
    enabled: true,
    ipv6: 'passthrough',
    lan: true,
    local: false,
    docker: false,
    tcp: true,
    udp: true,
    ports: 'common',
    bypassCn: true,
  });
  assert.deepEqual(passthroughV6[1], { key: 'ipv6', label: 'IPv6: 直通', tone: 'slate' });

  const proxyOnly = buildCaptureIntentChips({
    enabled: false,
    lan: true,
    local: true,
    docker: false,
    tcp: true,
    udp: false,
    ports: 'common',
    bypassCn: false,
  });
  assert.deepEqual(proxyOnly, [{ key: 'enabled', label: '仅代理（未启用捕获）', tone: 'slate' }]);

  const allPorts = buildCaptureIntentChips({
    enabled: true,
    lan: false,
    local: true,
    docker: false,
    tcp: true,
    udp: false,
    ports: 'all',
    bypassCn: false,
  });
  assert.ok(allPorts.some((c) => c.label === '全部端口'));
  assert.ok(allPorts.some((c) => c.label === '不绕过大陆 IP'));
});

test('summarizeSingBoxStatus formats installed version, backup state, and last operation', () => {
  const summary = summarizeSingBoxStatus({
    binaryPath: '/opt/canto/bin/sing-box',
    managed: true,
    installedVersion: '1.12.1',
    versionSpec: '1.12.*',
    assetTarget: 'linux-amd64',
    keepBackup: true,
    hasBackup: true,
    backupVersion: '1.12.0',
    inFlight: false,
    lastOperationAt: '2026-12-29T01:00:00Z',
    lastOperation: 'update',
    lastTargetVersion: '1.12.1',
    lastOutcome: 'applied',
    lastReason: 'ok',
  });

  assert.equal(summary.versionLabel, '1.12.1');
  assert.equal(summary.managedLabel, 'canto 托管');
  assert.equal(summary.backupLabel, '有备份（1.12.0）');
  assert.equal(summary.lastOperationLabel, '二进制更新');
  assert.equal(summary.lastOutcome.label, '已应用');
  assert.equal(summary.canRollback, true);

  const missing = summarizeSingBoxStatus({
    binaryPath: '/usr/bin/sing-box',
    managed: false,
    installedVersion: null,
    hasBackup: false,
  });
  assert.equal(missing.versionLabel, '未安装');
  assert.equal(missing.managedLabel, '外部提供');
  assert.equal(missing.backupLabel, '无备份');
  assert.equal(missing.canRollback, false);
});

test('isExternalHttpUrl permits only http/https URLs', () => {
  assert.equal(isExternalHttpUrl('http://192.168.1.1:9090/ui'), true);
  assert.equal(isExternalHttpUrl('https://metacubexd.example.com'), true);
  assert.equal(isExternalHttpUrl('javascript:alert(1)'), false);
  assert.equal(isExternalHttpUrl(''), false);
  assert.equal(isExternalHttpUrl(null), false);
});

test('formatGatewayReason translates known standby English reasons and preserves custom text', () => {
  assert.equal(formatGatewayReason('gateway is not running'), '网关未运行（待机态）');
  assert.equal(formatGatewayReason('network.bypass_cn is false'), '未启用大陆 IP 绕过');
  assert.equal(formatGatewayReason('custom error detail'), 'custom error detail');
  assert.equal(formatGatewayReason(''), '');
});

test('validateWizardSourceStep and summarizeWizardCaptureIntent format wizard helpers', () => {
  assert.ok(validateWizardSourceStep({ singbox: { source: '   ' } }).source);
  assert.deepEqual(validateWizardSourceStep({ singbox: { source: '/etc/source.json' } }), {});
  assert.equal(summarizeWizardCaptureIntent({ enabled: false }), '关闭（仅代理，未启用捕获）');
  assert.equal(formatIpv6Policy('passthrough').label, 'IPv6: 直通');
  assert.equal(formatIpv6Policy('tproxy').label, 'IPv6: tproxy 捕获');
  assert.equal(formatIpv6Policy('block').label, 'IPv6: 防泄漏拦截');
  assert.equal(
    formatGatewayReason('network.ipv6 is passthrough'),
    'IPv6 策略为直通（未启用大陆 IPv6 列表）',
  );
  assert.equal(
    summarizeWizardCaptureIntent({
      enabled: true,
      ipv6: 'tproxy',
      lan: true,
      local: true,
      docker: false,
      tcp: true,
      udp: true,
      bypassCn: true,
    }),
    '启用（LAN/本机 · TCP/UDP · IPv6 tproxy · 绕过大陆 IP）',
  );
});

test('formatRecoveryTrigger, formatCountdownCompact, and summarizeRecoveryState cover all recovery modes', () => {
  assert.equal(formatRecoveryTrigger('startup_delay'), '冷启动延迟');
  assert.equal(formatRecoveryTrigger('boot_failure'), '冷启动失败');
  assert.equal(formatRecoveryTrigger('child_exit'), '进程异常退出');
  assert.equal(formatRecoveryTrigger('runtime_failure'), '运行期切换失败');
  assert.equal(formatRecoveryTrigger(null), '暂无');
  assert.equal(formatRecoveryTrigger('other'), 'other');

  const now = Date.parse('2026-12-29T12:00:00Z');
  assert.equal(formatCountdownCompact('2026-12-29T12:00:14.200Z', now), '15s');
  assert.equal(formatCountdownCompact('2026-12-29T11:59:50Z', now), '0s');
  assert.equal(formatCountdownCompact('', now), '');
  assert.equal(formatCountdownCompact('bad-ts', now), '');

  const idle = summarizeRecoveryState({ lifecycle: 'running' }, now);
  assert.equal(idle.mode, 'idle');
  assert.equal(idle.active, false);
  assert.equal(idle.countdownLabel, '');
  assert.equal(idle.pollIntervalMs, 10000);
  assert.equal(idle.clockIntervalMs, 15000);
  assert.deepEqual(getRecoveryTiming({ recovery: { mode: 'unknown_mode' } }), {
    mode: 'idle',
    active: false,
    pollIntervalMs: 10000,
    clockIntervalMs: 15000,
  });
  assert.deepEqual(getRecoveryTiming({ recovery: { mode: 'backoff_retry' } }), {
    mode: 'backoff_retry',
    active: true,
    pollIntervalMs: 3000,
    clockIntervalMs: 1000,
  });

  const delay = summarizeRecoveryState(
    {
      lifecycle: 'stopped',
      recovery: {
        mode: 'startup_delay',
        startupDelaySecs: 30,
        inFlight: false,
        consecutiveFailures: 0,
        nextAttemptAt: '2026-12-29T12:00:25Z',
        lastTrigger: 'startup_delay',
      },
    },
    now,
  );
  assert.equal(delay.isStartupDelay, true);
  assert.equal(delay.isBackoffRetry, false);
  assert.equal(delay.countdownLabel, '25s');
  assert.equal(delay.triggerLabel, '冷启动延迟');
  assert.equal(delay.pollIntervalMs, 3000);
  assert.equal(delay.clockIntervalMs, 1000);

  const backoff = summarizeRecoveryState(
    {
      lifecycle: 'error',
      recovery: {
        mode: 'backoff_retry',
        startupDelaySecs: 10,
        inFlight: true,
        consecutiveFailures: 3,
        lastAttemptAt: '2026-12-29T11:59:55Z',
        nextAttemptAt: '2026-12-29T12:01:05Z',
        lastTrigger: 'child_exit',
      },
    },
    now,
  );
  assert.equal(backoff.isBackoffRetry, true);
  assert.equal(backoff.inFlight, true);
  assert.equal(backoff.consecutiveFailures, 3);
  assert.equal(backoff.lastAttemptLabel, '2026-12-29 11:59:55');
  assert.equal(backoff.countdownLabel, '1m 5s');
  assert.equal(backoff.triggerLabel, '进程异常退出');
  assert.equal(backoff.pollIntervalMs, 3000);
  assert.equal(backoff.clockIntervalMs, 1000);
});

test('detectTopologyDrift and summarizeNetworkStatus flag live-vs-applied drift and watcher state', () => {
  const inactive = detectTopologyDrift(
    { enabled: false, appliedLanIpv4Cidrs: [], appliedLanIpv6Cidrs: [] },
    { lanIpv4Cidrs: ['192.168.1.0/24'], lanIpv6Cidrs: ['fe80::/10', 'fc00::/7'] },
  );
  assert.equal(inactive.drifted, false);

  const aligned = summarizeNetworkStatus(
    {
      enabled: true,
      watcherActive: true,
      appliedLanIpv4Cidrs: ['192.168.1.0/24', '10.0.0.0/24'],
      appliedLanIpv6Cidrs: ['2408:826::/64', 'fc00::/7', 'fe80::/10'],
      lastOutcome: 'unchanged',
      lastTrigger: 'netlink',
      lastAttemptAt: '2026-12-30T01:02:03Z',
      lastSuccessAt: '2026-12-30T01:02:04Z',
      lastNftUpdated: false,
      lastPolicyRouteRepaired: false,
    },
    {
      lanIpv4Cidrs: ['10.0.0.0/24', '192.168.1.0/24'],
      lanIpv6Cidrs: ['fe80::/10', 'fc00::/7', '2408:826::/64'],
    },
  );
  assert.equal(aligned.watcherLabel, 'Netlink: 监听中');
  assert.equal(aligned.lastTriggerLabel, 'Netlink');
  assert.equal(aligned.lastSuccessLabel, '2026-12-30 01:02:04');
  assert.equal(aligned.lastOutcome.label, '内容未变');
  assert.equal(aligned.drift.drifted, false);

  const drifted = summarizeNetworkStatus(
    {
      enabled: true,
      watcherActive: false,
      appliedLanIpv4Cidrs: ['192.168.1.0/24'],
      appliedLanIpv6Cidrs: ['fe80::/10', 'fc00::/7', '2408:1111::/64'],
      lastOutcome: 'failed',
      lastTrigger: 'netlink',
      lastReason: 'ip -6 route failed',
    },
    {
      lanIpv4Cidrs: ['192.168.1.0/24'],
      lanIpv6Cidrs: ['fe80::/10', 'fc00::/7', '2408:2222::/64'],
    },
  );
  assert.equal(drifted.watcherLabel, 'Netlink: 不可用');
  assert.equal(drifted.drift.drifted, true);
  assert.equal(drifted.drift.ipv4Drifted, false);
  assert.equal(drifted.drift.ipv6Drifted, true);
  assert.deepEqual(drifted.drift.liveIpv6, ['2408:2222::/64', 'fc00::/7', 'fe80::/10']);
  assert.deepEqual(drifted.drift.appliedIpv6, ['2408:1111::/64', 'fc00::/7', 'fe80::/10']);
});
