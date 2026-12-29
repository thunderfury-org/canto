// In-memory draft state for an authenticated template editing session.
// The saved template on the server stays untouched until an explicit save.

import { cloneJson } from './jsonUtils.js';
import { normalizeTemplateContent } from './templateDocument.js';
import {
  baseTemplateOf,
  beginModuleOverride,
  clearModuleOverride,
  defaultDerivedName,
  findDerivedTemplates,
  isDerivedTemplate,
  normalizeOverlay,
  setModuleOverride,
  synthesizeTemplateContent,
} from './templateOverlay.js';

export function createTemplateSession() {
  return { byId: {} };
}

export function viewOf(template) {
  if (isDerivedTemplate(template)) {
    return {
      name: template?.name ?? '',
      description: template?.description ?? '',
      baseTemplateId: template.baseTemplateId.trim(),
      overlay: normalizeOverlay(template?.overlay),
    };
  }
  return {
    name: template?.name ?? '',
    description: template?.description ?? '',
    baseTemplateId: null,
    content: cloneJson(template?.content ?? {}),
  };
}

export function isDirty(session, template) {
  const entry = session?.byId?.[template?.id];
  if (!entry?.userTouched || !template) return false;
  return !sameView(viewOf(template), entry.programmatic);
}

export function isStale(session, id) {
  return !!session?.byId?.[id]?.stale;
}

export function isMissing(session, id) {
  return !!session?.byId?.[id]?.missing;
}

export function dirtyIds(session, templates) {
  return (templates || [])
    .filter((template) => isDirty(session, template))
    .map((template) => template.id);
}

export function adoptTemplate(session, template) {
  if (!template?.id) return session;
  return put(session, template.id, cleanEntry(template));
}

export function forgetTemplate(session, id) {
  if (!session?.byId?.[id]) return session;
  const byId = { ...session.byId };
  delete byId[id];
  return { byId };
}

// Programmatic normalization and migration.
// Before any user edit, the baseline follows the editor.
// After a user edit, `rewrite` is applied to the baseline only, so those
// rewrites do not themselves keep an undone edit dirty.
export function noteProgrammaticRewrite(session, template, rewrite) {
  if (!template?.id) return session;
  if (isDerivedTemplate(template)) return session;
  const existing = session?.byId?.[template.id];
  if (existing?.programmatic?.baseTemplateId) return session;
  if (!existing || !existing.userTouched) {
    const programmatic = viewOf(template);
    if (existing && sameView(existing.programmatic, programmatic)) return session;
    const entry = existing ?? cleanEntry(template);
    return put(session, template.id, { ...entry, programmatic });
  }
  if (typeof rewrite !== 'function') return session;
  const rewritten = rewrite(cloneJson(existing.programmatic.content));
  const programmatic = {
    name: existing.programmatic.name,
    description: existing.programmatic.description,
    baseTemplateId: null,
    content: cloneJson(rewritten ?? existing.programmatic.content),
  };
  if (sameView(existing.programmatic, programmatic)) return session;
  return put(session, template.id, { ...existing, programmatic });
}

export function noteUserEdit(session, template) {
  if (!template?.id) return session;
  const entry = session?.byId?.[template.id] ?? cleanEntry(template);
  if (entry.userTouched) return session;
  return put(session, template.id, { ...entry, userTouched: true });
}

export function dirtyDerivedChildren(session, templates, baseId) {
  return findDerivedTemplates(baseId, templates).filter((child) => isDirty(session, child));
}

export function buildSaveBody(session, template, { force = false, derivedTemplates = [] } = {}) {
  const entry = session?.byId?.[template.id];
  const body = isDerivedTemplate(template)
    ? {
        name: template?.name ?? '',
        description: template?.description ?? '',
        baseTemplateId: template.baseTemplateId.trim(),
        overlay: normalizeOverlay(template?.overlay),
        force: !!force,
      }
    : {
        name: template?.name ?? '',
        description: template?.description ?? '',
        content: cloneJson(template?.content ?? {}),
        force: !!force,
      };
  const baseUpdatedAt = entry ? entry.baseUpdatedAt : (template?.updatedAt ?? null);
  if (baseUpdatedAt != null) {
    body.baseUpdatedAt = baseUpdatedAt;
  }
  if (
    !isDerivedTemplate(template) &&
    Array.isArray(derivedTemplates) &&
    derivedTemplates.length > 0
  ) {
    body.derivedUpdates = derivedTemplates.map((child) => {
      const childEntry = session?.byId?.[child.id];
      const item = {
        id: child.id,
        name: child?.name ?? '',
        description: child?.description ?? '',
        overlay: normalizeOverlay(child?.overlay),
        force: !!force,
      };
      const childBaseUpdatedAt = childEntry ? childEntry.baseUpdatedAt : (child?.updatedAt ?? null);
      if (childBaseUpdatedAt != null) {
        item.baseUpdatedAt = childBaseUpdatedAt;
      }
      return item;
    });
  }
  return body;
}

