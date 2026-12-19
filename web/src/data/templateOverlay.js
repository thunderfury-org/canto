import { cloneJson } from './jsonUtils.js';

export const WHOLE_OVERRIDE_MODULES = [
  'inbounds',
  'endpoints',
  'log',
  'experimental',
  'ntp',
  'certificate',
  'services',
];

export const READONLY_INHERITED_SUBTABS = [
  'node_groups',
  'policy_groups',
  'rule_sets',
  'dns',
  'route',
];

const WHOLE_OVERRIDE_SET = new Set(WHOLE_OVERRIDE_MODULES);
const READONLY_INHERITED_SET = new Set(READONLY_INHERITED_SUBTABS);
const ARRAY_MODULES = new Set(['inbounds', 'endpoints', 'services']);

export function isDerivedTemplate(template) {
  return typeof template?.baseTemplateId === 'string' && template.baseTemplateId.trim().length > 0;
}

export function isReadOnlyInheritedSubTab(template, subTab) {
  return isDerivedTemplate(template) && READONLY_INHERITED_SET.has(subTab);
}

export function overriddenModuleMap(overlay) {
  const map = {};
  for (const key of WHOLE_OVERRIDE_MODULES) {
    map[key] = isModuleOverridden(overlay, key);
  }
  return map;
}

export function normalizeOverlay(overlay) {
  const modules = {};
  const rawModules = overlay?.modules;
  if (rawModules && typeof rawModules === 'object' && !Array.isArray(rawModules)) {
    for (const [key, value] of Object.entries(rawModules)) {
      if (!WHOLE_OVERRIDE_SET.has(key)) continue;
      if (value === undefined) continue;
      modules[key] = value === null ? null : cloneJson(value);
    }
  }
  return { modules };
}

export function isModuleOverridden(overlay, key) {
  return Boolean(
    WHOLE_OVERRIDE_SET.has(key) && overlay?.modules && Object.hasOwn(overlay.modules, key),
  );
}

export function defaultModuleValue(key) {
  return ARRAY_MODULES.has(key) ? [] : {};
}

export function synthesizeTemplateContent(baseContent, overlay) {
  const next =
    baseContent && typeof baseContent === 'object' && !Array.isArray(baseContent)
      ? cloneJson(baseContent)
      : {};
  const normalized = normalizeOverlay(overlay);
  for (const [key, value] of Object.entries(normalized.modules)) {
    if (value == null) {
      delete next[key];
    } else {
      next[key] = cloneJson(value);
    }
  }
  return next;
}

export function setModuleOverride(overlay, key, value) {
  if (!WHOLE_OVERRIDE_SET.has(key)) {
    throw new Error(`不支持整块覆写的模块: ${key}`);
  }
  const normalized = normalizeOverlay(overlay);
  return {
    modules: {
      ...normalized.modules,
      [key]:
        value === null ? null : cloneJson(value === undefined ? defaultModuleValue(key) : value),
    },
  };
}

export function beginModuleOverride(overlay, baseContent, key) {
  if (!WHOLE_OVERRIDE_SET.has(key)) {
    throw new Error(`不支持整块覆写的模块: ${key}`);
  }
  const existingBase = baseContent?.[key];
  const initialValue = existingBase != null ? cloneJson(existingBase) : defaultModuleValue(key);
  return setModuleOverride(overlay, key, initialValue);
}

export function clearModuleOverride(overlay, key) {
  const normalized = normalizeOverlay(overlay);
  if (!Object.hasOwn(normalized.modules, key)) {
    return normalized;
  }
  const modules = { ...normalized.modules };
  delete modules[key];
  return { modules };
}

export function baseTemplateOf(template, templates) {
  if (!isDerivedTemplate(template)) return null;
  const baseId = template.baseTemplateId.trim();
  return (templates || []).find((item) => item?.id === baseId) || null;
}

export function findDerivedTemplates(baseId, templates) {
  if (!baseId) return [];
  return (templates || []).filter((item) => item?.baseTemplateId === baseId);
}

export function countDerivedTemplates(baseId, templates) {
  return findDerivedTemplates(baseId, templates).length;
}

export function defaultDerivedName(baseTemplate) {
  const baseName = String(baseTemplate?.name || '').trim() || '配置模板';
  return `${baseName} (派生)`;
}
