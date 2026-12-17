import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  addNodeGroup,
  addPolicyGroup,
  allRemoteRuleSetsOmitHttpClient,
  collidingRuleTags,
  collectRuleSourceImpacts,
  definedRuleTags,
  defaultRuleSourceDetour,
  displayPattern,
  finalRuleTag,
  ruleSourceDetour,
  writeRuleSourceDetour,
  isRuleTagSelected,
  matchNodeTags,
  normalizeTemplateContent,
  parseInlineRuleSetJson,
  referencedRuleTags,
  removeRuleSourceTag,
  setRuleSourceType,
  toggleRuleSourceTag,
  updateRuleSourceField,
  writeNodeGroupPattern,
  moveNodeGroup,
  moveUserPolicyGroup,
  findProfilesUsingTemplate,
  findPolicyGroupsUsingNodeGroup,
  findReferencesToOutbound,
  findRulesUsingPolicyGroup,
  findRulesUsingInbound,
  findRulesUsingDnsServer,
  validateNodeGroupRegex,
  validateTemplateContentLocal,
  updateNodeGroupField,
  updatePolicyGroupField,
  removePolicyGroup,
  NODE_GROUP_REGEX_PRESETS,
} from '../src/data/templateDocument.js';

test('normalize does not silently synthesize direct and preserves explicit fields', () => {
  const input = {
    policy_groups: [{ tag: '默认策略', type: 'selector', outbounds: ['直连'] }],
    dns: { servers: [{ tag: 'dns_direct', type: 'local' }] },
  };
  const once = normalizeTemplateContent(input);
  const twice = normalizeTemplateContent(once);

  assert.deepEqual(once.policy_groups, [
    { tag: '默认策略', type: 'selector', outbounds: ['直连'] },
  ]);
  assert.deepEqual(once.dns, input.dns);
  assert.deepEqual(twice, once);
});

test('normalize keeps an existing direct tag and does not rewrite placeholders', () => {
  const input = {
    policy_groups: [{ tag: 'direct', type: 'direct' }],
    node_groups: [{ tag: '香港节点', type: 'urltest', outbounds: ['{(?i)(港|hk)}', '{.*}'] }],
    rule_sets: [{ tag: ['cn'] }],
  };
  const next = normalizeTemplateContent(input);

  assert.equal(next.policy_groups.filter((group) => group.type === 'direct').length, 1);
  assert.equal(next.policy_groups[0].tag, 'direct');
  assert.deepEqual(next.node_groups[0].outbounds, ['{(?i)(港|hk)}', '{.*}']);
  assert.deepEqual(next.rule_sets, input.rule_sets);
});

test('display reads only the first placeholder and hides a leading flag', () => {
  assert.equal(displayPattern(['{(?i)(港|hk)}', '{.*}']), '(港|hk)');
  assert.equal(displayPattern(['{.*}']), '.*');
  assert.equal(displayPattern(['{My-}']), 'My-');
  assert.equal(displayPattern([]), '');
  assert.equal(displayPattern(undefined), '');
});

test('writing a pattern collapses to one entry and does not store (?i)', () => {
  const input = {
    node_groups: [
      { tag: '香港节点', type: 'urltest', outbounds: ['{(?i)(港|hk)}', '{.*}'] },
      { tag: 'ALL', type: 'urltest', outbounds: ['{.*}'] },
    ],
  };
  const next = writeNodeGroupPattern(input, 0, '(?i)(港|hk)');

  assert.deepEqual(next.node_groups[0].outbounds, ['{(港|hk)}']);
  assert.deepEqual(next.node_groups[1].outbounds, ['{.*}']);
  assert.deepEqual(input.node_groups[0].outbounds, ['{(?i)(港|hk)}', '{.*}']);
  assert.deepEqual(writeNodeGroupPattern(input, 1, '.*').node_groups[1].outbounds, ['{.*}']);
  assert.deepEqual(writeNodeGroupPattern(input, 0, '  ').node_groups[0].outbounds, []);
  assert.deepEqual(writeNodeGroupPattern(input, 0, '{My-}').node_groups[0].outbounds, ['{My-}']);
});

