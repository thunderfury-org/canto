import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TAG_NAMESPACES } from '../src/data/templateTagRefs.js';
import {
  buildTemplateDeleteConfirmOptions,
  findOverlayTagReferences,
  formatRenameNotice,
  planDerivedOverlayCascade,
  rewriteOverlayTagReferences,
} from '../src/data/templateOverlayRefs.js';
import { synthesizeTemplateContent } from '../src/data/templateOverlay.js';

test('OUTBOUND overlay refs scan & rewrite all modules, scalars, rules (incl. preferred_by & suppress), and dns.servers', () => {
  const overlay = {
    modules: {
      endpoints: [{ tag: 'ep-wg', type: 'wireguard', detour: '香港节点' }],
      experimental: { clash_api: { external_ui_download_detour: '香港节点' } },
      ntp: { server: 'time.apple.com', detour: '香港节点' },
      services: [{ tag: 'svc-1', type: 'resolved', detour: '香港节点' }],
    },
    route: {
      scalars: { final: '香港节点' },
      rules: {
        prepend: [
          {
            domain_suffix: ['example.com'],
            outbound: '香港节点',
            preferred_by: ['香港节点', '日本节点'],
          },
        ],
        append: [
          {
            type: 'logical',
            mode: 'and',
            rules: [{ preferred_by: '香港节点' }],
            outbound: '香港节点',
          },
        ],
        suppress: [{ outbound: '香港节点', rule_set: ['cn'] }],
      },
    },
    dns: {
      servers: {
        patch: {
          dns_proxy: { detour: '香港节点' },
        },
        add: [{ tag: 'dns_extra', type: 'https', detour: '香港节点' }],
      },
    },
  };

  const found = findOverlayTagReferences(overlay, TAG_NAMESPACES.OUTBOUND, '香港节点');
  assert.equal(found.length, 10);

  const res = rewriteOverlayTagReferences(overlay, TAG_NAMESPACES.OUTBOUND, '香港节点', 'HK节点', {
    section: 'node_groups',
  });
  assert.equal(res.updatedCount, 10);
  assert.equal(overlay.route.scalars.final, '香港节点');

  const next = res.overlay;
  assert.equal(next.modules.endpoints[0].detour, 'HK节点');
  assert.equal(next.modules.experimental.clash_api.external_ui_download_detour, 'HK节点');
  assert.equal(next.modules.ntp.detour, 'HK节点');
  assert.equal(next.modules.services[0].detour, 'HK节点');
  assert.equal(next.route.scalars.final, 'HK节点');
  assert.equal(next.route.rules.prepend[0].outbound, 'HK节点');
  assert.deepEqual(next.route.rules.prepend[0].preferred_by, ['HK节点', '日本节点']);
  assert.equal(next.route.rules.append[0].rules[0].preferred_by, 'HK节点');
  assert.equal(next.route.rules.append[0].outbound, 'HK节点');
  assert.equal(next.route.rules.suppress[0].outbound, 'HK节点');
  assert.equal(next.dns.servers.patch.dns_proxy.detour, 'HK节点');
  assert.equal(next.dns.servers.add[0].detour, 'HK节点');

  // Synthesizing against renamed base rule with different key order still suppresses it cleanly
  const synthesized = synthesizeTemplateContent(
    {
      route: {
        rules: [{ rule_set: ['cn'], outbound: 'HK节点' }, { action: 'sniff' }],
      },
    },
    next,
  );
  assert.equal(
    synthesized.route.rules.some((r) => Array.isArray(r.rule_set) && r.rule_set[0] === 'cn'),
    false,
  );
});

