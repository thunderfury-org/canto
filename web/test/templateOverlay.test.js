import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DNS_OVERRIDE_SCALARS,
  READONLY_INHERITED_SUBTABS,
  ROUTE_OVERRIDE_SCALARS,
  WHOLE_OVERRIDE_MODULES,
  addOverlayDnsServer,
  addOverlayRule,
  baseTemplateOf,
  beginDnsScalarOverride,
  beginModuleOverride,
  beginRouteScalarOverride,
  buildDerivedDnsServerRows,
  buildDerivedRuleRows,
  canonicalJsonEqual,
  canonicalJsonKey,
  clearDnsScalarOverride,
  clearDnsServerPatch,
  clearModuleOverride,
  clearRouteScalarOverride,
  clearStaleDnsServerOverlays,
  clearStaleSuppressions,
  computeDnsServerPatch,
  countDerivedTemplates,
  defaultDerivedName,
  findDerivedTemplates,
  findStaleDnsServerOverlays,
  findStaleSuppressions,
  getOverlayRuleList,
  isBaseDnsServerPatched,
  isBaseDnsServerSuppressed,
  isBaseRuleSuppressed,
  isDerivedTemplate,
  isDnsScalarOverridden,
  isModuleOverridden,
  isReadOnlyInheritedSubTab,
  isRouteScalarOverridden,
  mergeDnsServerPatch,
  moveOverlayRule,
  normalizeOverlay,
  overriddenModuleMap,
  readDnsOverlay,
  readRouteOverlay,
  removeOverlayDnsServer,
  removeOverlayRule,
  reorderOverlayRule,
  replaceOverlayDnsServer,
  replaceOverlayRule,
  resolveEffectiveDns,
  resolveEffectiveRoute,
  setDnsScalarOverride,
  setDnsServerPatch,
  setModuleOverride,
  setRouteScalarOverride,
  suppressBaseDnsServer,
  suppressBaseRule,
  synthesizeTemplateContent,
  unsuppressBaseDnsServer,
  unsuppressBaseRule,
  validateDerivedDnsServerTag,
} from '../src/data/templateOverlay.js';

const baseContent = {
  log: { level: 'warn', timestamp: true },
  experimental: { clash_api: { external_controller: '127.0.0.1:9090' } },
  ntp: { enabled: true, server: 'time.apple.com' },
  certificate: { store: 'system' },
  services: [{ type: 'resolved', tag: 'dns-svc' }],
  inbounds: [{ type: 'tun', tag: 'tun-in' }],
  endpoints: [{ type: 'tailscale', tag: 'ts-ep' }],
  node_groups: [{ type: 'urltest', tag: '香港节点', outbounds: ['{hk}'] }],
  policy_groups: [
    { type: 'direct', tag: '直连' },
    { type: 'selector', tag: '默认', outbounds: ['香港节点', '直连'] },
  ],
  route: { final: '默认', rules: [{ protocol: 'dns', action: 'hijack-dns' }] },
};

test('WHOLE_OVERRIDE_MODULES matches sing-box whole-override set', () => {
  assert.deepEqual(WHOLE_OVERRIDE_MODULES, [
    'inbounds',
    'endpoints',
    'log',
    'experimental',
    'ntp',
    'certificate',
    'services',
  ]);
});

test('synthesizeTemplateContent inherits base modules and replaces overridden modules including empty arrays', () => {
  let overlay = normalizeOverlay(null);
  assert.deepEqual(overlay, { modules: {} });
  assert.equal(isModuleOverridden(overlay, 'inbounds'), false);

  overlay = setModuleOverride(overlay, 'inbounds', []);
  overlay = setModuleOverride(overlay, 'endpoints', []);
  overlay = setModuleOverride(overlay, 'log', { level: 'debug' });
  overlay = setModuleOverride(overlay, 'ntp', null);

  assert.equal(isModuleOverridden(overlay, 'inbounds'), true);
  assert.equal(isModuleOverridden(overlay, 'experimental'), false);

  const synthesized = synthesizeTemplateContent(baseContent, overlay);
  assert.deepEqual(synthesized.inbounds, []);
  assert.deepEqual(synthesized.endpoints, []);
  assert.deepEqual(synthesized.log, { level: 'debug' });
  assert.equal(Object.hasOwn(synthesized, 'ntp'), false);
  // Inherited modules remain untouched
  assert.deepEqual(synthesized.experimental, baseContent.experimental);
  assert.deepEqual(synthesized.route, baseContent.route);
  assert.deepEqual(synthesized.node_groups, baseContent.node_groups);

  // Restoring inheritance removes override so module follows base again
  overlay = clearModuleOverride(overlay, 'log');
  overlay = clearModuleOverride(overlay, 'ntp');
  assert.equal(isModuleOverridden(overlay, 'log'), false);
  const afterRestore = synthesizeTemplateContent(baseContent, overlay);
  assert.deepEqual(afterRestore.log, baseContent.log);
  assert.deepEqual(afterRestore.ntp, baseContent.ntp);
});

