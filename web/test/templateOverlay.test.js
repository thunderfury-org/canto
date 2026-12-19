import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  WHOLE_OVERRIDE_MODULES,
  baseTemplateOf,
  beginModuleOverride,
  clearModuleOverride,
  countDerivedTemplates,
  defaultDerivedName,
  findDerivedTemplates,
  isDerivedTemplate,
  isModuleOverridden,
  isReadOnlyInheritedSubTab,
  normalizeOverlay,
  overriddenModuleMap,
  setModuleOverride,
  synthesizeTemplateContent,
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

  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'route'), true);
  assert.equal(isReadOnlyInheritedSubTab(templates[1], 'inbounds'), false);
  assert.equal(isReadOnlyInheritedSubTab(templates[0], 'route'), false);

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
