import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  parseRoute,
  buildHash,
  resolveNavMode,
  defaultTabForMode,
  coerceRouteForCapabilities,
  coerceNavigationTarget,
  snapshotRouteFromStore,
  isRouteDestinationChanged,
  VALID_TABS,
  VALID_GATEWAY_SECTIONS,
  VALID_SUBTABS,
} from '../src/data/router.js';

test('parseRoute handles empty and default hash', () => {
  const res = parseRoute('', '');
  assert.equal(res.tab, 'dashboard');
  assert.equal(res.id, null);
  assert.equal(res.subtab, null);
  assert.equal(res.creating, false);
});

test('parseRoute handles standard tabs', () => {
  assert.equal(parseRoute('#/sources').tab, 'sources');
  assert.equal(parseRoute('#/dashboard').tab, 'dashboard');
  assert.equal(parseRoute('#/profiles').tab, 'profiles');
});

test('parseRoute handles templates index without id', () => {
  const res = parseRoute('#/templates');
  assert.equal(res.tab, 'templates');
  assert.equal(res.id, null);
  assert.equal(res.subtab, null);
});

test('parseRoute extracts id and subtab for templates', () => {
  const res = parseRoute('#/templates?id=tpl_custom&subtab=dns');
  assert.equal(res.tab, 'templates');
  assert.equal(res.id, 'tpl_custom');
  assert.equal(res.subtab, 'dns');
});

test('parseRoute falls back to node_groups when subtab is invalid', () => {
  const res = parseRoute('#/templates?id=tpl_custom&subtab=unknown_subtab');
  assert.equal(res.tab, 'templates');
  assert.equal(res.id, 'tpl_custom');
  assert.equal(res.subtab, 'node_groups');
});

test('parseRoute extracts profile id and keeps the list address bare', () => {
  const detail = parseRoute('#/profiles?id=prof_gateway');
  assert.equal(detail.tab, 'profiles');
  assert.equal(detail.id, 'prof_gateway');
  assert.equal(detail.creating, false);

  const list = parseRoute('#/profiles');
  assert.equal(list.id, null);
  assert.equal(list.creating, false);
});

test('parseRoute marks a new subscription without assigning an id', () => {
  const res = parseRoute('#/profiles?new=1');
  assert.equal(res.tab, 'profiles');
  assert.equal(res.id, null);
  assert.equal(res.creating, true);
});

test('parseRoute supports pathname fallback when hash is empty', () => {
  const res = parseRoute('', '/templates');
  assert.equal(res.tab, 'templates');
  assert.equal(res.id, null);
  assert.equal(res.subtab, null);
});

test('buildHash formats hash strings accurately', () => {
  assert.equal(buildHash({ tab: 'dashboard' }), '#/dashboard');
  assert.equal(buildHash({ tab: 'sources' }), '#/sources');
  assert.equal(buildHash({ tab: 'templates' }), '#/templates');
  assert.equal(buildHash({ tab: 'templates', id: null, subtab: 'route' }), '#/templates');
  assert.equal(
    buildHash({ tab: 'templates', id: 'tpl_1', subtab: 'route' }),
    '#/templates?id=tpl_1&subtab=route',
  );
  assert.equal(
    buildHash({ tab: 'templates', id: 'tpl_1', subtab: 'node_groups' }),
    '#/templates?id=tpl_1',
  );
  assert.equal(buildHash({ tab: 'profiles', id: 'prof_1' }), '#/profiles?id=prof_1');
  assert.equal(buildHash({ tab: 'profiles' }), '#/profiles');
  assert.equal(buildHash({ tab: 'profiles', subtab: 'new' }), '#/profiles?new=1');
  assert.equal(buildHash({ tab: 'profiles', id: 'prof_1', subtab: 'new' }), '#/profiles?id=prof_1');
  assert.equal(buildHash({ tab: 'sources' }), '#/sources');
  assert.equal(buildHash({ tab: 'sources', id: null }), '#/sources');
  assert.equal(buildHash({ tab: 'sources', id: 'src_1' }), '#/sources?id=src_1');
  assert.equal(buildHash({ tab: 'sources', id: 'src_1', subtab: 'edit' }), '#/sources?id=src_1');
});

test('parseRoute encodes and decodes bare list and detail workbench routes for sources', () => {
  const list = parseRoute('#/sources');
  assert.equal(list.tab, 'sources');
  assert.equal(list.id, null);
  assert.equal(list.subtab, null);

  const detail = parseRoute('#/sources?id=src_1');
  assert.equal(detail.tab, 'sources');
  assert.equal(detail.id, 'src_1');
  assert.equal(detail.subtab, null);

  const legacyAction = parseRoute('#/sources?id=src_2&action=edit');
  assert.equal(legacyAction.tab, 'sources');
  assert.equal(legacyAction.id, 'src_2');
  assert.equal(legacyAction.subtab, null);

  const pathFallback = parseRoute('', '/sources');
  assert.equal(pathFallback.tab, 'sources');
  assert.equal(pathFallback.id, null);
  assert.equal(pathFallback.subtab, null);
});