test('matchNodeTags rejects Rust-incompatible lookaround/backreferences and invalid regex', () => {
  assert.deepEqual(matchNodeTags('hk', ['HK-1', 'jp', 'HK-1']), {
    ok: true,
    error: '',
    tags: ['HK-1'],
  });
  assert.deepEqual(matchNodeTags('{(?i)hk}', ['HK']), { ok: true, error: '', tags: ['HK'] });
  assert.deepEqual(matchNodeTags('.*', ['a', 'b', 'a']), {
    ok: true,
    error: '',
    tags: ['a', 'b'],
  });
  assert.deepEqual(matchNodeTags('', ['a']), { ok: true, error: '', tags: [] });
  assert.equal(matchNodeTags('(?', ['foo(', 'a']).ok, false);
  assert.equal(matchNodeTags('^(?!.*官网).*', ['HK-1']).ok, false);
  assert.equal(validateNodeGroupRegex('(?=.*hk)').length > 0, true);
  assert.equal(validateNodeGroupRegex('(a)\\1').length > 0, true);
});

test('final rule tags ignore a bare stored name when a prefix is set', () => {
  const source = { tag_prefix: 'geosite-', tag: 'cn' };
  assert.equal(finalRuleTag('geosite-', 'cn'), 'geosite-cn');
  assert.equal(finalRuleTag('geosite-', 'geosite-cn'), 'geosite-cn');
  assert.equal(finalRuleTag('', 'cn'), 'cn');
  assert.equal(isRuleTagSelected(source, 'cn'), false);
  assert.equal(isRuleTagSelected({ tag_prefix: 'geosite-', tag: ['geosite-cn'] }, 'cn'), true);
});

test('toggle writes the final tag and does not touch route rules', () => {
  const input = {
    rule_sets: [{ tag_prefix: 'geosite-', tag: 'cn' }],
    route: { rules: [{ rule_set: ['cn'], outbound: '直连' }] },
  };
  const added = toggleRuleSourceTag(input, 0, 'cn');
  assert.deepEqual(added.rule_sets[0].tag, ['cn', 'geosite-cn']);
  assert.deepEqual(added.route, input.route);
  const removed = toggleRuleSourceTag(added, 0, 'cn');
  assert.deepEqual(removed.rule_sets[0].tag, ['cn']);
  assert.deepEqual(removeRuleSourceTag(added, 0, 'cn').rule_sets[0].tag, ['geosite-cn']);
});

test('collisions count a second copy and references recurse into logical rules', () => {
  const content = {
    rule_sets: [{ tag: ['geosite-cn', 'geosite-cn'] }, { tag: 'geoip-cn' }],
    route: {
      rules: [
        { rule_set: ['geosite-cn', 'missing'], outbound: '直连' },
        { type: 'logical', mode: 'and', rules: [{ rule_set: ['nested'] }], outbound: '直连' },
      ],
    },
    dns: {
      rules: [
        { rule_set: 'geoip-cn', server: 'dns_direct' },
        {
          type: 'logical',
          mode: 'or',
          rules: [{ rule_set: ['dns-nested'] }],
          server: 'dns_direct',
        },
      ],
    },
  };
  assert.deepEqual(collidingRuleTags(content), ['geosite-cn']);
  assert.deepEqual(referencedRuleTags(content), [
    'geosite-cn',
    'missing',
    'nested',
    'geoip-cn',
    'dns-nested',
  ]);
  assert.deepEqual(definedRuleTags(content), ['geosite-cn', 'geoip-cn']);
});

test('rule source detour returns empty string when unset and deletes http_client when cleared', () => {
  assert.equal(ruleSourceDetour({}), '');
  assert.equal(ruleSourceDetour({ http_client: { detour: '  ' } }), '');
  const content = { rule_sets: [{ tag: ['cn'], http_client: { detour: 'ALL', extra: true } }] };
  const next = writeRuleSourceDetour(content, 0, '直连');
  assert.deepEqual(next.rule_sets[0].http_client, { detour: '直连' });
  const cleared = writeRuleSourceDetour(next, 0, '');
  assert.equal(Object.hasOwn(cleared.rule_sets[0], 'http_client'), false);
  assert.equal(
    defaultRuleSourceDetour({ policy_groups: [{ tag: '直连', type: 'direct' }] }),
    '直连',
  );
});

