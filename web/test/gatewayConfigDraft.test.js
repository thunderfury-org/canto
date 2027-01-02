import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  MAX_STARTUP_DELAY_SECS,
  buildGatewayConfigConfirmOptions,
  classifyGatewayConfigChange,
  configToDraft,
  createDefaultGatewayDraft,
  draftToApiConfig,
  isGatewayDraftDirty,
  isSingBoxVersionSupported,
  normalizeDiagnosticWarnings,
  parseListenPort,
  resolveStudioSubscriptionUrl,
  validateGatewayDraft,
  validatePasswordPair,
  validateStartupDelaySecs,
} from '../src/data/gatewayConfigDraft.js';

const sampleApiConfig = {
  enabled: true,
  startupDelaySecs: 15,
  clashApiUiUrl: 'http://192.168.1.1:9090/ui',
  singbox: {
    binary: '/usr/bin/sing-box',
    source: 'https://studio.example.com/sub/tok_abc',
    configPath: '/etc/canto/run/config.json',
    refreshIntervalSecs: 3600,
    hostsEnabled: true,
    hostsPaths: ['/etc/hosts', '/tmp/hosts.custom'],
    clashApiListen: '0.0.0.0:9090',
    update: {
      version: '1.14',
      autoDownload: true,
      keepBackup: false,
      target: 'linux-amd64-musl',
      downloadMirrors: ['https://ghproxy.example.com'],
      apiBaseUrl: 'https://api.github.com',
    },
  },
  network: {
    enabled: true,
    ipv6: 'tproxy',
    bypassCn: true,
    tproxyPort: 7893,
    dnsPort: 1053,
    mixedPort: 7890,
    fwmark: 0x67891,
    routingMark: 0x67890,
    lanCidrs: ['192.168.10.0/24'],
    lanIpv6Cidrs: ['fd00::/64'],
    dockerCidrs: ['172.17.0.0/16'],
    dockerIpv6Cidrs: ['fd00:d0c::/64'],
    bypassMarks: ['0x80000/0xff0000'],
    dnsBypassGids: [453],
    cnIpUrls: ['https://example.com/cn.txt'],
    cnIpv6Urls: ['https://example.com/cn_ipv6.txt'],
    cnIpRefreshIntervalSecs: 604800,
    rulePriority: 1000,
    lan: true,
    local: true,
    docker: true,
    tcp: true,
    udp: true,
    ports: [80, 443, 8443],
  },
};

test('createDefaultGatewayDraft matches backend defaults', () => {
  const draft = createDefaultGatewayDraft();
  assert.equal(draft.enabled, false);
  assert.equal(draft.startupDelaySecs, 0);
  assert.equal(draft.singbox.binary, 'sing-box');
  assert.equal(draft.singbox.source, '');
  assert.equal(draft.singbox.refreshIntervalSecs, 86400);
  assert.equal(draft.singbox.hostsEnabled, true);
  assert.equal(draft.singbox.hostsPathsText, '/etc/hosts');
  assert.equal(draft.singbox.update.version, '1.14');
  assert.equal(draft.network.enabled, false);
  assert.equal(draft.network.ipv6, 'passthrough');
  assert.equal(draft.network.cnIpv6UrlsText, '');
  assert.equal(draft.network.dockerIpv6CidrsText, '');
  assert.equal(draft.network.portsMode, 'common');
  assert.equal(draft.network.tproxyPort, 7893);
  assert.equal(draft.network.dnsPort, 1053);
  assert.equal(draft.network.mixedPort, 7890);
  assert.equal(draft.network.fwmark, '0x67891');
  assert.equal(draft.network.routingMark, '0x67890');
  assert.equal(draft.network.rulePriority, 1000);
});

test('configToDraft and draftToApiConfig round-trip cleanly and omit blank optional strings', () => {
  const draft = configToDraft(sampleApiConfig);
  assert.equal(draft.network.portsMode, 'custom');
  assert.equal(draft.network.customPortsText, '80, 443, 8443');
  assert.equal(draft.network.fwmark, '0x67891');
  assert.equal(draft.network.routingMark, '0x67890');
  assert.equal(draft.network.dnsBypassGidsText, '453');
  assert.equal(draft.singbox.hostsPathsText, '/etc/hosts\n/tmp/hosts.custom');

  const api = draftToApiConfig(draft);
  assert.deepEqual(api, sampleApiConfig);

  const sparse = configToDraft({
    enabled: false,
    clashApiUiUrl: '   ',
    singbox: {
      binary: 'sing-box',
      source: '',
      configPath: './run/config.json',
      clashApiListen: '',
      update: { version: '1.14', target: '  ', apiBaseUrl: '', downloadMirrors: [] },
    },
    network: { ports: 'all' },
  });
  const sparseApi = draftToApiConfig(sparse);
  assert.equal(sparseApi.clashApiUiUrl, undefined);
  assert.equal(sparseApi.singbox.clashApiListen, undefined);
  assert.equal(sparseApi.singbox.update.target, undefined);
  assert.equal(sparseApi.singbox.update.apiBaseUrl, undefined);
  assert.equal(sparseApi.network.ports, 'all');
});