function applySaveSuccess(session, template, sent, updatedAt) {
  const sentView = viewOf(sent);
  const live = viewOf(template);
  return put(session, template.id, {
    baseUpdatedAt: updatedAt ?? null,
    saved: sentView,
    programmatic: cloneView(sentView),
    userTouched: !sameView(live, sentView),
    stale: false,
    missing: false,
  });
}

function markConflict(session, id) {
  const entry = session?.byId?.[id];
  if (!entry) return session;
  return put(session, id, { ...entry, stale: true, missing: false });
}

function markMissing(session, id) {
  const entry = session?.byId?.[id];
  if (!entry) return session;
  return put(session, id, { ...entry, missing: true, stale: false });
}

export function mergeTemplateList(session, localTemplates, serverTemplates) {
  const nextSession = { byId: { ...(session?.byId || {}) } };
  const nextTemplates = [];
  const serverIds = new Set((serverTemplates || []).map((template) => template.id));

  for (const serverTemplate of serverTemplates || []) {
    const local = (localTemplates || []).find((template) => template.id === serverTemplate.id);
    if (local && isDirty(session, local)) {
      nextTemplates.push(local);
      const entry = session.byId[local.id];
      const stale = (serverTemplate.updatedAt ?? null) !== (entry?.baseUpdatedAt ?? null);
      nextSession.byId[local.id] = { ...entry, stale, missing: false };
    } else {
      nextTemplates.push(serverTemplate);
      nextSession.byId[serverTemplate.id] = cleanEntry(serverTemplate);
    }
  }

  for (const local of localTemplates || []) {
    if (serverIds.has(local.id) || !isDirty(session, local)) {
      if (!serverIds.has(local.id)) delete nextSession.byId[local.id];
      continue;
    }
    nextTemplates.push(local);
    nextSession.byId[local.id] = {
      ...session.byId[local.id],
      missing: true,
      stale: false,
    };
  }

  return { session: nextSession, templates: nextTemplates };
}

export function discardLocal(session, templates, id) {
  const entry = session?.byId?.[id];
  const current = (templates || []).find((template) => template.id === id);
  if (!entry || !current) return { session, templates, removed: false };
  if (entry.missing) {
    const byId = { ...session.byId };
    delete byId[id];
    return {
      session: { byId },
      templates: templates.filter((template) => template.id !== id),
      removed: true,
    };
  }
  current.name = entry.saved.name;
  current.description = entry.saved.description;
  if (entry.saved.baseTemplateId) {
    current.baseTemplateId = entry.saved.baseTemplateId;
    current.overlay = normalizeOverlay(entry.saved.overlay);
    const base = (templates || []).find((item) => item?.id === entry.saved.baseTemplateId);
    current.content = synthesizeTemplateContent(
      base?.content ?? current.content ?? {},
      current.overlay,
    );
  } else {
    delete current.baseTemplateId;
    delete current.overlay;
    current.content = cloneJson(entry.saved.content);
    for (const child of templates || []) {
      if (child?.baseTemplateId === id) {
        child.content = synthesizeTemplateContent(current.content, child.overlay);
      }
    }
  }
  return {
    session: put(session, id, {
      ...entry,
      programmatic: cloneView(entry.saved),
      userTouched: false,
      stale: false,
      missing: false,
    }),
    templates: [...templates],
    removed: false,
  };
}

export function discardAllTemplatesLocal(session, templates) {
  let nextSession = session;
  let nextTemplates = templates;
  const orderedIds = dirtyIds(nextSession, nextTemplates).sort((leftId, rightId) => {
    const leftTpl = (nextTemplates || []).find((item) => item?.id === leftId);
    const rightTpl = (nextTemplates || []).find((item) => item?.id === rightId);
    return Number(isDerivedTemplate(leftTpl)) - Number(isDerivedTemplate(rightTpl));
  });
  for (const id of orderedIds) {
    const applied = discardLocal(nextSession, nextTemplates, id);
    nextSession = applied.session;
    nextTemplates = applied.templates;
  }
  return { session: nextSession, templates: nextTemplates };
}

