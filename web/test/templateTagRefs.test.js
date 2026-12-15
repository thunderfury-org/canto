import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  TAG_NAMESPACES,
  findTagReferences,
  renameTemplateTag,
  rewriteTagReferences,
  validateTagRename,
  validateTagValue,
} from '../src/data/templateTagRefs.js';
import { addNodeGroup, addPolicyGroup } from '../src/data/templateDocument.js';

test('renaming a node group cascades across all outbound semantic references without touching regex or unrelated strings', () => {
  const original = {
    node_groups: [
      { tag: '香港节点', type: 'urltest', outbounds: ['{香港节点|hk}'] },
      { tag: '日本节点', type: 'urltest', outbounds: ['{jp}'] },
    ],
    policy_groups: [
      { tag: '直连', type: 'direct' },
      {
        tag: '默认策略',
        type: 'selector',
        outbounds: ['香港节点', '日本节点', '直连'],
        default: '香港节点',
      },
    ],
    endpoints: [{ tag: 'wg-ep', type: 'wireguard', detour: '香港节点' }],
    rule_sets: [
      {
        name: '香港节点',
        type: 'remote',
        tag: ['cn'],
        http_client: { detour: '香港节点' },
      },
    ],
    dns: {
      servers: [{ tag: 'dns_hk', type: 'https', detour: '香港节点' }],
      rules: [{ domain_keyword: ['香港节点'], server: 'dns_hk' }],
    },
    route: {
      final: '香港节点',
      rules: [
        { domain: ['香港节点'], outbound: '香港节点', preferred_by: '香港节点' },
        {
          type: 'logical',
          mode: 'and',
          rules: [{ preferred_by: ['香港节点', '日本节点'] }],
          outbound: '默认策略',
        },
      ],
    },
    experimental: {
      clash_api: { external_ui_download_detour: '香港节点' },
    },
    ntp: { server: 'time.apple.com', detour: '香港节点' },
    services: [{ tag: 'svc-1', type: 'resolved', detour: '香港节点' }],
  };

  const beforeRefs = findTagReferences(original, TAG_NAMESPACES.OUTBOUND, '香港节点');
  const res = renameTemplateTag(original, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'node_groups',
    index: 0,
    nextTag: '  HK节点  ',
  });

  assert.equal(res.ok, true);
  assert.equal(res.changed, true);
  assert.equal(res.oldTag, '香港节点');
  assert.equal(res.nextTag, 'HK节点');
  assert.deepEqual(res.updatedLabels, beforeRefs);
  assert.equal(res.updatedCount, beforeRefs.length);

  // Original remains immutable
  assert.equal(original.node_groups[0].tag, '香港节点');
  assert.equal(original.policy_groups[1].default, '香港节点');

  const next = res.content;
  assert.equal(next.node_groups[0].tag, 'HK节点');
  // Regex placeholder is never rewritten
  assert.deepEqual(next.node_groups[0].outbounds, ['{香港节点|hk}']);
  // Policy group outbounds & default both rewritten
  assert.deepEqual(next.policy_groups[1].outbounds, ['HK节点', '日本节点', '直连']);
  assert.equal(next.policy_groups[1].default, 'HK节点');
  // Route rules & preferred_by & final
  assert.equal(next.route.final, 'HK节点');
  assert.equal(next.route.rules[0].outbound, 'HK节点');
  assert.equal(next.route.rules[0].preferred_by, 'HK节点');
  assert.deepEqual(next.route.rules[0].domain, ['香港节点']);
  assert.deepEqual(next.route.rules[1].rules[0].preferred_by, ['HK节点', '日本节点']);
  // DNS, rule_sets, endpoints, experimental, ntp, services
  assert.equal(next.dns.servers[0].detour, 'HK节点');
  assert.deepEqual(next.dns.rules[0].domain_keyword, ['香港节点']);
  assert.equal(next.rule_sets[0].name, '香港节点');
  assert.equal(next.rule_sets[0].http_client.detour, 'HK节点');
  assert.equal(next.endpoints[0].detour, 'HK节点');
  assert.equal(next.experimental.clash_api.external_ui_download_detour, 'HK节点');
  assert.equal(next.ntp.detour, 'HK节点');
  assert.equal(next.services[0].detour, 'HK节点');
});