test('moveNodeGroup reorders node groups immutably and handles out of bounds', () => {
  const input = {
    node_groups: [{ tag: 'group-1' }, { tag: 'group-2' }, { tag: 'group-3' }],
  };

  const movedDown = moveNodeGroup(input, 0, 1);
  assert.deepEqual(
    movedDown.node_groups.map((g) => g.tag),
    ['group-2', 'group-1', 'group-3'],
  );
  assert.equal(input.node_groups[0].tag, 'group-1');

  const movedUp = moveNodeGroup(movedDown, 2, 0);
  assert.deepEqual(
    movedUp.node_groups.map((g) => g.tag),
    ['group-3', 'group-2', 'group-1'],
  );

  assert.deepEqual(moveNodeGroup(input, 0, 0), input);
  assert.deepEqual(moveNodeGroup(input, -1, 1), input);
  assert.deepEqual(moveNodeGroup(input, 0, 5), input);
  assert.deepEqual(moveNodeGroup({}, 0, 1), {});
});

test('NODE_GROUP_REGEX_PRESETS contains Rust-compatible regex patterns without banned terms', () => {
  assert.ok(NODE_GROUP_REGEX_PRESETS.length >= 6);
  for (const preset of NODE_GROUP_REGEX_PRESETS) {
    assert.notEqual(preset.label, '全部节点');
    const res = matchNodeTags(preset.pattern, ['HK-01', 'JP-01', 'SG-01', 'US-01']);
    assert.equal(res.ok, true);
    assert.equal(validateNodeGroupRegex(preset.pattern), '');
  }
});

test('moveUserPolicyGroup reorders user policy groups while preserving direct', () => {
  const input = {
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: 'group-1', type: 'selector' },
      { tag: 'group-2', type: 'selector' },
      { tag: 'group-3', type: 'selector' },
    ],
  };

  const movedDown = moveUserPolicyGroup(input, 0, 1);
  assert.deepEqual(
    movedDown.policy_groups.map((g) => g.tag),
    ['直连', 'group-2', 'group-1', 'group-3'],
  );
  assert.equal(input.policy_groups[1].tag, 'group-1');

  const movedUp = moveUserPolicyGroup(movedDown, 2, 0);
  assert.deepEqual(
    movedUp.policy_groups.map((g) => g.tag),
    ['直连', 'group-3', 'group-2', 'group-1'],
  );

  assert.deepEqual(moveUserPolicyGroup(input, 0, 0), input);
  assert.deepEqual(moveUserPolicyGroup(input, -1, 1), input);
  assert.deepEqual(moveUserPolicyGroup(input, 0, 5), input);
  assert.deepEqual(moveUserPolicyGroup({}, 0, 1), {});
});

test('updateNodeGroupField and updatePolicyGroupField clean up type-specific fields', () => {
  const ng = updateNodeGroupField(
    {
      node_groups: [
        {
          tag: 'HK',
          type: 'urltest',
          tolerance: 50,
          interval: '3m',
          url: 'https://cp.cloudflare.com',
          outbounds: ['{hk}'],
        },
      ],
    },
    0,
    { type: 'selector' },
  );
  assert.equal(ng.node_groups[0].type, 'selector');
  assert.equal(Object.hasOwn(ng.node_groups[0], 'tolerance'), false);
  assert.equal(Object.hasOwn(ng.node_groups[0], 'interval'), false);

  const pgCleared = updatePolicyGroupField(
    {
      policy_groups: [
        { tag: '直连', type: 'direct' },
        { tag: '默认', type: 'selector', outbounds: ['直连'], default: '直连' },
      ],
    },
    1,
    { default: '' },
  );
  assert.equal(Object.hasOwn(pgCleared.policy_groups[1], 'default'), false);

  const pgUrltest = updatePolicyGroupField(pgCleared, 1, {
    type: 'urltest',
    interval: '3m',
    tolerance: 50,
  });
  assert.equal(pgUrltest.policy_groups[1].type, 'urltest');
  assert.equal(pgUrltest.policy_groups[1].interval, '3m');

  const cantDeleteOnlyDirect = removePolicyGroup(
    { policy_groups: [{ tag: '直连', type: 'direct' }] },
    0,
  );
  assert.equal(cantDeleteOnlyDirect.policy_groups.length, 1);
});

