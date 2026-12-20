import assert from 'node:assert/strict';
import { test } from 'node:test';
import { reorderRule } from '../src/data/routeRules.js';
import {
  applyDnsRuleDraft,
  applyServerDraft,
  createDnsRuleDraft,
  createNewDnsRuleDraft,
  createNewLogicalDnsRuleDraft,
  createNewServerDraft,
  createServerDraft,
  dnsRuleDraftError,
  dnsRuleDraftWarning,
  duplicateServerTags,
  missingTag,
  preferredDnsServer,
  resolverIssue,
  selectDnsResultMode,
  selectServerType,
  serverDraftError,
  serverUsesAddress,
  summarizeDnsRule,
  validateDnsCacheCapacityInput,
  describeDnsServerDisplay,
  withDnsCacheCapacity,
  withDnsClientSubnet,
  withDnsFinal,
  withDnsFlag,
  withDnsRules,
  withDnsServers,
  withDnsStrategy,
} from '../src/data/dns.js';

const TEMPLATE_RULES = [
  {
    domain_keyword: ['_dns-sd._udp'],
    action: 'predefined',
    rcode: 'NXDOMAIN',
    server: '',
  },
  { clash_mode: 'direct', server: 'dns_direct' },
  { wifi_ssid: ['sanzhixiaoxiong'], server: 'dns_direct' },
  { domain_keyword: ['stun.'], server: 'dns_direct' },
  {
    domain_suffix: ['sensorsdata.cn', 'courier.push.apple.com', 'opencode.ai'],
    server: 'dns_direct',
  },
  { rule_set: ['cn'], server: 'dns_direct' },
  { rule_set: ['ai'], server: 'dns_ai' },
  { rule_set: ['proxy'], server: 'dns_proxy' },
];

const TEMPLATE_SUMMARIES = [
  ['domain_keyword _dns-sd._udp', 'predefined NXDOMAIN'],
  ['clash_mode direct', 'dns_direct'],
  ['wifi_ssid sanzhixiaoxiong', 'dns_direct'],
  ['domain_keyword stun.', 'dns_direct'],
  ['domain_suffix sensorsdata.cn, courier.push.apple.com, opencode.ai', 'dns_direct'],
  ['rule_set cn', 'dns_direct'],
  ['rule_set ai', 'dns_ai'],
  ['rule_set proxy', 'dns_proxy'],
];

function roundtrip(rule) {
  return applyDnsRuleDraft(createDnsRuleDraft(rule));
}

test('template dns rules keep their real conditions and results', () => {
  assert.deepEqual(
    TEMPLATE_RULES.map((rule) => {
      const summary = summarizeDnsRule(rule);
      return [summary.conditionsText, summary.resultText];
    }),
    TEMPLATE_SUMMARIES,
  );
});

test('dns rule roundtrip preserves scalar, array, and port shapes', () => {
  const clash = roundtrip({ clash_mode: 'direct', server: 'dns_direct' });
  assert.equal(clash.clash_mode, 'direct');
  assert.equal(typeof clash.clash_mode, 'string');

  const sets = roundtrip({ rule_set: ['cn'], server: 'dns_direct' });
  assert.deepEqual(sets.rule_set, ['cn']);

  const suffixes = roundtrip({
    domain_suffix: ['sensorsdata.cn', 'courier.push.apple.com'],
    server: 'dns_direct',
  });
  assert.deepEqual(suffixes.domain_suffix, ['sensorsdata.cn', 'courier.push.apple.com']);

  const wifi = roundtrip({ wifi_ssid: ['sanzhixiaoxiong'], server: 'dns_direct' });
  assert.deepEqual(wifi.wifi_ssid, ['sanzhixiaoxiong']);

  const port = roundtrip({ port: 123, server: 'dns_direct' });
  assert.equal(port.port, 123);
  assert.equal(typeof port.port, 'number');
});

test('predefined roundtrip drops an empty server and keeps rcode', () => {
  assert.deepEqual(roundtrip(TEMPLATE_RULES[0]), {
    domain_keyword: ['_dns-sd._udp'],
    action: 'predefined',
    rcode: 'NXDOMAIN',
  });
});

