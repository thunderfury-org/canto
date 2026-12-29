import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  buildQrSvgModel,
  buildSingBoxImportUrl,
  classifySubscriptionUrlReachability,
  resolveStudioSubscriptionUrl,
} from '../src/data/profileShare.js';

test('resolveStudioSubscriptionUrl resolves explicit publicUrl, wildcard fallback, and origin join', () => {
  assert.equal(
    resolveStudioSubscriptionUrl(
      { token: 'tok_1', publicUrl: 'https://studio.example.com/sub/tok_1' },
      'http://192.168.1.10:5800',
    ),
    'https://studio.example.com/sub/tok_1',
  );
  assert.equal(
    resolveStudioSubscriptionUrl(
      { token: 'tok_2', publicUrl: 'http://0.0.0.0:5800/sub/tok_2' },
      'http://192.168.1.10:5800/',
    ),
    'http://192.168.1.10:5800/sub/tok_2',
  );
  assert.equal(
    resolveStudioSubscriptionUrl(
      { token: 'tok_3', publicUrl: 'http://[::]:5800/sub/tok_3' },
      'https://canto.lan:5800/',
    ),
    'https://canto.lan:5800/sub/tok_3',
  );
  assert.equal(
    resolveStudioSubscriptionUrl({ token: 'tok_4' }, 'http://192.168.1.10:5800/'),
    'http://192.168.1.10:5800/sub/tok_4',
  );
  assert.equal(resolveStudioSubscriptionUrl({ token: 'tok_5' }, ''), '/sub/tok_5');
  assert.equal(resolveStudioSubscriptionUrl({}, 'http://192.168.1.10:5800'), '');
  assert.equal(resolveStudioSubscriptionUrl(null, 'http://192.168.1.10:5800'), '');
});

test('buildSingBoxImportUrl encodes url and optional profile name', () => {
  const url = 'https://canto.example.com/sub/tok_abc?v=1&mode=full';
  assert.equal(
    buildSingBoxImportUrl(url, '家用网关 #1 & 手机'),
    `sing-box://import-remote-profile?url=${encodeURIComponent(url)}#${encodeURIComponent('家用网关 #1 & 手机')}`,
  );
  assert.equal(
    buildSingBoxImportUrl(`  ${url}  `, '   '),
    `sing-box://import-remote-profile?url=${encodeURIComponent(url)}`,
  );
  assert.equal(
    buildSingBoxImportUrl(url),
    `sing-box://import-remote-profile?url=${encodeURIComponent(url)}`,
  );
  assert.equal(buildSingBoxImportUrl('   ', '测试'), '');
  assert.equal(buildSingBoxImportUrl(''), '');
});

test('classifySubscriptionUrlReachability distinguishes https, http, unreachable, and invalid urls', () => {
  assert.deepEqual(classifySubscriptionUrlReachability('https://canto.example.com/sub/tok_1'), {
    status: 'ok',
    level: 'none',
    message: '',
  });

  const lanHttp = classifySubscriptionUrlReachability('http://192.168.1.10:5800/sub/tok_1');
  assert.equal(lanHttp.status, 'http');
  assert.equal(lanHttp.level, 'info');
  assert.match(lanHttp.message, /HTTP/);

  const tailscaleHttp = classifySubscriptionUrlReachability('http://100.64.0.10:5800/sub/tok_1');
  assert.equal(tailscaleHttp.status, 'http');
  assert.equal(tailscaleHttp.level, 'info');

  for (const unreachable of [
    'http://localhost:5800/sub/tok_1',
    'https://sub.localhost/sub/tok_1',
    'http://127.0.0.1:5800/sub/tok_1',
    'http://127.1.2.3:5800/sub/tok_1',
    'http://[::1]:5800/sub/tok_1',
    'http://0.0.0.0:5800/sub/tok_1',
    'http://[::]:5800/sub/tok_1',
  ]) {
    const res = classifySubscriptionUrlReachability(unreachable);
    assert.equal(res.status, 'unreachable', `expected unreachable for ${unreachable}`);
    assert.equal(res.level, 'warning', `expected warning for ${unreachable}`);
    assert.match(res.message, /\[web\]\.public_url/);
  }

  for (const invalid of ['', 'not-a-url', 'ftp://example.com/sub/tok_1', '/sub/tok_1']) {
    const res = classifySubscriptionUrlReachability(invalid);
    assert.equal(res.status, 'invalid', `expected invalid for ${invalid}`);
    assert.equal(res.level, 'warning', `expected warning for ${invalid}`);
  }
});

test('buildQrSvgModel outputs merged dark segments respecting 4-module quiet zone', () => {
  assert.equal(buildQrSvgModel(''), null);
  assert.equal(buildQrSvgModel(null), null);

  const model = buildQrSvgModel(
    'sing-box://import-remote-profile?url=https%3A%2F%2Fcanto.example.com%2Fsub%2Ftok_1#Home',
    { ecc: 'M', border: 4 },
  );
  assert.ok(model);
  assert.ok(Number.isInteger(model.size) && model.size > 8);
  assert.ok(model.path.length > 0);

  const pattern = /M(\d+) (\d+)h(\d+)v1h-\3z/g;
  let segmentCount = 0;
  for (const match of model.path.matchAll(pattern)) {
    const x = Number(match[1]);
    const y = Number(match[2]);
    const len = Number(match[3]);
    assert.ok(len >= 1);
    assert.ok(
      x >= 4 && x + len <= model.size - 4,
      `horizontal quiet zone violated at (${x}, ${y}, ${len})`,
    );
    assert.ok(y >= 4 && y < model.size - 4, `vertical quiet zone violated at (${x}, ${y})`);
    segmentCount += 1;
  }
  assert.ok(segmentCount > 0);
  assert.equal(model.path.replace(pattern, ''), '');
});