export function buildCreateTemplateBody(payload, templates, defaultContent) {
  const hasBase =
    typeof payload?.baseTemplateId === 'string' && payload.baseTemplateId.trim().length > 0;
  const base = hasBase ? (templates || []).find((t) => t.id === payload.baseTemplateId) : null;
  if (hasBase) {
    return {
      hasBase: true,
      base,
      body: {
        name: payload.name || defaultDerivedName(base),
        description: payload.description ?? '基于基础模板派生的配置变体',
        baseTemplateId: payload.baseTemplateId.trim(),
        overlay: normalizeOverlay(payload.overlay),
      },
    };
  }
  return {
    hasBase: false,
    base: null,
    body: {
      name: payload?.name || `自定义模板 ${(templates || []).length + 1}`,
      description: payload?.description || '新建的自定义配置模板',
      content: cloneJson(payload?.content || defaultContent),
    },
  };
}

export function buildPreviewBody(template, templates, isBaseDirty, sourceIds = [], check = true) {
  if (isDerivedTemplate(template)) {
    const baseTpl = baseTemplateOf(template, templates);
    return {
      baseTemplateId: template.baseTemplateId,
      overlay: normalizeOverlay(template.overlay),
      ...(baseTpl && isBaseDirty(baseTpl.id) ? { baseContent: baseTpl.content } : {}),
      sourceIds,
      check,
    };
  }
  return { content: template?.content, sourceIds, check };
}

export function detachTemplateLocal(templates, id) {
  const template = (templates || []).find((t) => t.id === id);
  if (!template) return false;
  const base = baseTemplateOf(template, templates);
  const materialized = synthesizeTemplateContent(
    base?.content ?? template.content ?? {},
    template.overlay,
  );
  delete template.baseTemplateId;
  delete template.overlay;
  template.content = materialized;
  template.updatedAt = new Date().toISOString();
  return true;
}

export function resynthesizeDerivedChildren(templates, baseId) {
  if (!Array.isArray(templates) || !baseId) return false;
  const base = templates.find((item) => item?.id === baseId);
  if (!base || isDerivedTemplate(base)) return false;
  let changed = false;
  for (const child of templates) {
    if (child?.baseTemplateId === baseId) {
      child.content = synthesizeTemplateContent(base.content ?? {}, child.overlay);
      changed = true;
    }
  }
  return changed;
}

export function normalizeTemplateDraftContent(template, templates) {
  if (!template?.content || isDerivedTemplate(template)) return false;
  const normalized = normalizeTemplateContent(template.content);
  if (JSON.stringify(normalized) === JSON.stringify(template.content)) return false;
  template.content = normalized;
  resynthesizeDerivedChildren(templates, template.id);
  return true;
}

export function updateDerivedTemplateOverlay(templates, tplId, overlay) {
  const tpl = (templates || []).find((item) => item?.id === tplId);
  if (!tpl || !isDerivedTemplate(tpl)) return false;
  const baseContent = baseTemplateOf(tpl, templates)?.content ?? tpl.content ?? {};
  tpl.overlay = normalizeOverlay(overlay);
  tpl.content = synthesizeTemplateContent(baseContent, tpl.overlay);
  return true;
}

export function updateTemplateModuleOverride(templates, tplId, action, key, value) {
  const tpl = (templates || []).find((item) => item?.id === tplId);
  if (!tpl) return false;
  if (isDerivedTemplate(tpl)) {
    const baseContent = baseTemplateOf(tpl, templates)?.content ?? tpl.content ?? {};
    const nextOverlay =
      action === 'begin'
        ? beginModuleOverride(tpl.overlay, baseContent, key)
        : action === 'clear'
          ? clearModuleOverride(tpl.overlay, key)
          : setModuleOverride(tpl.overlay, key, value);
    return updateDerivedTemplateOverlay(templates, tplId, nextOverlay);
  }
  if (action !== 'set') return false;
  const content = { ...(tpl.content || {}) };
  if (value == null) delete content[key];
  else content[key] = value;
  tpl.content = content;
  resynthesizeDerivedChildren(templates, tplId);
  return true;
}