test('switching reject and predefined clears the other result keys', () => {
  const predefined = createDnsRuleDraft({
    domain_keyword: ['stun.'],
    action: 'predefined',
    rcode: 'NXDOMAIN',
    server: 'dns_direct',
  });
  const rejected = selectDnsResultMode(predefined, 'reject');
  assert.deepEqual(applyDnsRuleDraft(rejected), {
    domain_keyword: ['stun.'],
    action: 'reject',
  });

  const back = selectDnsResultMode(rejected, 'predefined');
  assert.equal(dnsRuleDraftError(back), '需要选择 rcode');
  back.rcode = 'REFUSED';
  assert.deepEqual(applyDnsRuleDraft(back), {
    domain_keyword: ['stun.'],
    action: 'predefined',
    rcode: 'REFUSED',
  });

  const server = selectDnsResultMode(back, 'server');
  server.server = '';
  assert.equal(dnsRuleDraftError(server), '需要选择 DNS 服务器');
  assert.deepEqual(applyDnsRuleDraft(server), { domain_keyword: ['stun.'] });
  assert.equal(applyDnsRuleDraft(server).server, undefined);
  assert.equal(applyDnsRuleDraft(server).action, undefined);
  assert.equal(applyDnsRuleDraft(server).rcode, undefined);
});

test('form fields override the same keys in other json', () => {
  const draft = createDnsRuleDraft({
    clash_mode: 'direct',
    server: 'dns_direct',
    rewrite_ttl: 60,
  });
  draft.otherText = JSON.stringify({
    rewrite_ttl: 60,
    server: 'from-other',
    clash_mode: 'global',
    answer: ['example'],
  });
  assert.deepEqual(applyDnsRuleDraft(draft), {
    clash_mode: 'direct',
    server: 'dns_direct',
    rewrite_ttl: 60,
    answer: ['example'],
  });
});

test('unknown rule fields and logical rules stay intact', () => {
  const logical = {
    type: 'logical',
    mode: 'or',
    rules: [{ domain: ['a.com'] }],
    server: 'dns_direct',
  };
  assert.deepEqual(roundtrip(logical), logical);
  const logicalSummary = summarizeDnsRule(logical);
  assert.equal(logicalSummary.resultKind, 'server');
  assert.equal(logicalSummary.resultText, 'dns_direct');

  const routeAction = createDnsRuleDraft({
    domain_suffix: ['a.com'],
    action: 'route',
    server: 'dns_direct',
  });
  assert.equal(routeAction.resultMode, 'server');
  assert.equal(applyDnsRuleDraft(routeAction).action, 'route');

  const routeOpts = createDnsRuleDraft({
    domain_suffix: ['a.com'],
    action: 'route-options',
    disable_cache: true,
  });
  assert.equal(routeOpts.resultMode, 'route-options');
  assert.deepEqual(applyDnsRuleDraft(routeOpts), {
    domain_suffix: ['a.com'],
    action: 'route-options',
    disable_cache: true,
  });

  const newLogical = createNewLogicalDnsRuleDraft('dns_direct');
  assert.equal(dnsRuleDraftError(newLogical), '');
  assert.equal(applyDnsRuleDraft(newLogical).type, 'logical');

  const broken = createDnsRuleDraft(logical);
  broken.rawText = '{';
  assert.equal(dnsRuleDraftError(broken), 'JSON 不合法');

  const draft = createDnsRuleDraft({ server: 'dns_direct', rewrite_ttl: 30 });
  draft.otherText = '[]';
  assert.equal(dnsRuleDraftError(draft), '其他字段必须是 JSON 对象');
  draft.otherText = '{';
  assert.equal(dnsRuleDraftError(draft), '其他字段 JSON 不合法');
});

test('new rule starts with an empty rule set and prefers final', () => {
  const dns = { final: 'dns_direct', servers: [{ tag: 'dns_proxy' }] };
  assert.equal(preferredDnsServer(dns), 'dns_direct');
  const draft = createNewDnsRuleDraft(preferredDnsServer(dns));
  assert.equal(draft.server, 'dns_direct');
  assert.equal(draft.conditions[0].field, 'rule_set');
  assert.equal(dnsRuleDraftWarning(draft), '没有匹配条件，会命中全部查询');
  assert.deepEqual(applyDnsRuleDraft(draft), { server: 'dns_direct' });
  assert.equal(preferredDnsServer({ servers: [{ tag: 'dns_proxy' }] }), '');
});