test('isGatewayDraftDirty detects real changes and ignores formatting differences', () => {
  const saved = configToDraft(sampleApiConfig);
  const sameDifferentFormat = {
    ...saved,
    network: { ...saved.network, customPortsText: '8443, 80, 443, 80' },
  };
  assert.equal(isGatewayDraftDirty(sameDifferentFormat, saved), false);

  const changed = {
    ...saved,
    network: { ...saved.network, udp: false },
  };
  assert.equal(isGatewayDraftDirty(changed, saved), true);

  const malformedMark = {
    ...saved,
    network: { ...saved.network, fwmark: '0x' },
  };
  assert.equal(isGatewayDraftDirty(malformedMark, saved), true);

  const malformedPorts = {
    ...saved,
    network: { ...saved.network, portsMode: 'custom', customPortsText: 'abc' },
  };
  assert.equal(isGatewayDraftDirty(malformedPorts, saved), true);
  assert.equal(isGatewayDraftDirty(null, saved), false);
});

test('validateGatewayDraft checks ports, custom ports, rulePriority, marks, CIDRs, URLs, and source', () => {
  const valid = configToDraft(sampleApiConfig);
  assert.deepEqual(validateGatewayDraft(valid), {});
  assert.deepEqual(validateGatewayDraft(valid, { requireSource: true }), {});

  const invalid = configToDraft({
    ...sampleApiConfig,
    clashApiUiUrl: 'ftp://192.168.1.1/ui',
    singbox: {
      ...sampleApiConfig.singbox,
      source: '   ',
      binary: '',
      configPath: '',
      update: {
        ...sampleApiConfig.singbox.update,
        downloadMirrors: ['not-a-url'],
        apiBaseUrl: 'https://api.github.com?foo=1',
      },
    },
    network: {
      ...sampleApiConfig.network,
      mixedPort: 0,
      tproxyPort: 70000,
      dnsPort: 1053,
      rulePriority: 1,
      fwmark: 0x67890,
      routingMark: 0x67890,
      lanCidrs: ['999.0.0.1/24'],
      lanIpv6Cidrs: ['not-ipv6'],
      dockerCidrs: ['172.17.0.1'],
      bypassMarks: ['0x10/0xf'],
      dnsBypassGids: [453],
      cnIpUrls: ['file:///etc/cn.txt'],
      ports: [],
    },
  });
  invalid.network.portsMode = 'custom';
  invalid.network.customPortsText = '0, abc';
  invalid.network.dnsBypassGidsText = '-1';

  const errs = validateGatewayDraft(invalid, { requireSource: true });
  assert.ok(errs.source);
  assert.ok(errs.binary);
  assert.ok(errs.configPath);
  assert.ok(errs.clashApiUiUrl);
  assert.ok(errs.downloadMirrors);
  assert.ok(errs.apiBaseUrl);
  assert.ok(errs.mixedPort);
  assert.ok(errs.tproxyPort);
  assert.ok(errs.rulePriority);
  assert.ok(errs.fwmark);
  assert.ok(errs.lanCidrs);
  assert.ok(errs.lanIpv6Cidrs);
  assert.ok(errs.dockerCidrs);
  assert.ok(errs.bypassMarks);
  assert.ok(errs.dnsBypassGids);
  assert.ok(errs.cnIpUrls);
  assert.ok(errs.customPorts);
});

test('classifyGatewayConfigChange separates metadata, network-only, and source/runtime changes', () => {
  const base = configToDraft(sampleApiConfig);

  const meta = {
    ...base,
    clashApiUiUrl: 'https://dash.example.com',
    singbox: { ...base.singbox, refreshIntervalSecs: 7200 },
  };
  const metaDiff = classifyGatewayConfigChange(base, meta);
  assert.equal(metaDiff.requiresConfirm, false);
  assert.equal(metaDiff.affectsNetwork, false);
  assert.equal(metaDiff.affectsSourceOrRuntime, false);
  assert.equal(metaDiff.summaryItems.length, 0);

  const netOnly = {
    ...base,
    network: { ...base.network, udp: false, rulePriority: 1200 },
  };
  const netDiff = classifyGatewayConfigChange(base, netOnly);
  assert.equal(netDiff.requiresConfirm, true);
  assert.equal(netDiff.affectsNetwork, true);
  assert.equal(netDiff.affectsSourceOrRuntime, false);
  assert.ok(netDiff.summaryItems.some((item) => item.includes('nftables') || item.includes('UDP')));

  const runtimeChange = {
    ...base,
    singbox: { ...base.singbox, source: 'https://studio.example.com/sub/other' },
  };
  const rtDiff = classifyGatewayConfigChange(base, runtimeChange);
  assert.equal(rtDiff.requiresConfirm, true);
  assert.equal(rtDiff.affectsSourceOrRuntime, true);
  assert.ok(rtDiff.summaryItems.some((item) => item.includes('源地址')));
});