export function applyRemoteDiscard(session, templates, id, { status, template }) {
  if (status === 404) {
    const byId = { ...(session?.byId || {}) };
    delete byId[id];
    return {
      ok: true,
      session: { byId },
      templates: (templates || []).filter((item) => item.id !== id),
    };
  }
  if (status !== 200 || !template) {
    return { ok: false, session, templates };
  }
  const nextTemplates = (templates || []).map((item) => (item.id === id ? template : item));
  if (!isDerivedTemplate(template)) {
    for (const child of nextTemplates) {
      if (child?.baseTemplateId === template.id) {
        child.content = synthesizeTemplateContent(template.content, child.overlay);
      }
    }
  }
  return {
    ok: true,
    session: adoptTemplate(session, template),
    templates: nextTemplates,
  };
}

export function applyCascadePlanToTemplates(
  session,
  templates,
  resynthesizedById,
  markDirty = true,
) {
  let nextSession = session;
  const nextTemplates = (templates || []).map((child) => {
    const entry = child?.id ? resynthesizedById?.get(child.id) : null;
    if (!entry) return child;
    if (entry.overlayChanged) {
      child.overlay = entry.overlay;
    }
    child.content = entry.content;
    if (markDirty && entry.overlayChanged) {
      nextSession = noteUserEdit(nextSession, child);
    }
    return child;
  });
  return { session: nextSession, templates: nextTemplates };
}

export function applySavedTemplateToList(session, templates, updated, updatedDerived = []) {
  if (!Array.isArray(templates)) return templates;
  const freshMap = new Map();
  for (const item of updatedDerived || []) {
    if (item?.id) freshMap.set(item.id, item);
  }
  const applyOne = (target, server) => {
    if (!target || !server) return;
    target.updatedAt = server.updatedAt ?? target.updatedAt;
    if (!isDirty(session, target)) {
      if (server.baseTemplateId) {
        target.baseTemplateId = server.baseTemplateId;
        target.overlay = server.overlay;
      } else {
        delete target.baseTemplateId;
        delete target.overlay;
      }
      if (server.content) target.content = server.content;
    }
  };
  if (updated?.id) {
    const target = templates.find((t) => t.id === updated.id);
    applyOne(target, updated);
    if (target && !isDerivedTemplate(target)) {
      for (const child of templates) {
        if (child.baseTemplateId === target.id) {
          const fresh = freshMap.get(child.id);
          if (fresh?.template) {
            applyOne(child, fresh.template);
          } else {
            if (fresh?.updatedAt) child.updatedAt = fresh.updatedAt;
            child.content = synthesizeTemplateContent(target.content, child.overlay);
          }
        }
      }
    }
  }
  return [...templates];
}

export function applySavedBatchToList(session, templates, results) {
  let nextTemplates = templates;
  for (const item of results || []) {
    const updated = 'updated' in item ? item.updated : null;
    const updatedDerived = 'updatedDerived' in item ? item.updatedDerived : [];
    if (!item.ok || !updated) continue;
    nextTemplates = applySavedTemplateToList(session, nextTemplates, updated, updatedDerived);
  }
  return Array.isArray(nextTemplates) ? [...nextTemplates] : nextTemplates;
}

