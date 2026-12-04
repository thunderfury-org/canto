import assert from 'node:assert/strict';
import { test } from 'node:test';
import { createStableKeyResolver, formatDateTime } from '../src/data/listUtils.js';

test('createStableKeyResolver preserves identity across reordering and deletion', () => {
  const resolveKey = createStableKeyResolver('group');
  const a = { tag: 'A' };
  const b = { tag: 'B' };
  const keyA = resolveKey(a, 0);
  const keyB = resolveKey(b, 1);

  assert.notEqual(keyA, keyB);
  assert.equal(resolveKey(a, 1), keyA);
  assert.equal(resolveKey(b, 0), keyB);
  assert.equal(resolveKey(null, 2), 'group_idx_2');
});

test('formatDateTime formats ISO strings and falls back for empty values', () => {
  assert.equal(formatDateTime(''), '-');
  assert.equal(formatDateTime(null), '-');
  assert.equal(formatDateTime('2026-09-16T14:15:30.123Z'), '2026-09-16 14:15:30');
});
