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

export function prefersReducedMotion() {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

export function formatDateTime(value) {
  if (!value) return '-';
  return String(value).replace('T', ' ').replace('Z', '').substring(0, 19);
}