test('findProfilesUsingTemplate locates referencing profiles correctly', () => {
  const profiles = [
    { id: 'p1', name: '订阅A', templateId: 'tpl-1' },
    { id: 'p2', name: '订阅B', templateId: 'tpl-2' },
    { id: 'p3', name: '订阅C', templateId: 'tpl-1' },
  ];
  assert.deepEqual(
    findProfilesUsingTemplate('tpl-1', profiles).map((p) => p.name),
    ['订阅A', '订阅C'],
  );
  assert.deepEqual(findProfilesUsingTemplate('tpl-3', profiles), []);
  assert.deepEqual(findProfilesUsingTemplate('', profiles), []);
  assert.deepEqual(findProfilesUsingTemplate('tpl-1', null), []);
});

test('findPolicyGroupsUsingNodeGroup and findReferencesToOutbound locate all references', () => {
  const content = {
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: '自动选择', type: 'urltest', outbounds: ['香港节点', '日本节点'] },
      { tag: '备用出站', type: 'selector', outbounds: ['美国节点', '香港节点', 'ts-ep'] },
    ],
    route: {
      final: 'ts-ep',
      rules: [{ ip_cidr: ['10.0.0.0/8'], outbound: '香港节点' }],
    },
    rule_sets: [{ tag: ['cn'], http_client: { detour: '香港节点' } }],
  };
  assert.deepEqual(findPolicyGroupsUsingNodeGroup('香港节点', content), ['自动选择', '备用出站']);
  assert.deepEqual(findReferencesToOutbound('ts-ep', content), [
    '出站策略组「备用出站」',
    '路由兜底默认出站 (route.final)',
  ]);
  assert.deepEqual(findReferencesToOutbound('香港节点', content), [
    '出站策略组「自动选择」',
    '出站策略组「备用出站」',
    '第 1 条分流规则',
    '规则源「cn」下载出站',
  ]);
});

test('findRulesUsingPolicyGroup delegates to findReferencesToOutbound including policy_groups', () => {
  const content = {
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: '备用出站', type: 'selector', outbounds: ['直连'] },
    ],
    route: {
      final: '节点选择',
      rules: [
        { rule_set: ['cn'], outbound: '直连' },
        { rule_set: ['proxy'], outbound: '节点选择' },
      ],
    },
    dns: {
      servers: [{ tag: 'remote', detour: '节点选择' }],
      rules: [{ rule_set: ['proxy'], server: 'dns_direct' }],
    },
    rule_sets: [{ name: 'Geo', tag: ['cn'], http_client: { detour: '节点选择' } }],
  };
  const refs = findRulesUsingPolicyGroup('节点选择', content);
  assert.deepEqual(refs, [
    '第 2 条分流规则',
    '路由兜底默认出站 (route.final)',
    'DNS 服务器「remote」的出站链路',
    '规则源「Geo」下载出站',
  ]);
  assert.deepEqual(findRulesUsingPolicyGroup('直连', content), [
    '出站策略组「备用出站」',
    '第 1 条分流规则',
  ]);
  assert.deepEqual(findRulesUsingPolicyGroup('未知策略', content), []);
});

test('findRulesUsingInbound finds matching route rules', () => {
  const content = {
    route: {
      rules: [
        { inbound: ['tproxy-in', 'tun-in'], outbound: '直连' },
        { inbound: 'mixed-in', outbound: '代理' },
        { rule_set: ['cn'], outbound: '直连' },
      ],
    },
  };
  assert.deepEqual(findRulesUsingInbound('tproxy-in', content), ['第 1 条分流规则']);
  assert.deepEqual(findRulesUsingInbound('mixed-in', content), ['第 2 条分流规则']);
  assert.deepEqual(findRulesUsingInbound('missing-in', content), []);
});