export async function commitTemplateSave({
  fetchImpl,
  session,
  template,
  derivedTemplates = [],
  force = false,
  sent = undefined,
}) {
  const children = !isDerivedTemplate(template)
    ? (derivedTemplates || []).filter(
        (child) => child?.id && (sent?.derivedUpdates ? true : isDirty(session, child)),
      )
    : [];
  const payload = sent ?? buildSaveBody(session, template, { force, derivedTemplates: children });
  const childSnapshots = children.map((child, idx) => {
    const sentChild = Array.isArray(payload.derivedUpdates) ? payload.derivedUpdates[idx] : null;
    return {
      template: child,
      sent: sentChild
        ? { ...sentChild, baseTemplateId: child.baseTemplateId }
        : buildSaveBody(session, child, { force }),
    };
  });
  let res;
  try {
    res = await fetchImpl(`/api/templates/${template.id}`, {
      method: 'PUT',
      body: JSON.stringify(payload),
    });
  } catch (error) {
    return { ok: false, status: 0, sent: payload, session, error };
  }
  if (res.status === 409) {
    let nextSession = markConflict(session, template.id);
    for (const child of childSnapshots) {
      nextSession = markConflict(nextSession, child.template.id);
    }
    return {
      ok: false,
      status: 409,
      sent: payload,
      session: nextSession,
      errorMessage: await readError(res),
    };
  }
  if (res.status === 404) {
    return {
      ok: false,
      status: 404,
      sent: payload,
      session: markMissing(session, template.id),
      errorMessage: await readError(res),
    };
  }
  if (!res.ok) {
    return {
      ok: false,
      status: res.status,
      sent: payload,
      session,
      errorMessage: await readError(res),
    };
  }
  const updated = await res.json();
  let nextSession = applySaveSuccess(session, template, payload, updated?.updatedAt ?? null);
  const updatedDerived = [];
  if (childSnapshots.length > 0) {
    const headerStamps = readDerivedUpdatedAtHeader(res);
    const freshMap = new Map();
    const headerCoversAll = childSnapshots.every((child) => headerStamps.has(child.template.id));
    if (!headerCoversAll) {
      try {
        const listRes = await fetchImpl('/api/templates');
        if (listRes?.ok) {
          const list = await listRes.json();
          if (Array.isArray(list)) {
            for (const item of list) {
              if (item?.id) freshMap.set(item.id, item);
            }
          }
        }
      } catch {}
    }
    for (const child of childSnapshots) {
      const fresh = freshMap.get(child.template.id) || null;
      const resolvedStamp = fresh?.updatedAt ?? headerStamps.get(child.template.id) ?? null;
      const childUpdatedAt = resolvedStamp ?? child.template.updatedAt ?? null;
      nextSession = applySaveSuccess(nextSession, child.template, child.sent, childUpdatedAt);
      if (!resolvedStamp) {
        nextSession = markConflict(nextSession, child.template.id);
      }
      updatedDerived.push({
        id: child.template.id,
        template: fresh,
        updatedAt: childUpdatedAt,
      });
    }
  }
  return {
    ok: true,
    status: res.status,
    sent: payload,
    updated,
    updatedDerived,
    session: nextSession,
  };
}

export async function saveAllDrafts({ fetchImpl, session, templates }) {
  const dirtyList = dirtyIds(session, templates);
  const dirtySet = new Set(dirtyList);
  const planned = [];
  for (const id of dirtyList) {
    const template = (templates || []).find((item) => item.id === id);
    if (!template) {
      planned.push({ id, template: null, children: [], sent: null });
      continue;
    }
    if (isDerivedTemplate(template) && dirtySet.has(template.baseTemplateId.trim())) {
      continue;
    }
    const children = isDerivedTemplate(template)
      ? []
      : dirtyDerivedChildren(session, templates, template.id);
    planned.push({
      id,
      template,
      children,
      sent: buildSaveBody(session, template, { force: false, derivedTemplates: children }),
    });
  }
  let next = session;
  const results = [];
  for (const item of planned) {
    if (!item.template || !item.sent) {
      results.push({ ok: false, status: 404, id: item.id });
      continue;
    }
    const result = await commitTemplateSave({
      fetchImpl,
      session: next,
      template: item.template,
      derivedTemplates: item.children,
      sent: item.sent,
    });
    next = result.session;
    if (result.ok) {
      item.template.updatedAt = result.updated?.updatedAt ?? item.template.updatedAt;
      for (const childInfo of result.updatedDerived || []) {
        const childTpl = (templates || []).find((t) => t.id === childInfo.id);
        if (childTpl && childInfo.updatedAt) {
          childTpl.updatedAt = childInfo.updatedAt;
        }
      }
    }
    results.push(result);
  }
  return { ok: results.every((result) => result.ok), session: next, results };
}

export async function discardTemplateRemote({
  fetchImpl,
  session,
  templates,
  id,
  cascadeIds = [],
}) {
  let res;
  try {
    res = await fetchImpl(`/api/templates/${id}`);
  } catch (error) {
    return { ok: false, status: 0, session, templates, error };
  }
  if (res.status !== 200 && res.status !== 404) {
    return {
      ok: false,
      status: res.status,
      session,
      templates,
      errorMessage: await readError(res),
    };
  }
  const fresh = res.status === 200 ? await res.json() : null;
  let applied = applyRemoteDiscard(session, templates, id, {
    status: res.status,
    template: fresh,
  });
  for (const childId of cascadeIds) {
    if (!applied.ok) break;
    const childRes = await discardTemplateRemote({
      fetchImpl,
      session: applied.session,
      templates: applied.templates,
      id: childId,
    });
    if (childRes.ok) {
      applied = childRes;
    }
  }
  return { ...applied, status: res.status };
}