test('parseRoute and buildHash handle gateway routes and sections', () => {
  assert.ok(VALID_TABS.includes('gateway'));
  assert.deepEqual(VALID_GATEWAY_SECTIONS, ['overview', 'config', 'logs']);

  const overview = parseRoute('#/gateway');
  assert.equal(overview.tab, 'gateway');
  assert.equal(overview.gatewaySection, 'overview');

  const config = parseRoute('#/gateway/config');
  assert.equal(config.tab, 'gateway');
  assert.equal(config.gatewaySection, 'config');

  const logs = parseRoute('#/gateway/logs');
  assert.equal(logs.tab, 'gateway');
  assert.equal(logs.gatewaySection, 'logs');

  const unknownSection = parseRoute('#/gateway/unknown');
  assert.equal(unknownSection.tab, 'gateway');
  assert.equal(unknownSection.gatewaySection, 'overview');

  const pathFallback = parseRoute('', '/gateway/logs');
  assert.equal(pathFallback.tab, 'gateway');
  assert.equal(pathFallback.gatewaySection, 'logs');

  const configPathFallback = parseRoute('', '/gateway/config');
  assert.equal(configPathFallback.tab, 'gateway');
  assert.equal(configPathFallback.gatewaySection, 'config');

  assert.equal(buildHash({ tab: 'gateway' }), '#/gateway');
  assert.equal(buildHash({ tab: 'gateway', gatewaySection: 'overview' }), '#/gateway');
  assert.equal(buildHash({ tab: 'gateway', gatewaySection: 'config' }), '#/gateway/config');
  assert.equal(buildHash({ tab: 'gateway', gatewaySection: 'logs' }), '#/gateway/logs');
  assert.equal(buildHash({ tab: 'gateway', subtab: 'logs' }), '#/gateway/logs');
  assert.equal(buildHash({ tab: 'gateway', gatewaySection: 'invalid' }), '#/gateway');
});

test('resolveNavMode, defaultTabForMode, and coerceRouteForCapabilities enforce 3-state modes', () => {
  const studioCaps = { studioEnabled: true, gatewayEnabled: false };
  const gatewayCaps = { studioEnabled: false, gatewayEnabled: true };
  const hybridCaps = { studioEnabled: true, gatewayEnabled: true };

  assert.equal(resolveNavMode(null), 'studio');
  assert.equal(resolveNavMode(studioCaps), 'studio');
  assert.equal(resolveNavMode(gatewayCaps), 'gateway');
  assert.equal(resolveNavMode(hybridCaps), 'hybrid');

  assert.equal(defaultTabForMode('studio'), 'dashboard');
  assert.equal(defaultTabForMode('gateway'), 'gateway');
  assert.equal(defaultTabForMode('hybrid'), 'gateway');

  // Pure Studio coerces gateway route back to dashboard
  const studioCoerced = coerceRouteForCapabilities(
    { tab: 'gateway', gatewaySection: 'logs', id: null, subtab: null, creating: false },
    studioCaps,
  );
  assert.equal(studioCoerced.tab, 'dashboard');
  assert.equal(studioCoerced.gatewaySection, 'overview');

  const studioSources = coerceRouteForCapabilities(
    { tab: 'sources', id: 'src_1', subtab: null, creating: false, gatewaySection: 'overview' },
    studioCaps,
  );
  assert.equal(studioSources.tab, 'sources');
  assert.equal(studioSources.id, 'src_1');

  // Pure Gateway coerces studio routes to gateway overview while preserving valid gateway sections
  const gwFromDashboard = coerceRouteForCapabilities(
    { tab: 'dashboard', id: null, subtab: null, creating: false, gatewaySection: 'overview' },
    gatewayCaps,
  );
  assert.equal(gwFromDashboard.tab, 'gateway');
  assert.equal(gwFromDashboard.gatewaySection, 'overview');

  const gwLogs = coerceRouteForCapabilities(
    { tab: 'gateway', id: null, subtab: null, creating: false, gatewaySection: 'logs' },
    gatewayCaps,
  );
  assert.equal(gwLogs.tab, 'gateway');
  assert.equal(gwLogs.gatewaySection, 'logs');

  // Hybrid allows both gateway and studio tabs
  assert.equal(
    coerceRouteForCapabilities(
      { tab: 'gateway', id: null, subtab: null, creating: false, gatewaySection: 'config' },
      hybridCaps,
    ).gatewaySection,
    'config',
  );
  assert.equal(
    coerceRouteForCapabilities(
      { tab: 'templates', id: 'tpl_1', subtab: 'dns', creating: false, gatewaySection: 'overview' },
      hybridCaps,
    ).tab,
    'templates',
  );
});

test('coerceNavigationTarget, snapshotRouteFromStore, and isRouteDestinationChanged guard runtime routing', () => {
  const gatewayCaps = { studioEnabled: false, gatewayEnabled: true };
  const studioCaps = { studioEnabled: true, gatewayEnabled: false };

  assert.deepEqual(coerceNavigationTarget('dashboard', {}, gatewayCaps), {
    tab: 'gateway',
    params: { id: null, subtab: null, gatewaySection: 'overview' },
  });
  assert.deepEqual(coerceNavigationTarget('gateway', { gatewaySection: 'logs' }, studioCaps), {
    tab: 'dashboard',
    params: { id: null, subtab: null, gatewaySection: 'overview' },
  });
  assert.deepEqual(coerceNavigationTarget('gateway', { gatewaySection: 'logs' }, null), {
    tab: 'gateway',
    params: { gatewaySection: 'logs' },
  });

  const gwSnap = snapshotRouteFromStore({ currentTab: 'gateway', gatewaySection: 'config' });
  assert.equal(gwSnap.gatewaySection, 'config');
  assert.equal(isRouteDestinationChanged(gwSnap, 'gateway', { gatewaySection: 'config' }), false);
  assert.equal(isRouteDestinationChanged(gwSnap, 'gateway', { gatewaySection: 'logs' }), true);
  assert.equal(isRouteDestinationChanged(gwSnap, 'dashboard', {}), true);
});