test('beginModuleOverride seeds from base or default empty module value', () => {
  const ov1 = beginModuleOverride({ modules: {} }, baseContent, 'inbounds');
  assert.deepEqual(ov1.modules.inbounds, [{ type: 'tun', tag: 'tun-in' }]);
  // Must be deep clone
  ov1.modules.inbounds[0].tag = 'changed';
  assert.equal(baseContent.inbounds[0].tag, 'tun-in');

  const ov2 = beginModuleOverride({ modules: {} }, {}, 'inbounds');
  assert.deepEqual(ov2.modules.inbounds, []);

  const ov3 = beginModuleOverride({ modules: {} }, {}, 'certificate');
  assert.deepEqual(ov3.modules.certificate, {});

  assert.throws(() => beginModuleOverride({ modules: {} }, baseContent, 'route'));
});

test('relationship helpers identify base and derived templates', () => {
  const templates = [
    { id: 'tpl_base', name: '通用基础模板' },
    { id: 'tpl_openwrt', name: 'OpenWrt', baseTemplateId: 'tpl_base' },
    { id: 'tpl_mac', name: 'macOS', baseTemplateId: 'tpl_base' },
    { id: 'tpl_other', name: '独立模板', baseTemplateId: null },
  ];

  assert.equal(isDerivedTemplate(templates[0]), false);
  assert.equal(isDerivedTemplate(templates[1]), true);
  assert.equal(isDerivedTemplate(templates[3]), false);

  assert.equal(baseTemplateOf(templates[1], templates)?.id, 'tpl_base');
  assert.equal(baseTemplateOf(templates[0], templates), null);

  assert.deepEqual(
    findDerivedTemplates('tpl_base', templates).map((t) => t.id),
    ['tpl_openwrt', 'tpl_mac'],
  );
  assert.equal(countDerivedTemplates('tpl_base', templates), 2);
  assert.equal(countDerivedTemplates('tpl_openwrt', templates), 0);
  assert.equal(defaultDerivedName(templates[0]), '通用基础模板 (派生)');

  assert.deepEqual(READONLY_INHERITED_SUBTABS, ['node_groups', 'policy_groups', 'rule_sets']);
  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'node_groups'), true);
  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'policy_groups'), true);
  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'rule_sets'), true);
  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'route'), false);
  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'dns'), false);
  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'inbounds'), false);
  assert.equal(isReadOnlyInheritedSubTab(templates[0], 'node_groups'), false);

  const flags = overriddenModuleMap({ modules: { inbounds: [], log: { level: 'debug' } } });
  assert.deepEqual(flags, {
    inbounds: true,
    endpoints: false,
    log: true,
    experimental: false,
    ntp: false,
    certificate: false,
    services: false,
  });
});

test('canonicalJsonKey and canonicalJsonEqual ignore nested object key order while preserving array order', () => {
  const left = {
    type: 'logical',
    mode: 'and',
    rules: [{ network: 'udp', port: 443 }, { domain_suffix: ['a.com', 'b.com'] }],
    action: 'reject',
  };
  const right = {
    action: 'reject',
    rules: [{ port: 443, network: 'udp' }, { domain_suffix: ['a.com', 'b.com'] }],
    mode: 'and',
    type: 'logical',
  };
  const reorderedArray = {
    action: 'reject',
    rules: [{ domain_suffix: ['a.com', 'b.com'] }, { port: 443, network: 'udp' }],
    mode: 'and',
    type: 'logical',
  };

  assert.equal(canonicalJsonKey(left), canonicalJsonKey(right));
  assert.equal(canonicalJsonEqual(left, right), true);
  assert.equal(canonicalJsonEqual(left, reorderedArray), false);
});