test('validatePasswordPair enforces minimum length 8 and matching confirmation', () => {
  assert.equal(validatePasswordPair('short', 'short'), '密码长度至少为 8 位');
  assert.equal(validatePasswordPair('strongpass1', 'strongpass2'), '两次输入的密码不一致');
  assert.equal(validatePasswordPair('strongpass1', 'strongpass1'), '');
});

test('isSingBoxVersionSupported checks >= 1.14.0', () => {
  assert.equal(isSingBoxVersionSupported('1.14.0'), true);
  assert.equal(isSingBoxVersionSupported('v1.14.2'), true);
  assert.equal(isSingBoxVersionSupported('1.15.0-beta.1'), true);
  assert.equal(isSingBoxVersionSupported('1.13.9'), false);
  assert.equal(isSingBoxVersionSupported('1.12.1'), false);
  assert.equal(isSingBoxVersionSupported(''), false);
});

test('resolveStudioSubscriptionUrl prefers publicUrl then current origin /sub/:token', () => {
  assert.equal(
    resolveStudioSubscriptionUrl(
      { token: 'tok_1', publicUrl: 'https://studio.example.com/sub/tok_1' },
      'http://192.168.1.1:5800',
    ),
    'https://studio.example.com/sub/tok_1',
  );
  assert.equal(
    resolveStudioSubscriptionUrl({ token: 'tok_2' }, 'http://192.168.1.1:5800/'),
    'http://192.168.1.1:5800/sub/tok_2',
  );
  assert.equal(
    resolveStudioSubscriptionUrl(
      { token: 'tok_3', publicUrl: 'http://0.0.0.0:5800/sub/tok_3' },
      'http://192.168.1.1:5800',
    ),
    'http://192.168.1.1:5800/sub/tok_3',
  );
  assert.equal(resolveStudioSubscriptionUrl({}, 'http://192.168.1.1:5800'), '');
});

test('normalizeDiagnosticWarnings handles objects, fixCommand, strings, and empty inputs', () => {
  assert.deepEqual(normalizeDiagnosticWarnings(null), []);
  assert.deepEqual(normalizeDiagnosticWarnings(undefined), []);
  assert.deepEqual(
    normalizeDiagnosticWarnings([
      { message: ' fw4 syn_flood 告警 ', fixCommand: ' fw4 reload ' },
      { message: '缺少 sniff 规则' },
      ' 纯文本告警 ',
      '   ',
      { message: '' },
      null,
    ]),
    [
      { message: 'fw4 syn_flood 告警', fixCommand: 'fw4 reload' },
      { message: '缺少 sniff 规则', fixCommand: '' },
      { message: '纯文本告警', fixCommand: '' },
    ],
  );
});

test('parseListenPort and validateGatewayDraft validate clashApiListen and integer refresh intervals', () => {
  assert.equal(parseListenPort('0.0.0.0:9090'), 9090);
  assert.equal(parseListenPort('[::]:9091'), 9091);
  assert.equal(parseListenPort(':9092'), 9092);
  assert.equal(parseListenPort('0.0.0.0:0'), null);
  assert.equal(parseListenPort('not-valid'), null);
  assert.equal(parseListenPort('::1:9090'), null);

  const bad = createDefaultGatewayDraft();
  bad.singbox.clashApiListen = 'invalid-listen';
  bad.singbox.refreshIntervalSecs = 12.5;
  bad.network.cnIpRefreshIntervalSecs = -1;
  const errs = validateGatewayDraft(bad);
  assert.ok(errs.clashApiListen);
  assert.ok(errs.refreshIntervalSecs);
  assert.ok(errs.cnIpRefreshIntervalSecs);

  const tier2Opts = buildGatewayConfigConfirmOptions({
    affectsSourceOrRuntime: true,
    affectsNetwork: false,
    summaryItems: ['源地址变更'],
  });
  assert.equal(tier2Opts.tone, 'danger');
  assert.match(tier2Opts.title, /重启 sing-box/);

  const tier1Opts = buildGatewayConfigConfirmOptions({
    affectsSourceOrRuntime: false,
    affectsNetwork: true,
    summaryItems: ['劫持范围变更'],
  });
  assert.equal(tier1Opts.tone, 'warning');
  assert.match(tier1Opts.title, /更新网络规则/);
});