test('renaming direct policy group and selector policy group cascades properly', () => {
  const content = {
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: 'AI', type: 'selector', outbounds: ['直连'], default: '直连' },
    ],
    route: {
      final: 'AI',
      rules: [
        { rule_set: ['cn'], outbound: '直连' },
        { rule_set: ['ai'], outbound: 'AI' },
      ],
    },
    dns: {
      servers: [{ tag: 'dns_ai', type: 'https', detour: 'AI' }],
    },
  };

  const directRes = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'policy_groups',
    index: 0,
    nextTag: 'direct',
  });
  assert.equal(directRes.ok, true);
  assert.equal(directRes.updatedCount, 2);
  assert.deepEqual(directRes.content.policy_groups[1].outbounds, ['direct']);
  assert.equal(directRes.content.policy_groups[1].default, 'direct');
  assert.equal(directRes.content.route.rules[0].outbound, 'direct');

  const aiRes = renameTemplateTag(directRes.content, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'policy_groups',
    index: 1,
    nextTag: 'OpenAI',
  });
  assert.equal(aiRes.ok, true);
  assert.equal(aiRes.updatedCount, 3);
  assert.equal(aiRes.content.route.final, 'OpenAI');
  assert.equal(aiRes.content.route.rules[1].outbound, 'OpenAI');
  assert.equal(aiRes.content.dns.servers[0].detour, 'OpenAI');
});

test('renaming a DNS server preserves domain_resolver object fields and ignores outbound detour', () => {
  const content = {
    policy_groups: [{ tag: 'dns_local', type: 'direct' }],
    dns: {
      final: 'dns_local',
      servers: [
        { tag: 'dns_local', type: 'local' },
        { tag: 'dns_doh', type: 'https', domain_resolver: 'dns_local', detour: 'dns_local' },
        {
          tag: 'dns_obj',
          type: 'https',
          domain_resolver: { server: 'dns_local', client_subnet: '1.2.3.4' },
        },
      ],
      rules: [
        { rule_set: ['cn'], server: 'dns_local' },
        { type: 'logical', mode: 'or', rules: [{ domain: ['a.com'] }], server: 'dns_local' },
      ],
    },
    route: {
      default_domain_resolver: { server: 'dns_local', client_subnet: '114.114.114.114' },
      rules: [
        { action: 'resolve', server: 'dns_local' },
        { action: 'route', outbound: 'dns_local', server: 'dns_local' },
      ],
    },
    ntp: { server: 'time.apple.com', domain_resolver: 'dns_local' },
    endpoints: [{ tag: 'wg0', type: 'wireguard', domain_resolver: { server: 'dns_local' } }],
    services: [{ tag: 's1', type: 'ccm', domain_resolver: 'dns_local' }],
  };

  const beforeRefs = findTagReferences(content, TAG_NAMESPACES.DNS_SERVER, 'dns_local');
  const res = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.DNS_SERVER,
    section: 'dns.servers',
    index: 0,
    nextTag: 'dns_cn',
  });

  assert.equal(res.ok, true);
  assert.deepEqual(res.updatedLabels, beforeRefs);
  const next = res.content;
  assert.equal(next.dns.final, 'dns_cn');
  assert.equal(next.dns.servers[1].domain_resolver, 'dns_cn');
  // Outbound detour with coincidentally identical name is untouched
  assert.equal(next.dns.servers[1].detour, 'dns_local');
  assert.deepEqual(next.dns.servers[2].domain_resolver, {
    server: 'dns_cn',
    client_subnet: '1.2.3.4',
  });
  assert.equal(next.dns.rules[0].server, 'dns_cn');
  assert.equal(next.dns.rules[1].server, 'dns_cn');
  assert.deepEqual(next.route.default_domain_resolver, {
    server: 'dns_cn',
    client_subnet: '114.114.114.114',
  });
  assert.equal(next.route.rules[0].server, 'dns_cn');
  assert.equal(next.route.rules[1].outbound, 'dns_local');
  assert.equal(next.route.rules[1].server, 'dns_local');
  assert.equal(next.ntp.domain_resolver, 'dns_cn');
  assert.deepEqual(next.endpoints[0].domain_resolver, { server: 'dns_cn' });
  assert.equal(next.services[0].domain_resolver, 'dns_cn');
});