test('route scalar overrides support begin, set, null-removal, clear, and preserve other overlay sections', () => {
  assert.deepEqual(ROUTE_OVERRIDE_SCALARS, [
    'final',
    'default_domain_resolver',
    'auto_detect_interface',
  ]);
  const richBase = {
    ...baseContent,
    route: {
      final: '默认',
      default_domain_resolver: { server: 'dns_direct', client_subnet: '114.114.114.114' },
      auto_detect_interface: true,
      rules: [{ action: 'sniff' }],
    },
  };

  let ov = normalizeOverlay({
    route: { scalars: {}, rules: { prepend: [], append: [], suppress: [] } },
    dns: {},
  });
  assert.deepEqual(ov, { modules: {} });

  ov = setModuleOverride(ov, 'inbounds', []);
  ov = beginRouteScalarOverride(ov, richBase, 'final');
  ov = beginRouteScalarOverride(ov, richBase, 'default_domain_resolver');
  ov = beginRouteScalarOverride(ov, richBase, 'auto_detect_interface');
  assert.equal(isRouteScalarOverridden(ov, 'final'), true);
  assert.equal(readRouteOverlay(ov).scalars.final, '默认');

  ov = setRouteScalarOverride(ov, 'final', '直连');
  ov = setRouteScalarOverride(ov, 'default_domain_resolver', null);
  ov = setRouteScalarOverride(ov, 'auto_detect_interface', false);

  const synthesized = synthesizeTemplateContent(richBase, ov);
  assert.equal(synthesized.route.final, '直连');
  assert.equal(Object.hasOwn(synthesized.route, 'default_domain_resolver'), false);
  assert.equal(synthesized.route.auto_detect_interface, false);
  assert.deepEqual(synthesized.inbounds, []);

  ov = clearRouteScalarOverride(ov, 'default_domain_resolver');
  ov = clearModuleOverride(ov, 'inbounds');
  assert.equal(isRouteScalarOverridden(ov, 'default_domain_resolver'), false);
  const restored = synthesizeTemplateContent(richBase, ov);
  assert.deepEqual(restored.route.default_domain_resolver, richBase.route.default_domain_resolver);
  assert.equal(restored.route.final, '直连');
  assert.deepEqual(restored.inbounds, richBase.inbounds);
});

