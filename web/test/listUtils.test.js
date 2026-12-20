import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  createListKeyTracker,
  createStableKeyResolver,
  createZonedDragHandlers,
  formatDateTime,
  formatLocalDateTime,
} from '../src/data/listUtils.js';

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

test('createListKeyTracker keeps keys stable across cloneJson edits, move, remove, and add', () => {
  const tracker = createListKeyTracker('node_group');
  const list1 = [{ tag: 'HK' }, { tag: 'JP' }, { tag: 'US' }];
  const keys1 = tracker.sync(list1);
  assert.equal(keys1.length, 3);
  assert.equal(new Set(keys1).size, 3);

  // Immutable edit (cloneJson creates brand new objects) keeps exact keys
  const list2 = [{ tag: 'HK-2' }, { tag: 'JP' }, { tag: 'US' }];
  const keys2 = tracker.sync(list2);
  assert.deepEqual(keys2, keys1);

  // Move 0 -> 2 with cloned array moves key[0] to index 2
  tracker.noteMove(0, 2);
  const list3 = [{ tag: 'JP' }, { tag: 'US' }, { tag: 'HK-2' }];
  const keys3 = tracker.sync(list3);
  assert.deepEqual(keys3, [keys1[1], keys1[2], keys1[0]]);

  // Pending remove cancelled (length unchanged on next edit) keeps current keys
  tracker.noteRemove(1);
  const list4 = [{ tag: 'JP' }, { tag: 'US-edited' }, { tag: 'HK-2' }];
  const keys4 = tracker.sync(list4);
  assert.deepEqual(keys4, keys3);

  // Confirmed remove at index 1 removes keys3[1]
  tracker.noteRemove(1);
  const list5 = [{ tag: 'JP' }, { tag: 'HK-2' }];
  const keys5 = tracker.sync(list5);
  assert.deepEqual(keys5, [keys3[0], keys3[2]]);

  // Add new item preallocates a key matching synced last item
  const added = { tag: 'SG' };
  const newKey = tracker.keyForNewItem(added);
  const list6 = [{ tag: 'JP' }, { tag: 'HK-2' }, added];
  const keys6 = tracker.sync(list6);
  assert.deepEqual(keys6, [keys5[0], keys5[1], newKey]);
});

test('formatDateTime formats ISO strings and falls back for empty values', () => {
  assert.equal(formatDateTime(''), '-');
  assert.equal(formatDateTime(null), '-');
  assert.equal(formatDateTime('2026-09-16T14:15:30.123Z'), '2026-09-16 14:15:30');
  assert.equal(formatLocalDateTime(''), '-');
  assert.match(
    formatLocalDateTime('2026-09-16T14:15:30.123Z'),
    /^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/,
  );
});

test('createZonedDragHandlers gates drops by zone when zoned and resets on end', () => {
  let state = { dragFrom: -1, dragOver: -1, dragZone: '' };
  const reordered = [];
  const handlers = createZonedDragHandlers({
    getState: () => state,
    setState: (patch) => {
      state = { ...state, ...patch };
    },
    isZoned: () => true,
    onReorder: (from, to, zone) => reordered.push({ from, to, zone }),
  });

  state = { dragFrom: 1, dragOver: -1, dragZone: 'prepend' };
  let prevented = false;
  handlers.onDrop({ preventDefault: () => (prevented = true) }, 0, 'append');
  assert.equal(prevented, false);
  assert.deepEqual(reordered, []);

  handlers.onOver = undefined;
  const dt = { dropEffect: '' };
  handlers.onDragOver({ preventDefault: () => (prevented = true), dataTransfer: dt }, 2, 'prepend');
  assert.equal(prevented, true);
  assert.equal(dt.dropEffect, 'move');
  assert.equal(state.dragOver, 2);

  handlers.onDrop({ preventDefault: () => {} }, 2, 'prepend');
  assert.deepEqual(reordered, [{ from: 1, to: 2, zone: 'prepend' }]);
  assert.deepEqual(state, { dragFrom: -1, dragOver: -1, dragZone: '' });
});