test('renaming an inbound cascades through route and dns rules including nested logical rules', () => {
  const content = {
    inbounds: [{ tag: 'tun-in', type: 'tun' }],
    route: {
      rules: [
        { inbound: 'tun-in', outbound: '直连' },
        {
          type: 'logical',
          mode: 'and',
          rules: [{ inbound: ['tun-in', 'mixed-in'] }],
          outbound: '代理',
        },
      ],
    },
    dns: {
      rules: [
        { inbound: ['tun-in'], server: 'dns_direct' },
        {
          type: 'logical',
          mode: 'or',
          rules: [{ type: 'logical', mode: 'and', rules: [{ inbound: 'tun-in' }] }],
          server: 'dns_direct',
        },
      ],
    },
  };

  const beforeRefs = findTagReferences(content, TAG_NAMESPACES.INBOUND, 'tun-in');
  const res = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.INBOUND,
    section: 'inbounds',
    index: 0,
    nextTag: 'tproxy-in',
  });

  assert.equal(res.ok, true);
  assert.deepEqual(res.updatedLabels, beforeRefs);
  assert.equal(res.updatedCount, 4);
  assert.equal(res.content.route.rules[0].inbound, 'tproxy-in');
  assert.deepEqual(res.content.route.rules[1].rules[0].inbound, ['tproxy-in', 'mixed-in']);
  assert.deepEqual(res.content.dns.rules[0].inbound, ['tproxy-in']);
  assert.equal(res.content.dns.rules[1].rules[0].rules[0].inbound, 'tproxy-in');
});

test('renaming local/inline rule_sets cascades across route and dns rules, while remote rule_sets are rejected', () => {
  const content = {
    rule_sets: [
      { type: 'remote', tag: ['geosite-cn'], url: 'https://example.com/{tag}.srs' },
      { type: 'local', tag: 'my-local', format: 'binary', path: '/tmp/a.srs' },
      { type: 'inline', tag: 'my-inline', rules: [] },
    ],
    route: {
      rules: [
        { rule_set: 'my-local', outbound: '直连' },
        {
          type: 'logical',
          mode: 'and',
          rules: [{ rule_set: ['my-local', 'my-inline'] }],
          outbound: '代理',
        },
      ],
    },
    dns: {
      rules: [{ rule_set: ['my-inline'], server: 'dns_direct' }],
    },
  };

  // Remote cannot use single-tag rename
  const remoteRes = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.RULE_SET,
    section: 'rule_sets',
    index: 0,
    nextTag: 'other',
  });
  assert.equal(remoteRes.ok, false);

  // Local colliding with remote tag is rejected
  const collideRes = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.RULE_SET,
    section: 'rule_sets',
    index: 1,
    nextTag: 'geosite-cn',
  });
  assert.equal(collideRes.ok, false);
  assert.equal(collideRes.changed, false);

  // Local rename succeeds and cascades
  const localRes = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.RULE_SET,
    section: 'rule_sets',
    index: 1,
    nextTag: 'corp-local',
  });
  assert.equal(localRes.ok, true);
  assert.equal(localRes.updatedCount, 2);
  assert.equal(localRes.content.route.rules[0].rule_set, 'corp-local');
  assert.deepEqual(localRes.content.route.rules[1].rules[0].rule_set, ['corp-local', 'my-inline']);

  // Inline rename succeeds and cascades
  const inlineRes = renameTemplateTag(localRes.content, {
    namespace: TAG_NAMESPACES.RULE_SET,
    section: 'rule_sets',
    index: 2,
    nextTag: 'corp-inline',
  });
  assert.equal(inlineRes.ok, true);
  assert.equal(inlineRes.updatedCount, 2);
  assert.deepEqual(inlineRes.content.route.rules[1].rules[0].rule_set, [
    'corp-local',
    'corp-inline',
  ]);
  assert.deepEqual(inlineRes.content.dns.rules[0].rule_set, ['corp-inline']);
});