test('OUTBOUND endpoints section shadowing preserves local endpoint override active refs while still updating base suppress rules', () => {
  const overlay = {
    modules: {
      endpoints: [{ tag: 'wg0', type: 'wireguard' }],
    },
    route: {
      scalars: { final: 'wg0' },
      rules: {
        prepend: [{ domain: ['internal.lan'], outbound: 'wg0' }],
        suppress: [{ outbound: 'wg0', rule_set: ['lan'] }],
      },
    },
  };

  const found = findOverlayTagReferences(overlay, TAG_NAMESPACES.OUTBOUND, 'wg0', {
    section: 'endpoints',
  });
  assert.equal(found.length, 1);

  const res = rewriteOverlayTagReferences(overlay, TAG_NAMESPACES.OUTBOUND, 'wg0', 'wg-base', {
    section: 'endpoints',
  });
  assert.equal(res.updatedCount, 1);
  assert.equal(res.overlay.route.scalars.final, 'wg0');
  assert.equal(res.overlay.route.rules.prepend[0].outbound, 'wg0');
  assert.equal(res.overlay.route.rules.suppress[0].outbound, 'wg-base');
});

test('DNS_SERVER overlay refs scan & rewrite patch keys, suppress tags, add entries, domain_resolver objects, scalars, and rules', () => {
  const overlay = {
    modules: {
      endpoints: [{ tag: 'wg0', type: 'wireguard', domain_resolver: { server: 'dns_local' } }],
      ntp: { server: 'time.apple.com', domain_resolver: 'dns_local' },
      services: [{ tag: 'svc0', type: 'resolved', domain_resolver: 'dns_local' }],
    },
    route: {
      scalars: { default_domain_resolver: { server: 'dns_local', client_subnet: '1.1.1.1' } },
      rules: {
        prepend: [{ action: 'resolve', server: 'dns_local' }],
        suppress: [{ action: 'resolve', server: 'dns_local' }],
      },
    },
    dns: {
      scalars: { final: 'dns_local' },
      servers: {
        suppress: ['dns_local'],
        patch: {
          dns_local: { detour: '直连' },
          dns_doh: { domain_resolver: { server: 'dns_local', strategy: 'ipv4_only' } },
        },
        add: [{ tag: 'dns_extra', type: 'https', domain_resolver: 'dns_local' }],
      },
      rules: {
        append: [{ domain_suffix: ['example.com'], server: 'dns_local' }],
        suppress: [{ rule_set: ['cn'], server: 'dns_local' }],
      },
    },
  };

  const found = findOverlayTagReferences(overlay, TAG_NAMESPACES.DNS_SERVER, 'dns_local');
  const res = rewriteOverlayTagReferences(
    overlay,
    TAG_NAMESPACES.DNS_SERVER,
    'dns_local',
    'dns_cn',
  );
  assert.equal(found.length, 13);
  assert.equal(res.updatedCount, 13);
  const next = res.overlay;
  assert.deepEqual(next.dns.servers.suppress, ['dns_cn']);
  assert.equal(Object.hasOwn(next.dns.servers.patch, 'dns_local'), false);
  assert.deepEqual(next.dns.servers.patch.dns_cn, { detour: '直连' });
  assert.deepEqual(next.dns.servers.patch.dns_doh.domain_resolver, {
    server: 'dns_cn',
    strategy: 'ipv4_only',
  });
  assert.equal(next.dns.servers.add[0].domain_resolver, 'dns_cn');
  assert.equal(next.dns.scalars.final, 'dns_cn');
  assert.deepEqual(next.route.scalars.default_domain_resolver, {
    server: 'dns_cn',
    client_subnet: '1.1.1.1',
  });
  assert.equal(next.modules.endpoints[0].domain_resolver.server, 'dns_cn');
  assert.equal(next.modules.ntp.domain_resolver, 'dns_cn');
  assert.equal(next.modules.services[0].domain_resolver, 'dns_cn');
  assert.equal(next.route.rules.prepend[0].server, 'dns_cn');
  assert.equal(next.route.rules.suppress[0].server, 'dns_cn');
  assert.equal(next.dns.rules.append[0].server, 'dns_cn');
  assert.equal(next.dns.rules.suppress[0].server, 'dns_cn');
});