test('server draft omits empty detour and resolver and preserves unknown fields', () => {
  const source = {
    tag: 'dns_direct',
    type: 'https',
    server: 'doh.pub',
    domain_resolver: 'dns_resolver',
    path: '/dns-query',
    tls: { enabled: true },
  };
  const saved = applyServerDraft(createServerDraft(source));
  assert.deepEqual(saved, source);
  assert.equal(saved.detour, undefined);

  const cleared = createServerDraft(source);
  cleared.detour = '';
  cleared.domainResolver = '';
  cleared.otherText = JSON.stringify({ tag: 'other', path: '/dns-query', detour: 'hidden' });
  assert.deepEqual(applyServerDraft(cleared), {
    tag: 'dns_direct',
    type: 'https',
    server: 'doh.pub',
    path: '/dns-query',
  });

  const blank = createServerDraft({ tag: '   ', type: 'https', server: '1.1.1.1' });
  assert.equal(serverDraftError(blank), '标签不能为空');

  const missingHost = createServerDraft({ tag: 'dns_doh', type: 'https', server: '' });
  assert.ok(serverDraftError(missingHost).includes('server'));

  const objResolver = {
    tag: 'dns_doh',
    type: 'https',
    server: 'dns.alidns.com',
    domain_resolver: { server: 'dns_resolver', strategy: 'ipv4_only' },
  };
  const objDraft = createServerDraft(objResolver);
  assert.equal(objDraft.domainResolver, 'dns_resolver');
  assert.deepEqual(applyServerDraft(objDraft), objResolver);
  assert.equal(resolverIssue(objResolver, ['dns_doh', 'dns_resolver']), '');
});

test('new server defaults to https without a detour and avoids tag collisions', () => {
  const draft = createNewServerDraft(['dns_1']);
  assert.equal(draft.tag, 'dns_2');
  assert.equal(draft.type, 'https');
  assert.equal(draft.server, '1.1.1.1');
  assert.equal(draft.detour, '');
  assert.equal(applyServerDraft(draft).detour, undefined);

  const collided = createNewServerDraft(['dns_2']);
  assert.equal(collided.tag, 'dns_3');
  assert.deepEqual(applyServerDraft(createServerDraft({ tag: 'dns_local', type: 'dhcp' })), {
    tag: 'dns_local',
    type: 'dhcp',
  });
});

test('switching to fakeip or local clears default server address and omits it on apply', () => {
  const newDraft = createNewServerDraft(['dns_proxy']);
  assert.equal(newDraft.server, '1.1.1.1');

  const fakeipDraft = selectServerType(newDraft, 'fakeip');
  assert.equal(fakeipDraft.type, 'fakeip');
  assert.equal(fakeipDraft.server, '');
  assert.equal(fakeipDraft.serverPort, '');
  assert.equal(serverDraftError(fakeipDraft), '');
  assert.deepEqual(applyServerDraft(fakeipDraft), {
    tag: 'dns_2',
    type: 'fakeip',
  });

  const localDraft = selectServerType({ ...newDraft, serverPort: 'bad' }, 'local');
  assert.equal(localDraft.server, '');
  assert.equal(localDraft.serverPort, '');
  assert.equal(serverDraftError(localDraft), '');
  assert.deepEqual(applyServerDraft(localDraft), {
    tag: 'dns_2',
    type: 'local',
  });

  const backToHttps = selectServerType(fakeipDraft, 'https');
  assert.equal(backToHttps.server, '');
  assert.ok(serverDraftError(backToHttps).includes('server'));

  // Legacy broken fakeip/local servers with server/server_port are sanitized on draft/apply.
  const legacyFakeip = createServerDraft({
    tag: 'dns_fakeip',
    type: 'fakeip',
    server: '1.1.1.1',
    server_port: 53,
    inet4_range: '198.18.0.0/15',
  });
  assert.equal(legacyFakeip.server, '');
  assert.equal(legacyFakeip.serverPort, '');
  assert.deepEqual(applyServerDraft(legacyFakeip), {
    tag: 'dns_fakeip',
    type: 'fakeip',
    inet4_range: '198.18.0.0/15',
  });

  // Even if caller mutates draft.server directly, applyServerDraft strips it for non-address types.
  assert.deepEqual(
    applyServerDraft({
      ...createNewServerDraft([]),
      tag: 'dns_local',
      type: 'local',
      server: '1.1.1.1',
      serverPort: '53',
    }),
    {
      tag: 'dns_local',
      type: 'local',
    },
  );
  assert.equal(serverUsesAddress('https'), true);
  assert.equal(serverUsesAddress('fakeip'), false);
  assert.equal(serverUsesAddress('local'), false);
});

