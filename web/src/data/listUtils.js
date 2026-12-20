/**
 * Shared UI list utilities: stable object-identity keys, reduced-motion check,
 * and consistent timestamp formatting.
 */

export function createStableKeyResolver(prefix = 'item') {
  const keyMap = new WeakMap();
  let nextKeyId = 1;
  return function getKey(item, index) {
    if (item && typeof item === 'object') {
      let key = keyMap.get(item);
      if (!key) {
        key = `${prefix}_${nextKeyId++}`;
        keyMap.set(item, key);
      }
      return key;
    }
    return `${prefix}_idx_${index}`;
  };
}

/**
 * Track stable row keys across immutable list replacements (e.g. cloneJson),
 * while preserving key identity across move, remove, and add operations.
 */
export function createListKeyTracker(prefix = 'item') {
  const keyMap = new WeakMap();
  let prevItems = [];
  let prevKeys = [];
  let pendingOp = null;
  let nextKeyId = 1;

  function allocateKey() {
    return `${prefix}_${nextKeyId++}`;
  }

  function mappedKey(item) {
    return item && typeof item === 'object' ? keyMap.get(item) : null;
  }

  return {
    sync(items) {
      const list = Array.isArray(items) ? items : [];
      if (list === prevItems && list.length === prevKeys.length) {
        return prevKeys;
      }

      const op = pendingOp;
      pendingOp = null;
      const nextKeys = new Array(list.length);

      let allMapped = list.length > 0;
      for (let i = 0; i < list.length; i++) {
        const existing = mappedKey(list[i]);
        if (!existing) {
          allMapped = false;
          break;
        }
        nextKeys[i] = existing;
      }

      if (!allMapped) {
        if (op?.type === 'move' && list.length === prevKeys.length) {
          const movedKeys = prevKeys.slice();
          if (
            op.from >= 0 &&
            op.from < movedKeys.length &&
            op.to >= 0 &&
            op.to < movedKeys.length
          ) {
            const [moved] = movedKeys.splice(op.from, 1);
            movedKeys.splice(op.to, 0, moved);
          }
          for (let i = 0; i < list.length; i++) {
            nextKeys[i] = movedKeys[i] || allocateKey();
          }
        } else if (
          op?.type === 'remove' &&
          list.length === prevKeys.length - 1 &&
          op.index >= 0 &&
          op.index < prevKeys.length
        ) {
          const remaining = prevKeys.slice();
          remaining.splice(op.index, 1);
          for (let i = 0; i < list.length; i++) {
            nextKeys[i] = remaining[i] || allocateKey();
          }
        } else if (list.length === prevKeys.length) {
          for (let i = 0; i < list.length; i++) {
            nextKeys[i] = prevKeys[i] || allocateKey();
          }
        } else if (list.length === prevKeys.length + 1) {
          for (let i = 0; i < prevKeys.length; i++) {
            nextKeys[i] = prevKeys[i] || allocateKey();
          }
          nextKeys[list.length - 1] = mappedKey(list[list.length - 1]) || allocateKey();
        } else {
          for (let i = 0; i < list.length; i++) {
            nextKeys[i] = mappedKey(list[i]) || allocateKey();
          }
        }
      }

      for (let i = 0; i < list.length; i++) {
        const item = list[i];
        if (item && typeof item === 'object') {
          keyMap.set(item, nextKeys[i]);
        }
      }

      prevItems = list;
      prevKeys = nextKeys;
      return nextKeys;
    },
    keyForNewItem(item) {
      const existing = mappedKey(item);
      if (existing) return existing;
      const key = allocateKey();
      if (item && typeof item === 'object') {
        keyMap.set(item, key);
      }
      return key;
    },
    noteMove(from, to) {
      pendingOp = { type: 'move', from, to };
    },
    noteRemove(index) {
      pendingOp = { type: 'remove', index };
    },
  };
}

export function prefersReducedMotion() {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

const dateTimeFormatter = new Intl.DateTimeFormat('sv-SE', {
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  hour12: false,
  timeZone: 'UTC',
});

export function formatDateTime(value) {
  if (!value) return '-';
  const date = new Date(value);
  if (!Number.isNaN(date.getTime())) {
    return dateTimeFormatter.format(date);
  }
  return String(value).replace('T', ' ').replace('Z', '').substring(0, 19);
}

const localDateTimeFormatter = new Intl.DateTimeFormat('sv-SE', {
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  second: '2-digit',
  hour12: false,
});

export function formatLocalDateTime(value) {
  if (!value) return '-';
  const date = new Date(value);
  if (!Number.isNaN(date.getTime())) {
    return localDateTimeFormatter.format(date);
  }
  return String(value).replace('T', ' ').replace('Z', '').substring(0, 19);
}

export function createZonedDragHandlers({ getState, setState, isZoned, onReorder }) {
  function reset() {
    setState({ dragFrom: -1, dragOver: -1, dragZone: '' });
  }
  return {
    onDragStart(event, index, zone = '') {
      event.dataTransfer.effectAllowed = 'move';
      event.dataTransfer.setData('text/plain', String(index));
      const row = event.currentTarget?.closest?.('[role="listitem"]');
      if (row && event.dataTransfer.setDragImage) {
        event.dataTransfer.setDragImage(row, 24, Math.round(row.offsetHeight / 2) || 20);
      }
      setTimeout(() => {
        setState({ dragFrom: index, dragZone: zone });
      }, 0);
    },
    onDragOver(event, index, zone = '') {
      if (isZoned() && getState().dragZone !== zone) return;
      event.preventDefault();
      if (event.dataTransfer) {
        event.dataTransfer.dropEffect = 'move';
      }
      setState({ dragOver: index });
    },
    onDrop(event, index, zone = '') {
      if (isZoned() && getState().dragZone !== zone) return;
      event.preventDefault();
      const { dragFrom } = getState();
      reset();
      if (dragFrom < 0 || dragFrom === index) return;
      onReorder(dragFrom, index, zone);
    },
    onDragEnd: reset,
  };
}