test('findRulesUsingDnsServer checks domain_resolver (string & object), dns.final, default_domain_resolver, and resolve rules', () => {
  const content = {
    dns: {
      final: 'local_dns',
      servers: [
        { tag: 'local_dns', type: 'local', detour: 'direct' },
        { tag: 'remote_dns', type: 'https', domain_resolver: 'local_dns' },
        { tag: 'obj_dns', type: 'https', domain_resolver: { server: 'local_dns' } },
      ],
      rules: [{ rule_set: ['cn'], server: 'local_dns' }],
    },
    route: {
      default_domain_resolver: { server: 'local_dns' },
      rules: [{ action: 'resolve', server: 'local_dns' }],
    },
  };
  assert.deepEqual(findRulesUsingDnsServer('local_dns', content), [
    '默认 DNS (dns.final)',
    '第 1 条 DNS 规则',
    'DNS 服务器「remote_dns」的上游解析器',
    'DNS 服务器「obj_dns」的上游解析器',
    '路由默认域名解析器 (default_domain_resolver)',
    '第 1 条路由分流规则 (resolve)',
  ]);
  assert.deepEqual(findRulesUsingDnsServer('remote_dns', content), []);
});

test('validateTemplateContentLocal catches collisions, missing direct, bad regex, and 1.14 removed fields', () => {
  const errors = validateTemplateContentLocal({
    inbounds: [{ tag: 'in-1', type: 'mixed', tls: { acme: {} } }],
    rule_sets: [{ tag: ['cn'], download_detour: 'direct' }],
    dns: {
      independent_cache: true,
      servers: [{ tag: 'd1', address: '1.1.1.1' }],
      rules: [{ domain: ['a.com'] }, { domain: ['b.com'], outbound: 'direct' }],
      final: 'missing',
    },
    route: {
      rules: [{ ip_is_private: true }, { action: 'resolve', server: 'missing_dns' }],
    },
    node_groups: [
      { tag: 'hk', type: 'urltest', outbounds: ['{^(?!bad).*}'] },
      { tag: 'empty-pat', type: 'urltest', outbounds: ['{}'] },
    ],
    policy_groups: [{ tag: 'hk', type: 'selector', outbounds: [] }],
  });
  assert.ok(errors.some((e) => e.includes('direct')));
  assert.ok(errors.some((e) => e.includes('tls.acme')));
  assert.ok(errors.some((e) => e.includes('download_detour')));
  assert.ok(errors.some((e) => e.includes('independent_cache')));
  assert.ok(errors.some((e) => e.includes('address')));
  assert.ok(errors.some((e) => e.includes('缺少目标服务器')));
  assert.ok(errors.some((e) => e.includes('outbound')));
  assert.ok(errors.some((e) => e.includes('缺少目标出站')));
  assert.ok(errors.some((e) => e.includes('missing_dns')));
  assert.ok(errors.some((e) => e.includes('不能为空')));
  assert.ok(errors.some((e) => e.includes('重名') || e.includes('冲突')));
});

test('addNodeGroup, addPolicyGroup, whitespace tolerance, and rule-set pure helpers work cleanly', () => {
  const base = {
    node_groups: [],
    policy_groups: [{ tag: '直连', type: 'direct' }],
    rule_sets: [
      {
        name: 'Geo',
        type: 'remote',
        tag: ['cn'],
        format: 'binary',
        url: 'https://example.com/{tag}.srs',
        update_interval: '1d',
        http_client: { detour: '直连' },
      },
    ],
    route: { rules: [{ rule_set: ['cn'], outbound: '直连' }] },
  };
  const addedNg = addNodeGroup(base);
  assert.equal(addedNg.node_groups.length, 1);
  assert.equal(addedNg.node_groups[0].type, 'urltest');

  const addedPg = addPolicyGroup(addedNg);
  assert.equal(addedPg.policy_groups.length, 2);
  assert.equal(addedPg.policy_groups[1].type, 'selector');

  const spacedTol = updateNodeGroupField(addedPg, 0, { tolerance: '   ' });
  assert.equal(Object.hasOwn(spacedTol.node_groups[0], 'tolerance'), false);

  assert.equal(allRemoteRuleSetsOmitHttpClient(base), false);
  const switchedLocal = setRuleSourceType(base, 0, 'local');
  assert.equal(switchedLocal.rule_sets[0].type, 'local');
  assert.equal(Object.hasOwn(switchedLocal.rule_sets[0], 'update_interval'), false);
  assert.equal(switchedLocal.rule_sets[0].tag, 'cn');

  const updatedRemote = updateRuleSourceField(base, 0, { format: 'source' });
  assert.equal(updatedRemote.rule_sets[0].url, 'https://example.com/{tag}.json');

  assert.equal(parseInlineRuleSetJson('[{"domain":["a.com"]}]').ok, true);
  assert.equal(parseInlineRuleSetJson('{').ok, false);
  assert.deepEqual(collectRuleSourceImpacts(['cn'], base), ['cn: 第 1 条路由规则']);
});