test('final strategy and flags do not drop servers or rules', () => {
  const dns = {
    servers: [{ tag: 'dns_direct', type: 'https', server: 'doh.pub' }],
    rules: [{ clash_mode: 'direct', server: 'dns_direct' }],
    final: 'dns_direct',
    strategy: 'ipv4_only',
    disable_cache: false,
  };
  const strategy = withDnsStrategy(dns, 'ipv6_only');
  assert.equal(strategy.strategy, 'ipv6_only');
  assert.equal(strategy.final, 'dns_direct');
  assert.equal(strategy.disable_cache, false);
  assert.deepEqual(strategy.servers, dns.servers);
  assert.deepEqual(strategy.rules, dns.rules);

  const flagged = withDnsFlag(dns, 'reverse_mapping', true);
  assert.equal(flagged.reverse_mapping, true);
  assert.equal(flagged.disable_cache, false);
  assert.deepEqual(flagged.servers, dns.servers);
  assert.equal(withDnsFlag(dns, 'disable_cache', false).disable_cache, false);
  assert.equal(withDnsFlag(dns, 'independent_cache', true).independent_cache, undefined);
  assert.equal(withDnsFlag(dns, 'nope', true).nope, undefined);

  const cleared = withDnsFinal(withDnsStrategy(dns, ''), '');
  assert.equal(cleared.final, undefined);
  assert.equal(cleared.strategy, undefined);
  assert.deepEqual(cleared.rules, dns.rules);

  const moved = withDnsRules(
    { ...dns, rules: [{ server: 'a' }, { server: 'b' }] },
    reorderRule([{ server: 'a' }, { server: 'b' }], 0, 1),
  );
  assert.deepEqual(moved.rules, [{ server: 'b' }, { server: 'a' }]);
  assert.deepEqual(moved.servers, dns.servers);
  assert.deepEqual(withDnsServers(dns, []).servers, []);
  assert.deepEqual(withDnsServers(dns, []).rules, dns.rules);

  const withExtras = withDnsCacheCapacity(withDnsClientSubnet(dns, '114.114.114.114'), '4096');
  assert.equal(withExtras.client_subnet, '114.114.114.114');
  assert.equal(withExtras.cache_capacity, 4096);
});

test('undefined server detour resolver and duplicate tags are reported', () => {
  assert.equal(missingTag('dns_ai', ['dns_direct']), 'dns_ai');
  assert.equal(missingTag('dns_direct', ['dns_direct']), '');
  assert.equal(missingTag('', ['dns_direct']), '');
  assert.equal(
    resolverIssue({ tag: 'dns_direct', domain_resolver: 'dns_direct' }, ['dns_direct']),
    'self',
  );
  assert.equal(
    resolverIssue({ tag: 'dns_direct', domain_resolver: 'missing' }, ['dns_direct']),
    'missing',
  );
  assert.equal(
    resolverIssue({ tag: 'dns_direct', domain_resolver: 'dns_resolver' }, [
      'dns_direct',
      'dns_resolver',
    ]),
    '',
  );
  assert.deepEqual(
    duplicateServerTags([{ tag: 'dns_direct' }, { tag: 'dns_direct' }, { tag: 'dns_proxy' }]),
    ['dns_direct'],
  );
});

test('validateDnsCacheCapacityInput and describeDnsServerDisplay normalize validation and display state', () => {
  assert.deepEqual(validateDnsCacheCapacityInput(''), { ok: true, value: null, error: '' });
  assert.deepEqual(validateDnsCacheCapacityInput(' 4096 '), {
    ok: true,
    value: 4096,
    error: '',
  });
  assert.equal(validateDnsCacheCapacityInput('-1').ok, false);
  assert.equal(validateDnsCacheCapacityInput('abc').ok, false);

  assert.deepEqual(
    describeDnsServerDisplay({
      type: 'https',
      server: '1.1.1.1',
      server_port: 8443,
      path: '/dns-query',
      domain_resolver: { server: 'dns_direct' },
    }),
    {
      serverType: 'https',
      usesAddress: true,
      invalidServerField: false,
      displayAddress: '1.1.1.1:8443/dns-query',
      domainResolverLabel: 'dns_direct',
    },
  );

  assert.deepEqual(
    describeDnsServerDisplay({
      type: 'fakeip',
      inet4_range: '198.18.0.0/15',
      server: '1.1.1.1',
    }),
    {
      serverType: 'fakeip',
      usesAddress: false,
      invalidServerField: true,
      displayAddress: '198.18.0.0/15',
      domainResolverLabel: '',
    },
  );
});