test('route and dns rule list triplets synthesize prepend + unsuppressed base + append and survive base reordering', () => {
  const richBase = {
    ...baseContent,
    dns: {
      servers: [{ tag: 'dns_direct', type: 'local' }],
      rules: [
        { domain_keyword: ['stun.'], server: 'dns_direct' },
        { rule_set: ['cn'], server: 'dns_direct' },
      ],
    },
    route: {
      final: '默认',
      rules: [
        { action: 'sniff' },
        { protocol: 'dns', action: 'hijack-dns' },
        { rule_set: ['cn'], outbound: '直连' },
      ],
    },
  };

  let ov = normalizeOverlay(null);
  ov = addOverlayRule(ov, 'route', 'prepend', { wifi_ssid: ['Home'], outbound: '直连' });
  ov = addOverlayRule(ov, 'route', 'prepend', { clash_mode: 'direct', outbound: '直连' });
  ov = moveOverlayRule(ov, 'route', 'prepend', 1, -1);
  ov = addOverlayRule(ov, 'route', 'append', { ip_is_private: true, outbound: '直连' });
  ov = replaceOverlayRule(ov, 'route', 'append', 0, { ip_is_private: true, outbound: '默认' });
  ov = suppressBaseRule(ov, 'route', { action: 'hijack-dns', protocol: 'dns' });

  ov = addOverlayRule(ov, 'dns', 'prepend', { clash_mode: 'global', server: 'dns_direct' });
  ov = addOverlayRule(ov, 'dns', 'append', { domain_suffix: ['lan'], server: 'dns_direct' });
  ov = suppressBaseRule(ov, 'dns', { server: 'dns_direct', domain_keyword: ['stun.'] });

  assert.equal(isBaseRuleSuppressed(ov, 'route', { protocol: 'dns', action: 'hijack-dns' }), true);
  assert.equal(
    isBaseRuleSuppressed(ov, 'dns', { domain_keyword: ['stun.'], server: 'dns_direct' }),
    true,
  );

  const syn1 = synthesizeTemplateContent(richBase, ov);
  assert.deepEqual(syn1.route.rules, [
    { clash_mode: 'direct', outbound: '直连' },
    { wifi_ssid: ['Home'], outbound: '直连' },
    { action: 'sniff' },
    { rule_set: ['cn'], outbound: '直连' },
    { ip_is_private: true, outbound: '默认' },
  ]);
  assert.deepEqual(syn1.dns.rules, [
    { clash_mode: 'global', server: 'dns_direct' },
    { rule_set: ['cn'], server: 'dns_direct' },
    { domain_suffix: ['lan'], server: 'dns_direct' },
  ]);

  // Base reorders & inserts rules -> suppression remains locked onto hijack-dns, no index shift
  const reorderedBase = {
    ...richBase,
    route: {
      final: '默认',
      rules: [
        { inbound: ['tun-in'], action: 'sniff' },
        { rule_set: ['cn'], outbound: '直连' },
        { protocol: 'dns', action: 'hijack-dns' },
        { action: 'sniff' },
      ],
    },
  };
  const syn2 = synthesizeTemplateContent(reorderedBase, ov);
  assert.deepEqual(syn2.route.rules, [
    { clash_mode: 'direct', outbound: '直连' },
    { wifi_ssid: ['Home'], outbound: '直连' },
    { inbound: ['tun-in'], action: 'sniff' },
    { rule_set: ['cn'], outbound: '直连' },
    { action: 'sniff' },
    { ip_is_private: true, outbound: '默认' },
  ]);

  // Unsuppress / reorder / remove operations collapse cleanly back to empty overlay
  ov = reorderOverlayRule(ov, 'route', 'prepend', 0, 1);
  assert.equal(getOverlayRuleList(ov, 'route').prepend[0].wifi_ssid[0], 'Home');
  ov = removeOverlayRule(ov, 'route', 'prepend', 0);
  ov = unsuppressBaseRule(ov, 'route', { protocol: 'dns', action: 'hijack-dns' });
  assert.equal(isBaseRuleSuppressed(ov, 'route', { protocol: 'dns', action: 'hijack-dns' }), false);
  assert.equal(readDnsOverlay(ov).rules.suppress.length, 1);
});

test('stale suppressions are detected accurately and cleared into draft without disturbing valid suppressions', () => {
  const base = {
    route: {
      rules: [{ action: 'sniff' }, { protocol: 'dns', action: 'hijack-dns' }],
    },
    dns: {
      rules: [{ rule_set: ['cn'], server: 'dns_proxy' }],
    },
  };

  let ov = normalizeOverlay({
    route: {
      rules: {
        suppress: [
          { action: 'hijack-dns', protocol: 'dns' },
          { domain: ['gone.example'], outbound: '直连' },
        ],
      },
    },
    dns: {
      rules: {
        suppress: [{ domain_keyword: ['stun.'], server: 'dns_direct' }],
      },
    },
  });

  const staleRoute = findStaleSuppressions(ov, 'route', base);
  assert.deepEqual(staleRoute, [{ domain: ['gone.example'], outbound: '直连' }]);
  const staleDns = findStaleSuppressions(ov, 'dns', base);
  assert.deepEqual(staleDns, [{ domain_keyword: ['stun.'], server: 'dns_direct' }]);

  // Synthesis safely ignores stale suppressions while applying active ones
  const syn = synthesizeTemplateContent(base, ov);
  assert.deepEqual(syn.route.rules, [{ action: 'sniff' }]);
  assert.deepEqual(syn.dns.rules, [{ rule_set: ['cn'], server: 'dns_proxy' }]);

  ov = clearStaleSuppressions(ov, 'route', base);
  assert.deepEqual(findStaleSuppressions(ov, 'route', base), []);
  assert.equal(isBaseRuleSuppressed(ov, 'route', { protocol: 'dns', action: 'hijack-dns' }), true);

  ov = clearStaleSuppressions(ov, 'dns', base);
  assert.deepEqual(findStaleSuppressions(ov, 'dns', base), []);
  assert.deepEqual(ov, {
    modules: {},
    route: {
      rules: {
        suppress: [{ action: 'hijack-dns', protocol: 'dns' }],
      },
    },
  });

  ov = unsuppressBaseRule(ov, 'route', { protocol: 'dns', action: 'hijack-dns' });
  assert.deepEqual(ov, { modules: {} });
});