test('startupDelaySecs validates 0-3600 integers, tracks dirty state, and classifies as Tier-0', () => {
  assert.equal(MAX_STARTUP_DELAY_SECS, 3600);
  assert.equal(validateStartupDelaySecs(0), '');
  assert.equal(validateStartupDelaySecs(3600), '');
  assert.ok(validateStartupDelaySecs(-1));
  assert.ok(validateStartupDelaySecs(3601));
  assert.ok(validateStartupDelaySecs(1.5));
  assert.ok(validateStartupDelaySecs(''));
  assert.ok(validateStartupDelaySecs('   '));
  assert.ok(validateStartupDelaySecs(null));

  const saved = configToDraft(sampleApiConfig);
  assert.equal(saved.startupDelaySecs, 15);
  assert.equal(draftToApiConfig(saved).startupDelaySecs, 15);

  const sparse = configToDraft({ enabled: false });
  assert.equal(sparse.startupDelaySecs, 0);
  assert.equal(draftToApiConfig(sparse).startupDelaySecs, 0);

  const changed = { ...saved, startupDelaySecs: 60 };
  assert.equal(isGatewayDraftDirty(changed, saved), true);
  assert.deepEqual(validateGatewayDraft(changed), {});
  const impact = classifyGatewayConfigChange(saved, changed);
  assert.equal(impact.requiresConfirm, false);
  assert.equal(impact.summaryItems.length, 0);

  const invalid = { ...saved, startupDelaySecs: 3601 };
  assert.equal(isGatewayDraftDirty(invalid, saved), true);
  assert.ok(validateGatewayDraft(invalid).startupDelaySecs);
  const blank = { ...saved, startupDelaySecs: '' };
  assert.equal(isGatewayDraftDirty(blank, saved), true);
  assert.ok(validateGatewayDraft(blank).startupDelaySecs);
});

test('IPv6 policy, cnIpv6Urls, and dockerIpv6Cidrs validate and classify as Tier-1 network changes', () => {
  const saved = configToDraft(sampleApiConfig);
  assert.equal(saved.network.ipv6, 'tproxy');
  assert.equal(saved.network.cnIpv6UrlsText, 'https://example.com/cn_ipv6.txt');
  assert.equal(saved.network.dockerIpv6CidrsText, 'fd00:d0c::/64');

  const sparse = configToDraft({ enabled: false, network: {} });
  assert.equal(sparse.network.ipv6, 'passthrough');
  assert.deepEqual(draftToApiConfig(sparse).network.cnIpv6Urls, []);
  assert.deepEqual(draftToApiConfig(sparse).network.dockerIpv6Cidrs, []);

  const invalid = {
    ...saved,
    network: {
      ...saved.network,
      ipv6: 'invalid',
      cnIpv6UrlsText: 'ftp://example.com/cn_ipv6.txt',
      dockerIpv6CidrsText: '172.17.0.0/16',
    },
  };
  const errs = validateGatewayDraft(invalid);
  assert.ok(errs.ipv6);
  assert.ok(errs.cnIpv6Urls);
  assert.ok(errs.dockerIpv6Cidrs);

  const switchedToBlock = {
    ...saved,
    network: { ...saved.network, ipv6: 'block' },
  };
  const impact = classifyGatewayConfigChange(saved, switchedToBlock);
  assert.equal(impact.requiresConfirm, true);
  assert.equal(impact.affectsNetwork, true);
  assert.equal(impact.affectsSourceOrRuntime, false);
  assert.ok(impact.summaryItems.some((item) => item.includes('IPv6 策略')));

  const changedV6Url = {
    ...saved,
    network: { ...saved.network, cnIpv6UrlsText: 'https://mirror.example/v6.txt' },
  };
  const urlImpact = classifyGatewayConfigChange(saved, changedV6Url);
  assert.equal(urlImpact.affectsNetwork, true);
  assert.equal(urlImpact.affectsSourceOrRuntime, false);

  const changedDockerV6 = {
    ...saved,
    network: { ...saved.network, dockerIpv6CidrsText: 'fd00:beef::/64' },
  };
  const dockerImpact = classifyGatewayConfigChange(saved, changedDockerV6);
  assert.equal(dockerImpact.affectsNetwork, true);
  assert.equal(dockerImpact.affectsSourceOrRuntime, false);
});
