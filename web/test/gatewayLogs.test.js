import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  MAX_GATEWAY_LOG_ENTRIES,
  appendGatewayLog,
  filterGatewayLogs,
  parseSseLogEvent,
  formatLogsForCopy,
  buildLogStreamUrl,
  getLogLevelBadgeClass,
  getLogStreamBadge,
} from '../src/data/gatewayLogs.js';

test('appendGatewayLog dedupes by seq and caps ring buffer at 500 entries', () => {
  assert.equal(MAX_GATEWAY_LOG_ENTRIES, 500);
  let logs = [];
  logs = appendGatewayLog(logs, { seq: 1, source: 'canto', level: 'info', message: 'boot' });
  logs = appendGatewayLog(logs, { seq: 1, source: 'canto', level: 'info', message: 'dup' });
  assert.equal(logs.length, 1);
  assert.equal(logs[0].message, 'boot');

  for (let i = 2; i <= 510; i++) {
    logs = appendGatewayLog(logs, {
      seq: i,
      source: i % 2 === 0 ? 'sing_box' : 'canto',
      level: 'info',
      message: `line ${i}`,
    });
  }
  assert.equal(logs.length, 500);
  assert.equal(logs[0].seq, 11);
  assert.equal(logs[499].seq, 510);

  // Ignores invalid entries
  assert.equal(appendGatewayLog(logs, null).length, 500);
  assert.equal(appendGatewayLog(logs, { message: 'missing seq' }).length, 500);

  // Inserts out-of-order replay entries sorted by seq
  let reordered = [];
  reordered = appendGatewayLog(reordered, { seq: 1, source: 'canto', level: 'info', message: 'a' });
  reordered = appendGatewayLog(reordered, { seq: 3, source: 'canto', level: 'info', message: 'c' });
  reordered = appendGatewayLog(reordered, {
    seq: 2,
    source: 'sing_box',
    level: 'info',
    message: 'b',
  });
  reordered = appendGatewayLog(reordered, { seq: 4, source: 'canto', level: 'info', message: 'd' });
  assert.deepEqual(
    reordered.map((e) => e.seq),
    [1, 2, 3, 4],
  );
});

test('filterGatewayLogs matches source and level case-insensitively', () => {
  const entries = [
    { seq: 1, source: 'canto', level: 'info', message: 'started' },
    { seq: 2, source: 'sing_box', level: 'warn', message: 'slow dns' },
    { seq: 3, source: 'sing_box', level: 'error', message: 'bind failed' },
    { seq: 4, source: 'canto', level: 'error', message: 'health fail' },
  ];

  assert.equal(filterGatewayLogs(entries, { source: 'all', level: 'all' }).length, 4);
  assert.deepEqual(
    filterGatewayLogs(entries, { source: 'sing_box', level: 'all' }).map((e) => e.seq),
    [2, 3],
  );
  assert.deepEqual(
    filterGatewayLogs(entries, { source: 'all', level: 'ERROR' }).map((e) => e.seq),
    [3, 4],
  );
  assert.deepEqual(
    filterGatewayLogs(entries, { source: 'canto', level: 'error' }).map((e) => e.seq),
    [4],
  );
});

test('parseSseLogEvent parses valid JSON LogEntry and rejects malformed payloads', () => {
  const raw = JSON.stringify({
    seq: 42,
    timestamp: '2026-12-29T01:02:03Z',
    source: 'sing_box',
    level: 'WARN',
    message: 'upstream timeout',
  });
  const parsed = parseSseLogEvent(raw);
  assert.deepEqual(parsed, {
    seq: 42,
    timestamp: '2026-12-29T01:02:03Z',
    source: 'sing_box',
    level: 'warn',
    message: 'upstream timeout',
  });

  assert.equal(parseSseLogEvent('not json'), null);
  assert.equal(parseSseLogEvent(JSON.stringify({ source: 'canto', message: 'no seq' })), null);
  assert.equal(parseSseLogEvent(''), null);
});

test('formatLogsForCopy formats visible entries into readable plain text lines', () => {
  const text = formatLogsForCopy([
    {
      seq: 1,
      timestamp: '2026-12-29T01:02:03Z',
      source: 'canto',
      level: 'info',
      message: 'gateway started',
    },
    {
      seq: 2,
      timestamp: '2026-12-29T01:02:04Z',
      source: 'sing_box',
      level: 'warn',
      message: 'retry lookup',
    },
  ]);
  assert.equal(
    text,
    [
      '[2026-12-29 01:02:03] [canto] [INFO] gateway started',
      '[2026-12-29 01:02:04] [sing_box] [WARN] retry lookup',
    ].join('\n'),
  );
  assert.equal(formatLogsForCopy([]), '');
});

test('buildLogStreamUrl encodes non-default source and level filters', () => {
  assert.equal(buildLogStreamUrl({}), '/api/gateway/logs/stream');
  assert.equal(buildLogStreamUrl({ source: 'all', level: 'all' }), '/api/gateway/logs/stream');
  assert.equal(
    buildLogStreamUrl({ source: 'sing_box', level: '' }),
    '/api/gateway/logs/stream?source=sing_box',
  );
  assert.equal(
    buildLogStreamUrl({ source: 'canto', level: 'warn' }),
    '/api/gateway/logs/stream?source=canto&level=warn',
  );
});

test('getLogLevelBadgeClass assigns clear tones per log level', () => {
  assert.match(getLogLevelBadgeClass('error'), /rose/);
  assert.match(getLogLevelBadgeClass('warn'), /amber/);
  assert.match(getLogLevelBadgeClass('debug'), /slate/);
  assert.match(getLogLevelBadgeClass('info'), /brand/);
});

test('getLogStreamBadge maps all SSE connection states with ellipses for active transitions', () => {
  assert.equal(getLogStreamBadge('connected').label, '已连接');
  assert.equal(getLogStreamBadge('connecting').label, '连接中…');
  assert.equal(getLogStreamBadge('reconnecting').label, '重连中…');
  assert.equal(getLogStreamBadge('error').label, '连接异常');
  assert.equal(getLogStreamBadge('disconnected').label, '已断开');
});
