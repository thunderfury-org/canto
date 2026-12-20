import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DNS_OVERRIDE_SCALARS,
  applyDnsScalarsToTarget,
  applyDnsServersOverlayList,
  compactDnsServers,
  computeDnsServerPatch,
  getBaseDnsServers,
  initialDnsScalarOverrideValue,
  isDnsScalarOverridden,
  mergeDnsServerPatch,
  normalizeDnsScalars,
  normalizeDnsServerPatchEntry,
  normalizeDnsServers,
  synthesizeDnsServers,
} from '../src/data/templateOverlayDns.js';

test('normalizeDnsScalars and initialDnsScalarOverrideValue enforce allowed DNS scalar keys', () => {
  assert.equal(DNS_OVERRIDE_SCALARS.length, 7);
  assert.deepEqual(
    normalizeDnsScalars({
      strategy: 'ipv4_only',
      unknown_scalar: 'ignored',
      client_subnet: null,
      cache_capacity: undefined,
    }),
    { strategy: 'ipv4_only', client_subnet: null },
  );

  const baseContent = {
    dns: {
      strategy: 'prefer_ipv4',
      disable_cache: true,
      cache_capacity: 2048,
    },
  };
  assert.equal(initialDnsScalarOverrideValue(baseContent, 'strategy'), 'prefer_ipv4');
  assert.equal(initialDnsScalarOverrideValue(baseContent, 'disable_cache'), true);
  assert.equal(initialDnsScalarOverrideValue(baseContent, 'disable_expire'), false);
  assert.equal(initialDnsScalarOverrideValue(baseContent, 'cache_capacity'), 2048);
  assert.equal(initialDnsScalarOverrideValue({}, 'final'), null);

  assert.equal(
    isDnsScalarOverridden({ dns: { scalars: { client_subnet: null } } }, 'client_subnet'),
    true,
  );
  assert.equal(isDnsScalarOverridden({ dns: { scalars: {} } }, 'unknown'), false);
});

test('applyDnsScalarsToTarget removes null keys and optionally coerces booleans', () => {
  const target = {
    strategy: 'prefer_ipv4',
    client_subnet: '114.114.114.114/24',
    disable_cache: false,
  };
  applyDnsScalarsToTarget(
    target,
    { strategy: 'ipv6_only', client_subnet: null, disable_cache: 1 },
    { coerceBooleans: true },
  );
  assert.deepEqual(target, {
    strategy: 'ipv6_only',
    disable_cache: true,
  });
});

test('normalizeDnsServers and compactDnsServers deduplicate suppress, strip tag from patch, and filter invalid add', () => {
  const normalized = normalizeDnsServers({
    suppress: [' dns_direct ', '', 'dns_direct', 123],
    patch: {
      dns_proxy: { tag: 'hacked', server: '8.8.8.8', path: null },
      dns_empty: { tag: 'dns_empty' },
    },
    add: [{ tag: 'dns_local', type: 'local' }, 'invalid'],
  });
  assert.deepEqual(normalized, {
    suppress: ['dns_direct'],
    patch: { dns_proxy: { server: '8.8.8.8', path: null } },
    add: [{ tag: 'dns_local', type: 'local' }],
  });
  assert.deepEqual(compactDnsServers(normalized), normalized);
  assert.equal(normalizeDnsServerPatchEntry({ tag: 'only_tag' }), null);
});

test('computeDnsServerPatch avoids spurious patch for plain-object domain_resolver and handles null removal', () => {
  const baseWithObjResolver = {
    tag: 'dns_proxy',
    type: 'https',
    server: '1.1.1.1',
    domain_resolver: { server: 'dns_direct' },
    path: '/dns-query',
  };
  // Editing an unrelated field (path removed) when domain_resolver collapsed to string "dns_direct"
  // must NOT create a spurious domain_resolver patch.
  const edited = {
    tag: 'dns_proxy',
    type: 'https',
    server: '1.1.1.1',
    domain_resolver: 'dns_direct',
  };
  assert.deepEqual(computeDnsServerPatch(baseWithObjResolver, edited), { path: null });

  // Changing resolver target or losing extra keys DOES produce a patch
  const changed = {
    ...edited,
    domain_resolver: 'dns_other',
  };
  assert.deepEqual(computeDnsServerPatch(baseWithObjResolver, changed), {
    domain_resolver: 'dns_other',
    path: null,
  });

  const baseWithExtra = {
    tag: 'dns_proxy',
    type: 'https',
    server: '1.1.1.1',
    domain_resolver: { server: 'dns_direct', strategy: 'ipv4_only' },
  };
  assert.deepEqual(computeDnsServerPatch(baseWithExtra, edited), {
    domain_resolver: 'dns_direct',
  });
});

test('applyDnsServersOverlayList and synthesizeDnsServers merge by tag and preserve non-empty semantics', () => {
  const baseContent = {
    dns: {
      servers: [
        { tag: 'dns_direct', type: 'local' },
        { tag: 'dns_proxy', type: 'https', server: '1.1.1.1', path: '/dns-query' },
      ],
    },
  };
  assert.equal(getBaseDnsServers(baseContent).length, 2);

  const mergedServer = mergeDnsServerPatch(baseContent.dns.servers[1], {
    tag: 'ignored',
    path: null,
    server: '8.8.8.8',
  });
  assert.deepEqual(mergedServer, { tag: 'dns_proxy', type: 'https', server: '8.8.8.8' });

  const applied = applyDnsServersOverlayList(baseContent.dns.servers, {
    suppress: ['dns_direct'],
    patch: { dns_proxy: { server: '8.8.8.8', path: null } },
    add: [{ tag: 'dns_custom', type: 'local' }],
  });
  assert.deepEqual(applied, [
    { tag: 'dns_proxy', type: 'https', server: '8.8.8.8' },
    { tag: 'dns_custom', type: 'local' },
  ]);

  const target = {};
  synthesizeDnsServers(target, { suppress: [], patch: {}, add: [] }, false);
  assert.equal(Object.hasOwn(target, 'servers'), false);
});