test('DNS_SERVER add shadowing keeps active slots on derived tag while updating base suppress & patch keys', () => {
  const overlay = {
    dns: {
      scalars: { final: 'dns_local' },
      servers: {
        suppress: ['dns_local'],
        add: [{ tag: 'dns_local', type: 'udp', server: '223.5.5.5' }],
      },
      rules: {
        prepend: [{ domain: ['local.lan'], server: 'dns_local' }],
        suppress: [{ rule_set: ['cn'], server: 'dns_local' }],
      },
    },
  };

  const res = rewriteOverlayTagReferences(
    overlay,
    TAG_NAMESPACES.DNS_SERVER,
    'dns_local',
    'dns_base_cn',
  );
  assert.equal(res.updatedCount, 2);
  assert.deepEqual(res.overlay.dns.servers.suppress, ['dns_base_cn']);
  assert.equal(res.overlay.dns.rules.suppress[0].server, 'dns_base_cn');
  assert.equal(res.overlay.dns.scalars.final, 'dns_local');
  assert.equal(res.overlay.dns.rules.prepend[0].server, 'dns_local');
});

test('INBOUND & RULE_SET overlay refs handle nested logical rules and inbounds module override shadowing', () => {
  const inheritedInboundsOverlay = {
    route: {
      rules: {
        prepend: [
          {
            type: 'logical',
            mode: 'and',
            rules: [{ inbound: ['tun-in', 'mixed-in'], rule_set: 'corp-local' }],
            outbound: '直连',
          },
        ],
        suppress: [{ inbound: 'tun-in', outbound: '代理' }],
      },
    },
    dns: {
      rules: {
        append: [{ inbound: 'tun-in', rule_set: ['corp-local'], server: 'dns_cn' }],
        suppress: [{ inbound: ['tun-in'], rule_set: 'corp-local', server: 'dns_cn' }],
      },
    },
  };

  const inbRes = rewriteOverlayTagReferences(
    inheritedInboundsOverlay,
    TAG_NAMESPACES.INBOUND,
    'tun-in',
    'tproxy-in',
  );
  assert.equal(inbRes.updatedCount, 4);
  assert.deepEqual(inbRes.overlay.route.rules.prepend[0].rules[0].inbound, [
    'tproxy-in',
    'mixed-in',
  ]);
  assert.equal(inbRes.overlay.route.rules.suppress[0].inbound, 'tproxy-in');

  const rsRes = rewriteOverlayTagReferences(
    inbRes.overlay,
    TAG_NAMESPACES.RULE_SET,
    'corp-local',
    'office-local',
  );
  assert.equal(rsRes.updatedCount, 3);
  assert.equal(rsRes.overlay.route.rules.prepend[0].rules[0].rule_set, 'office-local');
  assert.deepEqual(rsRes.overlay.dns.rules.append[0].rule_set, ['office-local']);
  assert.equal(rsRes.overlay.dns.rules.suppress[0].rule_set, 'office-local');

  // When modules.inbounds is overridden on derived template, active inbound rules stay untouched
  const overriddenInboundsOverlay = {
    modules: { inbounds: [{ tag: 'tun-in', type: 'tun' }] },
    ...inheritedInboundsOverlay,
  };
  const shadowedInb = rewriteOverlayTagReferences(
    overriddenInboundsOverlay,
    TAG_NAMESPACES.INBOUND,
    'tun-in',
    'tproxy-base',
  );
  assert.equal(shadowedInb.updatedCount, 2);
  assert.deepEqual(shadowedInb.overlay.route.rules.prepend[0].rules[0].inbound, [
    'tun-in',
    'mixed-in',
  ]);
  assert.equal(shadowedInb.overlay.dns.rules.append[0].inbound, 'tun-in');
  assert.equal(shadowedInb.overlay.route.rules.suppress[0].inbound, 'tproxy-base');
  assert.deepEqual(shadowedInb.overlay.dns.rules.suppress[0].inbound, ['tproxy-base']);
});