test('resolveEffectiveRoute and buildDerivedRuleRows compute effective scalars and execution rows', () => {
  const sampleBase = {
    route: {
      final: '默认策略',
      default_domain_resolver: { server: 'dns_direct', strategy: 'prefer_ipv4' },
      auto_detect_interface: true,
      rules: [{ action: 'sniff' }, { action: 'sniff' }, { protocol: 'dns', action: 'hijack-dns' }],
    },
  };

  let ov = { modules: {} };
  ov = setRouteScalarOverride(ov, 'final', '直连');
  ov = setRouteScalarOverride(ov, 'default_domain_resolver', null);
  ov = setRouteScalarOverride(ov, 'auto_detect_interface', false);
  ov = addOverlayRule(ov, 'route', 'prepend', { wifi_ssid: ['Office'], outbound: '直连' });
  ov = suppressBaseRule(ov, 'route', { action: 'hijack-dns', protocol: 'dns' });
  ov = addOverlayRule(ov, 'route', 'append', { ip_is_private: true, outbound: '直连' });

  const eff = resolveEffectiveRoute(ov, sampleBase);
  assert.equal(eff.final, '直连');
  assert.equal(Object.hasOwn(eff, 'default_domain_resolver'), false);
  assert.equal(eff.auto_detect_interface, false);

  const rows = buildDerivedRuleRows(ov, sampleBase, 'route');
  assert.deepEqual(
    rows.map((r) => ({ zone: r.zone, execNumber: r.execNumber, suppressed: r.suppressed })),
    [
      { zone: 'prepend', execNumber: 1, suppressed: false },
      { zone: 'base', execNumber: 2, suppressed: false },
      { zone: 'base', execNumber: 3, suppressed: false },
      { zone: 'base', execNumber: null, suppressed: true },
      { zone: 'append', execNumber: 4, suppressed: false },
    ],
  );
  // Duplicate identical rules get distinct #1 / #2 deterministic keys
  assert.notEqual(rows[1].rowKey, rows[2].rowKey);
});

test('dns scalar overrides support begin, set, null-removal, clear, and resolveEffectiveDns', () => {
  assert.deepEqual(DNS_OVERRIDE_SCALARS, [
    'strategy',
    'final',
    'disable_cache',
    'disable_expire',
    'reverse_mapping',
    'client_subnet',
    'cache_capacity',
  ]);

  const richBase = {
    ...baseContent,
    dns: {
      strategy: 'prefer_ipv4',
      final: 'dns_proxy',
      disable_cache: false,
      disable_expire: false,
      reverse_mapping: true,
      client_subnet: '114.114.114.114/24',
      cache_capacity: 4096,
      servers: [
        { tag: 'dns_direct', type: 'local' },
        { tag: 'dns_proxy', type: 'https', server: '1.1.1.1' },
      ],
      rules: [{ rule_set: ['cn'], server: 'dns_direct' }],
    },
  };

  let ov = normalizeOverlay({
    dns: {
      scalars: {},
      servers: { suppress: [], patch: {}, add: [] },
      rules: { prepend: [], append: [], suppress: [] },
    },
  });
  assert.deepEqual(ov, { modules: {} });

  ov = beginDnsScalarOverride(ov, richBase, 'strategy');
  ov = beginDnsScalarOverride(ov, richBase, 'final');
  ov = beginDnsScalarOverride(ov, richBase, 'reverse_mapping');
  ov = beginDnsScalarOverride(ov, richBase, 'client_subnet');
  ov = beginDnsScalarOverride(ov, richBase, 'cache_capacity');

  assert.equal(isDnsScalarOverridden(ov, 'strategy'), true);
  assert.equal(isDnsScalarOverridden(ov, 'disable_cache'), false);
  assert.equal(readDnsOverlay(ov).scalars.cache_capacity, 4096);

  ov = setDnsScalarOverride(ov, 'strategy', 'ipv4_only');
  ov = setDnsScalarOverride(ov, 'final', 'dns_direct');
  ov = setDnsScalarOverride(ov, 'reverse_mapping', false);
  ov = setDnsScalarOverride(ov, 'client_subnet', null);
  ov = setDnsScalarOverride(ov, 'cache_capacity', 8192);

  const eff = resolveEffectiveDns(ov, richBase);
  assert.equal(eff.strategy, 'ipv4_only');
  assert.equal(eff.final, 'dns_direct');
  assert.equal(eff.reverse_mapping, false);
  assert.equal(Object.hasOwn(eff, 'client_subnet'), false);
  assert.equal(eff.cache_capacity, 8192);

  const syn = synthesizeTemplateContent(richBase, ov);
  assert.equal(syn.dns.strategy, 'ipv4_only');
  assert.equal(syn.dns.final, 'dns_direct');
  assert.equal(syn.dns.reverse_mapping, false);
  assert.equal(Object.hasOwn(syn.dns, 'client_subnet'), false);
  assert.equal(syn.dns.cache_capacity, 8192);

  // Restoring inheritance drops the override and tracks base changes again
  ov = clearDnsScalarOverride(ov, 'client_subnet');
  ov = clearDnsScalarOverride(ov, 'cache_capacity');
  assert.equal(isDnsScalarOverridden(ov, 'client_subnet'), false);
  const updatedBase = {
    ...richBase,
    dns: { ...richBase.dns, client_subnet: '223.5.5.5/32', cache_capacity: 2048 },
  };
  const synUpdated = synthesizeTemplateContent(updatedBase, ov);
  assert.equal(synUpdated.dns.client_subnet, '223.5.5.5/32');
  assert.equal(synUpdated.dns.cache_capacity, 2048);
  assert.equal(synUpdated.dns.strategy, 'ipv4_only');
});