test('conflicts, empty tags, unchanged tags, and legacy duplicate oldTag are handled safely', () => {
  const content = {
    node_groups: [{ tag: '香港节点', type: 'urltest', outbounds: ['{hk}'] }],
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: '默认策略', type: 'selector', outbounds: ['香港节点', '直连'], default: '香港节点' },
    ],
    endpoints: [{ tag: 'wg0', type: 'wireguard' }],
  };

  // Empty
  const emptyRes = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'node_groups',
    index: 0,
    nextTag: '   ',
  });
  assert.equal(emptyRes.ok, false);
  assert.equal(emptyRes.content, content);

  // Cross-section collision: node_group -> policy_group tag or endpoint tag
  const pgCollision = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'node_groups',
    index: 0,
    nextTag: '默认策略',
  });
  assert.equal(pgCollision.ok, false);
  assert.equal(pgCollision.content, content);

  const epCollision = validateTagValue(content, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'endpoints',
    index: 0,
    nextTag: '香港节点',
  });
  assert.equal(epCollision.ok, false);
  assert.equal(epCollision.reason, 'conflict');

  // Unchanged after trim
  const unchangedRes = renameTemplateTag(content, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'node_groups',
    index: 0,
    nextTag: '  香港节点  ',
  });
  assert.equal(unchangedRes.ok, true);
  assert.equal(unchangedRes.changed, false);
  assert.equal(unchangedRes.content, content);

  // Ambiguous legacy duplicate oldTag: renames only the edited item without rewriting references
  const legacyDup = {
    node_groups: [
      { tag: '重复组', type: 'urltest', outbounds: ['{a}'] },
      { tag: '重复组', type: 'urltest', outbounds: ['{b}'] },
    ],
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: '默认', type: 'selector', outbounds: ['重复组'] },
    ],
  };
  const resolvedDup = renameTemplateTag(legacyDup, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'node_groups',
    index: 0,
    nextTag: '已解重名',
  });
  assert.equal(resolvedDup.ok, true);
  assert.equal(resolvedDup.changed, true);
  assert.equal(resolvedDup.updatedCount, 0);
  assert.equal(resolvedDup.content.node_groups[0].tag, '已解重名');
  assert.equal(resolvedDup.content.node_groups[1].tag, '重复组');
  assert.deepEqual(resolvedDup.content.policy_groups[1].outbounds, ['重复组']);

  // validateTagRename reports unchanged cleanly
  const check = validateTagRename(content, {
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'policy_groups',
    index: 1,
    nextTag: '默认策略',
  });
  assert.equal(check.ok, true);
  assert.equal(check.unchanged, true);
});

test('rewriteTagReferences works for drawer commits and addNodeGroup/addPolicyGroup avoid occupied default tags', () => {
  const base = {
    node_groups: [{ tag: '新节点分组 2', type: 'urltest', outbounds: ['{.*}'] }],
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: '新策略组 2', type: 'selector', outbounds: ['直连'] },
    ],
    endpoints: [{ tag: 'wg-new', type: 'wireguard' }],
    route: { final: 'wg-old', rules: [{ outbound: 'wg-old' }] },
  };

  const rewritten = rewriteTagReferences(base, TAG_NAMESPACES.OUTBOUND, 'wg-old', 'wg-new');
  assert.equal(rewritten.updatedCount, 2);
  assert.equal(rewritten.content.route.final, 'wg-new');
  assert.equal(rewritten.content.route.rules[0].outbound, 'wg-new');

  const withNg = addNodeGroup(base);
  assert.equal(withNg.node_groups[1].tag, '新节点分组 3');

  const withPg = addPolicyGroup(withNg);
  assert.equal(withPg.policy_groups[2].tag, '新策略组 3');
});