test('planDerivedOverlayCascade detects only affected children, resynthesizes all children, and formats notice', () => {
  const nextBaseContent = {
    node_groups: [{ tag: 'HK节点', type: 'urltest', outbounds: ['{hk}'] }],
    policy_groups: [
      { tag: '直连', type: 'direct' },
      { tag: '默认', type: 'selector', outbounds: ['HK节点', '直连'], default: 'HK节点' },
    ],
    route: { final: 'HK节点', rules: [{ outbound: 'HK节点' }] },
  };
  const childAffected = {
    id: 'tpl_c1',
    name: 'OpenWrt 网关',
    baseTemplateId: 'tpl_base',
    overlay: {
      modules: {},
      route: { scalars: { final: '香港节点' } },
    },
    content: {},
  };
  const childClean = {
    id: 'tpl_c2',
    name: '旁路由模式',
    baseTemplateId: 'tpl_base',
    overlay: {
      modules: { log: { level: 'debug' } },
    },
    content: {},
  };

  const plan = planDerivedOverlayCascade({
    nextBaseContent,
    derivedTemplates: [childAffected, childClean],
    namespace: TAG_NAMESPACES.OUTBOUND,
    section: 'node_groups',
    oldTag: '香港节点',
    nextTag: 'HK节点',
  });

  assert.equal(plan.affectedChildren.length, 1);
  assert.equal(plan.affectedChildren[0].id, 'tpl_c1');
  assert.equal(plan.affectedChildren[0].overlay.route.scalars.final, 'HK节点');
  assert.equal(plan.affectedChildren[0].content.route.final, 'HK节点');
  assert.equal(plan.resynthesizedById.get('tpl_c2').content.node_groups[0].tag, 'HK节点');

  const notice = formatRenameNotice({
    oldTag: '香港节点',
    nextTag: 'HK节点',
    baseUpdatedCount: 3,
    derivedUpdates: plan.affectedChildren,
  });
  assert.match(notice, /香港节点/);
  assert.match(notice, /HK节点/);
  assert.match(notice, /3 处引用/);
  assert.match(notice, /1 个派生模板/);
  assert.match(notice, /OpenWrt 网关/);
  assert.match(notice, /1 处引用/);
});

test('buildTemplateDeleteConfirmOptions surfaces both derived templates and bound profiles', () => {
  const templates = [
    { id: 'tpl_base', name: '基础网关' },
    { id: 'tpl_d1', name: 'OpenWrt', baseTemplateId: 'tpl_base' },
    { id: 'tpl_d2', name: 'AppleTV', baseTemplateId: 'tpl_base' },
  ];
  const profiles = [{ id: 'p1', name: '客厅路由器', templateId: 'tpl_base' }];

  const both = buildTemplateDeleteConfirmOptions({
    id: 'tpl_base',
    name: '基础网关',
    templates,
    profiles,
  });
  assert.equal(both.tone, 'danger');
  assert.match(both.impacts.title, /2 个派生模板/);
  assert.match(both.impacts.title, /1 个订阅/);
  assert.equal(both.impacts.items.length, 3);
  assert.ok(both.impacts.items.some((s) => s.includes('OpenWrt')));
  assert.ok(both.impacts.items.some((s) => s.includes('客厅路由器')));

  const derivedOnly = buildTemplateDeleteConfirmOptions({
    id: 'tpl_base',
    name: '基础网关',
    templates,
    profiles: [],
  });
  assert.match(derivedOnly.impacts.title, /2 个派生模板/);
  assert.equal(derivedOnly.impacts.items.length, 2);

  const plain = buildTemplateDeleteConfirmOptions({
    id: 'tpl_d1',
    name: 'OpenWrt',
    templates,
    profiles: [],
  });
  assert.equal(plain.impacts, null);
});