test('dns.servers tag merge supports suppress, patch with null removal, add, tag collision check, and base evolution', () => {
  const richBase = {
    ...baseContent,
    dns: {
      strategy: 'prefer_ipv4',
      final: 'dns_proxy',
      servers: [
        { tag: 'dns_direct', type: 'udp', server: '223.5.5.5', detour: '直连' },
        { tag: 'dns_proxy', type: 'https', server: '1.1.1.1', path: '/dns-query', detour: '默认' },
        {
          tag: 'dns_fakeip',
          type: 'fakeip',
          inet4_range: '198.18.0.0/15',
          inet6_range: 'fc00::/18',
        },
      ],
      rules: [{ rule_set: ['cn'], server: 'dns_direct' }],
    },
  };

  // computeDnsServerPatch produces minimal diff with null for deleted keys and strips tag
  const patchedFakeip = { tag: 'dns_fakeip', type: 'fakeip', inet4_range: '198.19.0.0/16' };
  const diff = computeDnsServerPatch(richBase.dns.servers[2], patchedFakeip);
  assert.deepEqual(diff, {
    inet4_range: '198.19.0.0/16',
    inet6_range: null,
  });
  assert.deepEqual(
    computeDnsServerPatch(richBase.dns.servers[2], { ...richBase.dns.servers[2] }),
    {},
  );
  assert.deepEqual(mergeDnsServerPatch(richBase.dns.servers[2], diff), patchedFakeip);

  let ov = normalizeOverlay(null);
  ov = setDnsServerPatch(ov, 'dns_fakeip', diff);
  assert.equal(isBaseDnsServerPatched(ov, 'dns_fakeip'), true);

  // Unpatched base keys (e.g. server_port / new fields) track base template updates automatically
  ov = setDnsServerPatch(ov, 'dns_proxy', { server: '8.8.8.8', path: null });
  const evolvedBase = {
    ...richBase,
    dns: {
      ...richBase.dns,
      servers: [
        richBase.dns.servers[0],
        {
          tag: 'dns_proxy',
          type: 'https',
          server: '1.1.1.1',
          server_port: 8443,
          path: '/dns-query',
          detour: '默认',
        },
        richBase.dns.servers[2],
      ],
    },
  };

  // Suppressing a server removes any patch on that tag
  ov = setDnsServerPatch(ov, 'dns_direct', { server: '114.114.114.114' });
  ov = suppressBaseDnsServer(ov, 'dns_direct');
  assert.equal(isBaseDnsServerSuppressed(ov, 'dns_direct'), true);
  assert.equal(isBaseDnsServerPatched(ov, 'dns_direct'), false);

  // Tag validation: rejecting unsuppressed base collision, allowing suppressed base tag replacement
  assert.equal(validateDerivedDnsServerTag(ov, evolvedBase, 'dns_proxy').ok, false);
  assert.equal(validateDerivedDnsServerTag(ov, evolvedBase, 'dns_direct').ok, true);
  assert.equal(validateDerivedDnsServerTag(ov, evolvedBase, 'dns_local_custom').ok, true);

  ov = addOverlayDnsServer(ov, { tag: 'dns_direct', type: 'local' });
  ov = addOverlayDnsServer(ov, { tag: 'dns_local_custom', type: 'dhcp', interface: 'br-lan' });
  // Duplicate within add is rejected unless editing that exact add index
  assert.equal(validateDerivedDnsServerTag(ov, evolvedBase, 'dns_local_custom', -1).ok, false);
  assert.equal(validateDerivedDnsServerTag(ov, evolvedBase, 'dns_local_custom', 1).ok, true);

  const syn = synthesizeTemplateContent(evolvedBase, ov);
  assert.deepEqual(syn.dns.servers, [
    {
      tag: 'dns_proxy',
      type: 'https',
      server: '8.8.8.8',
      server_port: 8443,
      detour: '默认',
    },
    { tag: 'dns_fakeip', type: 'fakeip', inet4_range: '198.19.0.0/16' },
    { tag: 'dns_direct', type: 'local' },
    { tag: 'dns_local_custom', type: 'dhcp', interface: 'br-lan' },
  ]);

  // buildDerivedDnsServerRows and resolveEffectiveDns expose status & effective servers
  const rows = buildDerivedDnsServerRows(ov, evolvedBase);
  assert.deepEqual(
    rows.map((r) => ({ tag: r.server.tag, status: r.status, zone: r.zone })),
    [
      { tag: 'dns_direct', status: 'suppressed', zone: 'base' },
      { tag: 'dns_proxy', status: 'patched', zone: 'base' },
      { tag: 'dns_fakeip', status: 'patched', zone: 'base' },
      { tag: 'dns_direct', status: 'added', zone: 'add' },
      { tag: 'dns_local_custom', status: 'added', zone: 'add' },
    ],
  );
  assert.deepEqual(
    resolveEffectiveDns(ov, evolvedBase).servers.map((s) => s.tag),
    ['dns_proxy', 'dns_fakeip', 'dns_direct', 'dns_local_custom'],
  );

  // Replace / remove added, clear patch, unsuppress -> collapses cleanly
  ov = replaceOverlayDnsServer(ov, 1, { tag: 'dns_local_custom', type: 'dhcp', interface: 'eth0' });
  assert.equal(readDnsOverlay(ov).servers.add[1].interface, 'eth0');
  ov = removeOverlayDnsServer(ov, 0);
  ov = removeOverlayDnsServer(ov, 0);
  ov = clearDnsServerPatch(ov, 'dns_fakeip');
  ov = clearDnsServerPatch(ov, 'dns_proxy');
  ov = unsuppressBaseDnsServer(ov, 'dns_direct');
  assert.deepEqual(ov, { modules: {} });
});

test('stale dns server suppress/patch entries are detected and cleared cleanly', () => {
  const base = {
    dns: {
      servers: [{ tag: 'dns_direct', type: 'local' }],
    },
  };
  let ov = normalizeOverlay({
    dns: {
      servers: {
        suppress: ['dns_direct', 'gone_sup'],
        patch: {
          gone_patch: { server: '9.9.9.9' },
        },
        add: [{ tag: 'dns_new', type: 'local' }],
      },
    },
  });

  assert.deepEqual(findStaleDnsServerOverlays(ov, base), {
    suppress: ['gone_sup'],
    patch: ['gone_patch'],
  });
  ov = clearStaleDnsServerOverlays(ov, base);
  assert.deepEqual(findStaleDnsServerOverlays(ov, base), { suppress: [], patch: [] });
  assert.deepEqual(ov, {
    modules: {},
    dns: {
      servers: {
        suppress: ['dns_direct'],
        add: [{ tag: 'dns_new', type: 'local' }],
      },
    },
  });
});