test('validateTemplateContentLocal treats empty dns server detour as unset and rejects whitespace or missing targets', () => {
  const withEmptyDetour = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [
        {
          tag: 'dns_direct',
          type: 'https',
          server: 'doh.pub',
          domain_resolver: 'dns_resolver',
          detour: '',
        },
        { tag: 'dns_resolver', type: 'udp', server: '223.5.5.5', detour: null },
      ],
    },
  };
  assert.deepEqual(validateTemplateContentLocal(withEmptyDetour), []);

  const withWhitespaceDetour = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [{ tag: 'dns_direct', type: 'local', detour: '   ' }],
    },
  };
  assert.ok(validateTemplateContentLocal(withWhitespaceDetour).some((e) => e.includes('detour')));

  const withMissingDetour = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [{ tag: 'dns_direct', type: 'local', detour: 'MISSING' }],
    },
  };
  assert.ok(validateTemplateContentLocal(withMissingDetour).some((e) => e.includes('MISSING')));
});

test('validateTemplateContentLocal allows empty server on non-route dns rules and rejects it on route rules', () => {
  const withEmptyServerPredefined = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [{ tag: 'dns_direct', type: 'local' }],
      rules: [
        {
          domain_keyword: ['_dns-sd._udp'],
          action: 'predefined',
          rcode: 'NXDOMAIN',
          server: '',
        },
        {
          domain: ['ads.example'],
          action: 'reject',
          server: null,
        },
      ],
    },
  };
  assert.deepEqual(validateTemplateContentLocal(withEmptyServerPredefined), []);

  const withEmptyServerRoute = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [{ tag: 'dns_direct', type: 'local' }],
      rules: [{ domain: ['example.com'], server: '' }],
    },
  };
  assert.ok(validateTemplateContentLocal(withEmptyServerRoute).some((e) => e.includes('server')));

  const withWhitespaceServerPredefined = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [{ tag: 'dns_direct', type: 'local' }],
      rules: [{ action: 'predefined', rcode: 'NXDOMAIN', server: '   ' }],
    },
  };
  assert.ok(
    validateTemplateContentLocal(withWhitespaceServerPredefined).some((e) => e.includes('未定义')),
  );
});

test('validateTemplateContentLocal rejects server and server_port on non-address dns servers', () => {
  const withFakeipServer = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [
        { tag: 'dns_fakeip', type: 'fakeip', server: '1.1.1.1' },
        { tag: 'dns_local', type: 'local', server: '1.1.1.1' },
        { tag: 'dns_dhcp', type: 'dhcp', server_port: 53 },
      ],
    },
  };
  const errs = validateTemplateContentLocal(withFakeipServer);
  assert.ok(errs.some((e) => e.includes('dns_fakeip') && e.includes('server')));
  assert.ok(errs.some((e) => e.includes('dns_local') && e.includes('server')));
  assert.ok(errs.some((e) => e.includes('dns_dhcp') && e.includes('server_port')));

  const validNonAddress = {
    policy_groups: [{ tag: '直连', type: 'direct' }],
    dns: {
      servers: [
        { tag: 'dns_fakeip', type: 'fakeip', inet4_range: '198.18.0.0/15' },
        { tag: 'dns_local', type: 'local' },
      ],
    },
  };
  assert.deepEqual(validateTemplateContentLocal(validNonAddress), []);
});