export async function createTemplateRequest({ fetchImpl, session, templates, body }) {
  let res;
  try {
    res = await fetchImpl('/api/templates', {
      method: 'POST',
      body: JSON.stringify(body),
    });
  } catch (error) {
    return { ok: false, status: 0, session, templates, error, sent: body };
  }
  if (!res.ok) {
    return {
      ok: false,
      status: res.status,
      session,
      templates,
      sent: body,
      errorMessage: await readError(res),
    };
  }
  const created = await res.json();
  return {
    ok: true,
    status: res.status,
    created,
    sent: body,
    session: adoptTemplate(session, created),
    templates: [...(templates || []), created],
  };
}

export async function detachTemplateRequest({
  fetchImpl,
  session,
  templates,
  template,
  force = false,
}) {
  const entry = session?.byId?.[template?.id];
  const payload = {
    name: template?.name ?? '',
    description: template?.description ?? '',
    overlay: normalizeOverlay(template?.overlay),
    force: !!force,
  };
  const baseUpdatedAt = entry ? entry.baseUpdatedAt : (template?.updatedAt ?? null);
  if (baseUpdatedAt != null) {
    payload.baseUpdatedAt = baseUpdatedAt;
  }
  let res;
  try {
    res = await fetchImpl(`/api/templates/${template.id}/detach`, {
      method: 'POST',
      body: JSON.stringify(payload),
    });
  } catch (error) {
    return { ok: false, status: 0, session, templates, error };
  }
  if (res.status === 409) {
    return {
      ok: false,
      status: 409,
      session: markConflict(session, template.id),
      templates,
      errorMessage: await readError(res),
    };
  }
  if (res.status === 404) {
    return {
      ok: false,
      status: 404,
      session: markMissing(session, template.id),
      templates,
      errorMessage: await readError(res),
    };
  }
  if (!res.ok) {
    return {
      ok: false,
      status: res.status,
      session,
      templates,
      errorMessage: await readError(res),
    };
  }
  const detached = await res.json();
  return {
    ok: true,
    status: res.status,
    detached,
    session: adoptTemplate(session, detached),
    templates: (templates || []).map((item) => (item.id === detached.id ? detached : item)),
  };
}

function readDerivedUpdatedAtHeader(res) {
  const map = new Map();
  const raw = res?.headers?.get?.('x-derived-updated-at');
  if (!raw) return map;
  try {
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      for (const item of parsed) {
        if (item?.id && item?.updatedAt) {
          map.set(item.id, item.updatedAt);
        }
      }
    }
  } catch {}
  return map;
}

function cleanEntry(template) {
  const saved = viewOf(template);
  return {
    baseUpdatedAt: template?.updatedAt ?? null,
    saved,
    programmatic: cloneView(saved),
    userTouched: false,
    stale: false,
    missing: false,
  };
}

function put(session, id, entry) {
  return { byId: { ...(session?.byId || {}), [id]: entry } };
}

function cloneView(view) {
  if (view.baseTemplateId) {
    return {
      name: view.name,
      description: view.description,
      baseTemplateId: view.baseTemplateId,
      overlay: normalizeOverlay(view.overlay),
    };
  }
  return {
    name: view.name,
    description: view.description,
    baseTemplateId: null,
    content: cloneJson(view.content),
  };
}

function sameView(left, right) {
  return JSON.stringify(left) === JSON.stringify(right);
}

export function formatTemplateSaveError(result) {
  if (result?.status === 409) return '模板已在其他地方保存。可以放弃，或强制保存。';
  if (result?.status === 404) return '模板已不在服务器上。可以克隆新建，或放弃。';
  if (result?.status === 0) {
    return '保存模板失败: ' + (result.error?.message || result.error || '网络错误');
  }
  return '保存模板失败: ' + (result?.errorMessage || `HTTP ${result?.status || ''}`);
}

async function readError(res) {
  try {
    const data = await res.json();
    return data.error || `HTTP ${res.status}`;
  } catch {
    return `HTTP ${res.status}`;
  }
}
