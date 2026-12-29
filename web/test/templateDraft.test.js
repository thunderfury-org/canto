import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  adoptTemplate,
  applyRemoteDiscard,
  buildPreviewBody,
  buildSaveBody,
  commitTemplateSave,
  createTemplateRequest,
  createTemplateSession,
  detachTemplateRequest,
  discardAllTemplatesLocal,
  discardLocal,
  discardTemplateRemote,
  formatTemplateSaveError,
  isDirty,
  isMissing,
  isStale,
  mergeTemplateList,
  normalizeTemplateDraftContent,
  noteProgrammaticRewrite,
  noteUserEdit,
  resynthesizeDerivedChildren,
  saveAllDrafts,
} from '../src/data/templateDraft.js';

function template(overrides = {}) {
  return {
    id: 'tpl_1',
    name: '网关模板',
    description: '家里',
    updatedAt: '2026-01-01T00:00:00Z',
    content: { log: { level: 'warn' }, node_groups: [{ tag: '香港', outbounds: ['{(?i)hk}'] }] },
    ...overrides,
  };
}

function sessionFor(tpl) {
  return adoptTemplate(createTemplateSession(), tpl);
}

test('a user edit does not write, and putting the value back is not a draft', () => {
  const tpl = template();
  let session = sessionFor(tpl);
  const calls = [];
  session = noteUserEdit(session, tpl);
  tpl.content.node_groups[0].outbounds = ['{(?i)jp}'];
  assert.equal(isDirty(session, tpl), true);
  assert.equal(calls.length, 0);

  tpl.content.node_groups[0].outbounds = ['{(?i)hk}'];
  assert.equal(isDirty(session, tpl), false);
});

test('programmatic rewrites alone do not create a draft', () => {
  const tpl = template();
  let session = sessionFor(tpl);
  tpl.content = { ...tpl.content, log: { level: 'warn', timestamp: true } };
  session = noteProgrammaticRewrite(session, tpl);
  assert.equal(isDirty(session, tpl), false);

  tpl.name = '改名';
  session = noteUserEdit(session, tpl);
  assert.equal(isDirty(session, tpl), true);
  tpl.content.experimental = { clash_api: { external_controller: '127.0.0.1:9090' } };
  session = noteProgrammaticRewrite(session, tpl, (content) => ({
    ...content,
    experimental: { clash_api: { external_controller: '127.0.0.1:9090' } },
  }));
  assert.equal(isDirty(session, tpl), true);
  tpl.name = '网关模板';
  assert.equal(isDirty(session, tpl), false);
});

test('save sends the click-time snapshot and keeps later edits dirty', async () => {
  const tpl = template();
  let session = sessionFor(tpl);
  tpl.content.node_groups[0].outbounds = ['{(?i)jp}'];
  session = noteUserEdit(session, tpl);

  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  let sentBody;
  const fetchImpl = async (_url, init) => {
    sentBody = JSON.parse(init.body);
    await gate;
    return {
      ok: true,
      status: 200,
      json: async () => ({ ...tpl, updatedAt: '2026-02-01T00:00:00Z', content: sentBody.content }),
    };
  };

  const pending = commitTemplateSave({ fetchImpl, session, template: tpl, force: false });
  tpl.content.node_groups[0].outbounds = ['{(?i)sg}'];
  release();
  const result = await pending;

  assert.equal(sentBody.baseUpdatedAt, '2026-01-01T00:00:00Z');
  assert.equal(sentBody.force, false);
  assert.deepEqual(sentBody.content.node_groups[0].outbounds, ['{(?i)jp}']);
  assert.equal(result.ok, true);
  assert.equal(result.session.byId.tpl_1.baseUpdatedAt, '2026-02-01T00:00:00Z');
  assert.equal(isDirty(result.session, tpl), true);
  assert.deepEqual(tpl.content.node_groups[0].outbounds, ['{(?i)sg}']);
});

test('conflict and not-found keep the editor content', async () => {
  const tpl = template();
  let session = noteUserEdit(sessionFor(tpl), tpl);
  tpl.name = '草稿名';

  const conflict = await commitTemplateSave({
    fetchImpl: async () => ({ ok: false, status: 409, json: async () => ({ error: 'stale' }) }),
    session,
    template: tpl,
  });
  assert.equal(conflict.ok, false);
  assert.equal(isStale(conflict.session, tpl.id), true);
  assert.equal(tpl.name, '草稿名');
  assert.equal(isDirty(conflict.session, tpl), true);

  const missing = await commitTemplateSave({
    fetchImpl: async () => ({ ok: false, status: 404, json: async () => ({ error: 'missing' }) }),
    session,
    template: tpl,
  });
  assert.equal(isMissing(missing.session, tpl.id), true);
  assert.equal(isStale(missing.session, tpl.id), false);
  assert.equal(tpl.name, '草稿名');
});

test('force save is a distinct request', async () => {
  const tpl = template();
  tpl.name = '草稿';
  const session = noteUserEdit(sessionFor(template()), tpl);
  let sent;
  const result = await commitTemplateSave({
    fetchImpl: async (_url, init) => {
      sent = JSON.parse(init.body);
      return { ok: true, status: 200, json: async () => ({ updatedAt: '2026-06-01T00:00:00Z' }) };
    },
    session,
    template: tpl,
    force: true,
  });
  assert.equal(result.ok, true);
  assert.equal(sent.force, true);
  assert.equal(sent.name, '草稿');
  assert.equal(sent.baseUpdatedAt, '2026-01-01T00:00:00Z');
});

test('reloading the list preserves drafts and marks stale or missing templates', () => {
  const local = template();
  local.name = '草稿名';
  const session = noteUserEdit(sessionFor(template()), local);
  const staleServer = template({ updatedAt: '2026-03-01T00:00:00Z', name: '服务器新名' });
  const cleanServer = template({
    id: 'tpl_clean',
    name: '干净',
    updatedAt: '2026-01-02T00:00:00Z',
    content: { log: { level: 'info' } },
  });

  const merged = mergeTemplateList(
    session,
    [local, template({ id: 'tpl_old_clean' })],
    [staleServer, cleanServer],
  );
  assert.equal(merged.templates[0], local);
  assert.equal(merged.templates[0].name, '草稿名');
  assert.equal(isStale(merged.session, 'tpl_1'), true);
  assert.equal(isDirty(merged.session, local), true);
  assert.equal(merged.templates[1].name, '干净');
  assert.equal(
    merged.templates.some((item) => item.id === 'tpl_old_clean'),
    false,
  );

  const gone = mergeTemplateList(session, [local], []);
  assert.equal(gone.templates.length, 1);
  assert.equal(isMissing(gone.session, 'tpl_1'), true);
  assert.equal(gone.templates[0].name, '草稿名');
});

test('local discard puts the saved snapshot back and drops a missing template', () => {
  const saved = template();
  const local = template({ name: '草稿名' });
  const session = noteUserEdit(sessionFor(saved), local);
  const restored = discardLocal(session, [local], local.id);
  assert.equal(restored.templates[0].name, '网关模板');
  assert.equal(isDirty(restored.session, restored.templates[0]), false);

  const missingSession = {
    byId: {
      tpl_1: { ...session.byId.tpl_1, missing: true },
    },
  };
  const dropped = discardLocal(missingSession, [local], local.id);
  assert.equal(dropped.removed, true);
  assert.deepEqual(dropped.templates, []);
});

test('remote discard replaces with the server template and removes a deleted one', () => {
  const local = template({ name: '草稿名' });
  const session = noteUserEdit(sessionFor(template()), local);
  const fresh = template({ name: '服务器', updatedAt: '2026-04-01T00:00:00Z' });
  const applied = applyRemoteDiscard(session, [local], local.id, { status: 200, template: fresh });
  assert.equal(applied.ok, true);
  assert.equal(applied.templates[0].name, '服务器');
  assert.equal(isDirty(applied.session, applied.templates[0]), false);

  const removed = applyRemoteDiscard(session, [local], local.id, { status: 404 });
  assert.deepEqual(removed.templates, []);

  const kept = applyRemoteDiscard(session, [local], local.id, { status: 500 });
  assert.equal(kept.ok, false);
  assert.equal(kept.templates[0].name, '草稿名');
});

test('saving every draft fails closed and keeps successful saves', async () => {
  const first = template({ id: 'tpl_ok', name: '草稿一' });
  const second = template({ id: 'tpl_stale', name: '草稿二', updatedAt: '2026-01-01T00:00:00Z' });
  let session = createTemplateSession();
  session = adoptTemplate(session, template({ id: 'tpl_ok' }));
  session = adoptTemplate(session, template({ id: 'tpl_stale' }));
  session = noteUserEdit(session, first);
  session = noteUserEdit(session, second);

  const result = await saveAllDrafts({
    fetchImpl: async (url) => {
      if (url.endsWith('tpl_ok')) {
        return { ok: true, status: 200, json: async () => ({ updatedAt: '2026-05-01T00:00:00Z' }) };
      }
      return {
        ok: false,
        status: 409,
        json: async () => ({ error: 'template was updated since it was loaded' }),
      };
    },
    session,
    templates: [first, second],
  });

  assert.equal(result.ok, false);
  assert.equal(first.updatedAt, '2026-05-01T00:00:00Z');
  assert.equal(isDirty(result.session, first), false);
  assert.equal(isDirty(result.session, second), true);
  assert.equal(isStale(result.session, 'tpl_stale'), true);
  assert.equal(second.name, '草稿二');
});

test('batch save freezes every draft before the first request returns', async () => {
  const first = template({ id: 'tpl_a', name: '甲' });
  const second = template({ id: 'tpl_b', name: '乙' });
  let session = adoptTemplate(createTemplateSession(), template({ id: 'tpl_a' }));
  session = adoptTemplate(session, template({ id: 'tpl_b' }));
  session = noteUserEdit(session, first);
  session = noteUserEdit(session, second);
  const bodies = [];
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  const pending = saveAllDrafts({
    fetchImpl: async (url, init) => {
      bodies.push(JSON.parse(init.body));
      if (url.endsWith('tpl_a')) await gate;
      return { ok: true, status: 200, json: async () => ({ updatedAt: '2026-07-01T00:00:00Z' }) };
    },
    session,
    templates: [first, second],
  });
  second.name = '乙-之后改的';
  release();
  const result = await pending;
  assert.equal(result.ok, true);
  assert.equal(bodies[1].name, '乙');
});

test('discard fetches the saved template before clearing the draft', async () => {
  const local = template({ name: '草稿名' });
  const session = noteUserEdit(sessionFor(template()), local);
  let dirtyAtFetch = false;
  const result = await discardTemplateRemote({
    fetchImpl: async (url, init) => {
      assert.equal(url, '/api/templates/tpl_1');
      assert.equal(init, undefined);
      dirtyAtFetch = isDirty(session, local);
      return {
        ok: true,
        status: 200,
        json: async () => template({ name: '服务器', updatedAt: '2026-08-01T00:00:00Z' }),
      };
    },
    session,
    templates: [local],
    id: local.id,
  });
  assert.equal(dirtyAtFetch, true);
  assert.equal(result.ok, true);
  assert.equal(result.templates[0].name, '服务器');
  assert.equal(isDirty(result.session, result.templates[0]), false);
});

test('creating from a draft posts that content and leaves the source draft', async () => {
  const source = template({ name: '草稿名', content: { log: { level: 'debug' } } });
  const session = noteUserEdit(sessionFor(template()), source);
  let sent;
  const result = await createTemplateRequest({
    fetchImpl: async (_url, init) => {
      sent = JSON.parse(init.body);
      return {
        ok: true,
        status: 201,
        json: async () => ({
          id: 'tpl_new',
          name: sent.name,
          description: sent.description,
          updatedAt: '2026-09-01T00:00:00Z',
          content: sent.content,
        }),
      };
    },
    session,
    templates: [source],
    body: {
      name: source.name,
      description: source.description,
      content: source.content,
    },
  });
  assert.equal(result.ok, true);
  assert.equal(sent.name, '草稿名');
  assert.equal(sent.content.log.level, 'debug');
  assert.equal(isDirty(result.session, source), true);
  assert.equal(isDirty(result.session, result.created), false);
});

function derivedTemplate(overrides = {}) {
  return {
    id: 'tpl_child',
    name: '网关模板 (派生)',
    description: '派生测试',
    updatedAt: '2026-01-01T00:00:00Z',
    baseTemplateId: 'tpl_base',
    overlay: {
      modules: {
        log: { level: 'debug' },
      },
    },
    content: {
      log: { level: 'debug' },
      inbounds: [{ type: 'tproxy', tag: 'tproxy-in', listen_port: 7893 }],
      node_groups: [{ tag: '香港', outbounds: ['{(?i)hk}'] }],
    },
    ...overrides,
  };
}

test('derived template tracks overlay and ignores content-only programmatic rewrites', async () => {
  const tpl = derivedTemplate();
  let session = sessionFor(tpl);

  // Content synthesized changes do not mark derived draft dirty.
  tpl.content = { ...tpl.content, log: { level: 'info' } };
  session = noteProgrammaticRewrite(session, tpl, (c) => c);
  assert.equal(isDirty(session, tpl), false);

  // Editing overlay marks derived draft dirty and buildSaveBody sends overlay + baseTemplateId without content.
  tpl.overlay = { modules: { log: { level: 'error' }, inbounds: [] } };
  session = noteUserEdit(session, tpl);
  assert.equal(isDirty(session, tpl), true);

  const body = buildSaveBody(session, tpl);
  assert.equal(body.baseTemplateId, 'tpl_base');
  assert.deepEqual(body.overlay, { modules: { log: { level: 'error' }, inbounds: [] } });
  assert.equal(Object.hasOwn(body, 'content'), false);

  // Save commits overlay and keeps snapshot aligned.
  let sentBody;
  const saved = await commitTemplateSave({
    fetchImpl: async (_url, init) => {
      sentBody = JSON.parse(init.body);
      return {
        ok: true,
        status: 200,
        json: async () => ({
          ...tpl,
          updatedAt: '2026-02-02T00:00:00Z',
          content: { log: { level: 'error' }, inbounds: [] },
        }),
      };
    },
    session,
    template: tpl,
  });
  assert.equal(saved.ok, true);
  assert.equal(sentBody.baseTemplateId, 'tpl_base');
  assert.equal(isDirty(saved.session, tpl), false);
});

test('local discard on derived template restores overlay and re-synthesizes from base', () => {
  const base = template({
    id: 'tpl_base',
    content: {
      log: { level: 'warn' },
      inbounds: [{ type: 'tproxy', tag: 'tproxy-in', listen_port: 7893 }],
      node_groups: [{ tag: '香港', outbounds: ['{(?i)hk}'] }],
    },
  });
  const savedChild = derivedTemplate();
  const editedChild = derivedTemplate({
    name: '改过名',
    overlay: { modules: { log: { level: 'error' }, inbounds: [] } },
    content: { log: { level: 'error' }, inbounds: [] },
  });
  const session = noteUserEdit(sessionFor(savedChild), editedChild);

  const restored = discardLocal(session, [base, editedChild], editedChild.id);
  const after = restored.templates.find((item) => item.id === editedChild.id);
  assert.equal(after.name, '网关模板 (派生)');
  assert.equal(after.baseTemplateId, 'tpl_base');
  assert.deepEqual(after.overlay, { modules: { log: { level: 'debug' } } });
  assert.deepEqual(after.content.inbounds, [
    { type: 'tproxy', tag: 'tproxy-in', listen_port: 7893 },
  ]);
  assert.deepEqual(after.content.log, { level: 'debug' });
  assert.equal(isDirty(restored.session, after), false);
});

test('detachTemplateRequest materializes template and handles conflict or not-found', async () => {
  const child = derivedTemplate();
  const session = noteUserEdit(sessionFor(child), child);
  child.overlay = { modules: { log: { level: 'error' } } };

  const conflict = await detachTemplateRequest({
    fetchImpl: async () => ({ ok: false, status: 409, json: async () => ({ error: 'stale' }) }),
    session,
    templates: [child],
    template: child,
  });
  assert.equal(conflict.ok, false);
  assert.equal(conflict.status, 409);
  assert.equal(isStale(conflict.session, child.id), true);

  const missing = await detachTemplateRequest({
    fetchImpl: async () => ({ ok: false, status: 404, json: async () => ({ error: 'missing' }) }),
    session,
    templates: [child],
    template: child,
  });
  assert.equal(missing.ok, false);
  assert.equal(missing.status, 404);
  assert.equal(isMissing(missing.session, child.id), true);

  let sent;
  const ok = await detachTemplateRequest({
    fetchImpl: async (url, init) => {
      assert.equal(url, '/api/templates/tpl_child/detach');
      assert.equal(init.method, 'POST');
      sent = JSON.parse(init.body);
      return {
        ok: true,
        status: 200,
        json: async () => ({
          id: 'tpl_child',
          name: sent.name,
          description: sent.description,
          updatedAt: '2026-03-01T00:00:00Z',
          content: {
            log: { level: 'error' },
            inbounds: [{ type: 'tproxy', tag: 'tproxy-in', listen_port: 7893 }],
          },
        }),
      };
    },
    session,
    templates: [child],
    template: child,
  });
  assert.equal(ok.ok, true);
  assert.deepEqual(sent.overlay, { modules: { log: { level: 'error' } } });
  assert.equal(sent.baseUpdatedAt, '2026-01-01T00:00:00Z');
  assert.equal(ok.detached.baseTemplateId, undefined);
  assert.equal(ok.templates[0].content.log.level, 'error');
  assert.equal(isDirty(ok.session, ok.detached), false);
});

test('route and dns overlay edits participate in draft dirty detection, save payload, and discard', () => {
  const base = template({
    id: 'tpl_base',
    content: {
      dns: {
        servers: [{ tag: 'dns_direct', type: 'local' }],
        rules: [{ domain_keyword: ['stun.'], server: 'dns_direct' }],
      },
      route: {
        final: '默认',
        rules: [{ action: 'sniff' }, { protocol: 'dns', action: 'hijack-dns' }],
      },
    },
  });
  const savedChild = derivedTemplate({
    overlay: {
      modules: {},
      route: {
        scalars: { final: '直连' },
        rules: { prepend: [{ wifi_ssid: ['Home'], outbound: '直连' }] },
      },
    },
  });
  let session = noteUserEdit(sessionFor(savedChild), savedChild);
  assert.equal(isDirty(session, savedChild), false);

  savedChild.overlay = {
    modules: {},
    route: {
      scalars: { final: '直连' },
      rules: {
        prepend: [{ wifi_ssid: ['Home'], outbound: '直连' }],
        suppress: [{ action: 'hijack-dns', protocol: 'dns' }],
      },
    },
    dns: {
      rules: {
        append: [{ domain_suffix: ['lan'], server: 'dns_direct' }],
      },
    },
  };
  assert.equal(isDirty(session, savedChild), true);

  const body = buildSaveBody(session, savedChild);
  assert.equal(body.overlay.route.scalars.final, '直连');
  assert.deepEqual(body.overlay.route.rules.suppress, [{ action: 'hijack-dns', protocol: 'dns' }]);
  assert.deepEqual(body.overlay.dns.rules.append, [
    { domain_suffix: ['lan'], server: 'dns_direct' },
  ]);

  const restored = discardLocal(session, [base, savedChild], savedChild.id);
  const after = restored.templates.find((item) => item.id === savedChild.id);
  assert.equal(isDirty(restored.session, after), false);
  assert.equal(after.overlay.dns, undefined);
  assert.deepEqual(after.content.route.rules, [
    { wifi_ssid: ['Home'], outbound: '直连' },
    { action: 'sniff' },
    { protocol: 'dns', action: 'hijack-dns' },
  ]);
});

test('commitTemplateSave bundles dirty derivedTemplates into derivedUpdates and updates session for all', async () => {
  const base = template({
    id: 'tpl_base',
    name: '基础模板',
    updatedAt: '2026-01-01T00:00:00Z',
    content: {
      node_groups: [{ tag: 'HK', outbounds: ['{hk}'] }],
    },
  });
  const child = derivedTemplate({
    id: 'tpl_child',
    name: 'OpenWrt',
    baseTemplateId: 'tpl_base',
    updatedAt: '2026-01-02T00:00:00Z',
    overlay: { modules: {}, route: { scalars: { final: 'HK' } } },
  });
  let session = adoptTemplate(
    createTemplateSession(),
    template({
      id: 'tpl_base',
      name: '基础模板',
      updatedAt: '2026-01-01T00:00:00Z',
      content: { node_groups: [{ tag: '香港', outbounds: ['{hk}'] }] },
    }),
  );
  session = adoptTemplate(
    session,
    derivedTemplate({
      id: 'tpl_child',
      name: 'OpenWrt',
      baseTemplateId: 'tpl_base',
      updatedAt: '2026-01-02T00:00:00Z',
      overlay: { modules: {}, route: { scalars: { final: '香港' } } },
    }),
  );
  session = noteUserEdit(session, base);
  session = noteUserEdit(session, child);

  let sentBody;
  let listCalls = 0;
  const result = await commitTemplateSave({
    fetchImpl: async (url, init) => {
      if (init?.method === 'PUT') {
        assert.equal(url, '/api/templates/tpl_base');
        sentBody = JSON.parse(init.body);
        return {
          ok: true,
          status: 200,
          json: async () => ({
            ...base,
            updatedAt: '2026-02-01T00:00:00Z',
          }),
        };
      }
      assert.equal(url, '/api/templates');
      listCalls += 1;
      return {
        ok: true,
        status: 200,
        json: async () => [
          { ...base, updatedAt: '2026-02-01T00:00:00Z' },
          { ...child, updatedAt: '2026-02-01T00:00:01Z' },
        ],
      };
    },
    session,
    template: base,
    derivedTemplates: [child],
  });

  assert.equal(result.ok, true);
  assert.equal(listCalls, 1);
  assert.equal(sentBody.derivedUpdates.length, 1);
  assert.equal(sentBody.derivedUpdates[0].id, 'tpl_child');
  assert.equal(sentBody.derivedUpdates[0].baseUpdatedAt, '2026-01-02T00:00:00Z');
  assert.deepEqual(sentBody.derivedUpdates[0].overlay, {
    modules: {},
    route: { scalars: { final: 'HK' } },
  });
  assert.equal(isDirty(result.session, base), false);
  assert.equal(isDirty(result.session, child), false);
  assert.equal(result.session.byId.tpl_child.baseUpdatedAt, '2026-02-01T00:00:01Z');
});

test('commitTemplateSave marks bundled derived children stale on 409 conflict', async () => {
  const base = template({ id: 'tpl_base', name: '改' });
  const child = derivedTemplate({ id: 'tpl_child', baseTemplateId: 'tpl_base' });
  let session = adoptTemplate(createTemplateSession(), template({ id: 'tpl_base' }));
  session = adoptTemplate(session, child);
  session = noteUserEdit(session, base);
  child.overlay = { modules: { log: { level: 'error' } } };
  session = noteUserEdit(session, child);

  const conflict = await commitTemplateSave({
    fetchImpl: async () => ({ ok: false, status: 409, json: async () => ({ error: 'stale' }) }),
    session,
    template: base,
    derivedTemplates: [child],
  });

  assert.equal(conflict.ok, false);
  assert.equal(conflict.status, 409);
  assert.equal(isStale(conflict.session, 'tpl_base'), true);
  assert.equal(isStale(conflict.session, 'tpl_child'), true);
});

test('saveAllDrafts bundles dirty derived child with dirty base into one atomic PUT', async () => {
  const base = template({
    id: 'tpl_base',
    name: '基础模板',
    updatedAt: '2026-01-01T00:00:00Z',
    content: { node_groups: [{ tag: 'HK', outbounds: ['{hk}'] }] },
  });
  const child = derivedTemplate({
    id: 'tpl_child',
    name: 'OpenWrt',
    baseTemplateId: 'tpl_base',
    updatedAt: '2026-01-02T00:00:00Z',
    overlay: { modules: {}, route: { scalars: { final: 'HK' } } },
  });
  let session = adoptTemplate(
    createTemplateSession(),
    template({
      id: 'tpl_base',
      name: '基础模板',
      updatedAt: '2026-01-01T00:00:00Z',
      content: { node_groups: [{ tag: '香港', outbounds: ['{hk}'] }] },
    }),
  );
  session = adoptTemplate(
    session,
    derivedTemplate({
      id: 'tpl_child',
      name: 'OpenWrt',
      baseTemplateId: 'tpl_base',
      updatedAt: '2026-01-02T00:00:00Z',
      overlay: { modules: {}, route: { scalars: { final: '香港' } } },
    }),
  );
  session = noteUserEdit(session, base);
  session = noteUserEdit(session, child);

  const putUrls = [];
  const res = await saveAllDrafts({
    fetchImpl: async (url, init) => {
      if (init?.method === 'PUT') {
        putUrls.push(url);
        const body = JSON.parse(init.body);
        assert.equal(body.derivedUpdates.length, 1);
        return {
          ok: true,
          status: 200,
          json: async () => ({ ...base, updatedAt: '2026-03-01T00:00:00Z' }),
        };
      }
      return {
        ok: true,
        status: 200,
        json: async () => [
          { ...base, updatedAt: '2026-03-01T00:00:00Z' },
          { ...child, updatedAt: '2026-03-01T00:00:00Z' },
        ],
      };
    },
    session,
    templates: [base, child],
  });

  assert.equal(res.ok, true);
  assert.deepEqual(putUrls, ['/api/templates/tpl_base']);
  assert.equal(isDirty(res.session, base), false);
  assert.equal(isDirty(res.session, child), false);
});

test('buildPreviewBody includes dirty baseContent for derived preview and omits when base is clean', () => {
  const base = template({ id: 'tpl_base', content: { log: { level: 'debug' } } });
  const child = derivedTemplate({
    id: 'tpl_child',
    baseTemplateId: 'tpl_base',
    overlay: { modules: {} },
  });

  const withDirtyBase = buildPreviewBody(
    child,
    [base, child],
    (id) => id === 'tpl_base',
    ['src_1'],
    false,
  );
  assert.deepEqual(withDirtyBase.baseContent, { log: { level: 'debug' } });
  assert.equal(withDirtyBase.baseTemplateId, 'tpl_base');
  assert.equal(withDirtyBase.check, false);

  const withCleanBase = buildPreviewBody(child, [base, child], () => false, [], true);
  assert.equal(Object.hasOwn(withCleanBase, 'baseContent'), false);
});

test('resynthesizeDerivedChildren, discardLocal on base, and discardAllTemplatesLocal keep derived content consistent', () => {
  const savedBase = template({ id: 'tpl_base', content: { log: { level: 'warn' } } });
  const editedBase = template({ id: 'tpl_base', content: { log: { level: 'error' } } });
  const savedChild = derivedTemplate({
    id: 'tpl_child',
    baseTemplateId: 'tpl_base',
    overlay: { modules: {}, route: { scalars: { final: '直连' } } },
    content: { log: { level: 'warn' }, route: { final: '直连' } },
  });
  const child = derivedTemplate({
    ...savedChild,
    overlay: { modules: {}, route: { scalars: { final: '香港' } } },
  });

  let session = adoptTemplate(createTemplateSession(), savedBase);
  session = adoptTemplate(session, savedChild);
  session = noteUserEdit(session, editedBase);
  session = noteUserEdit(session, child);

  assert.equal(resynthesizeDerivedChildren([editedBase, child], 'tpl_base'), true);
  assert.equal(child.content.log.level, 'error');
  assert.equal(child.content.route.final, '香港');

  // Discarding base re-synthesizes derived child content from restored base
  const afterBaseDiscard = discardLocal(session, [editedBase, child], 'tpl_base');
  const childAfterBaseDiscard = afterBaseDiscard.templates.find((t) => t.id === 'tpl_child');
  assert.equal(childAfterBaseDiscard.content.log.level, 'warn');
  assert.equal(childAfterBaseDiscard.content.route.final, '香港');

  // Re-dirty both and discard all: base is discarded before child so restored child uses restored base
  editedBase.content.log.level = 'debug';
  resynthesizeDerivedChildren([editedBase, child], 'tpl_base');
  const allRestored = discardAllTemplatesLocal(session, [editedBase, child]);
  assert.equal(allRestored.templates.find((t) => t.id === 'tpl_base').content.log.level, 'warn');
  assert.equal(allRestored.templates.find((t) => t.id === 'tpl_child').content.log.level, 'warn');
  assert.equal(allRestored.templates.find((t) => t.id === 'tpl_child').content.route.final, '直连');
  assert.equal(normalizeTemplateDraftContent(editedBase, [editedBase, child]), true);
  assert.equal(normalizeTemplateDraftContent(editedBase, [editedBase, child]), false);
});

test('commitTemplateSave reads x-derived-updated-at header without list refetch and marks stale if missing', async () => {
  const base = template({ id: 'tpl_base', name: '新名', updatedAt: '2026-01-01T00:00:00Z' });
  const child = derivedTemplate({
    id: 'tpl_child',
    baseTemplateId: 'tpl_base',
    updatedAt: '2026-01-02T00:00:00Z',
    overlay: { modules: {}, route: { scalars: { final: '直连' } } },
  });
  let session = adoptTemplate(createTemplateSession(), template({ id: 'tpl_base' }));
  session = adoptTemplate(
    session,
    derivedTemplate({
      id: 'tpl_child',
      baseTemplateId: 'tpl_base',
      updatedAt: '2026-01-02T00:00:00Z',
      overlay: { modules: {} },
    }),
  );
  session = noteUserEdit(session, base);
  session = noteUserEdit(session, child);

  let getCount = 0;
  const headerHit = await commitTemplateSave({
    fetchImpl: async (_url, init) => {
      if (!init) getCount += 1;
      return {
        ok: true,
        status: 200,
        headers: new Headers({
          'x-derived-updated-at': JSON.stringify([
            { id: 'tpl_child', updatedAt: '2026-02-01T00:00:05Z' },
          ]),
        }),
        json: async () => ({ ...base, updatedAt: '2026-02-01T00:00:00Z' }),
      };
    },
    session,
    template: base,
    derivedTemplates: [child],
  });
  assert.equal(headerHit.ok, true);
  assert.equal(getCount, 0);
  assert.equal(headerHit.session.byId.tpl_child.baseUpdatedAt, '2026-02-01T00:00:05Z');
  assert.equal(isStale(headerHit.session, 'tpl_child'), false);

  const fallbackFailed = await commitTemplateSave({
    fetchImpl: async (_url, init) => {
      if (!init) return { ok: false, status: 500 };
      return {
        ok: true,
        status: 200,
        headers: new Headers(),
        json: async () => ({ ...base, updatedAt: '2026-02-01T00:00:00Z' }),
      };
    },
    session,
    template: base,
    derivedTemplates: [child],
  });
  assert.equal(fallbackFailed.ok, true);
  assert.equal(fallbackFailed.session.byId.tpl_child.baseUpdatedAt, '2026-01-02T00:00:00Z');
  assert.equal(isStale(fallbackFailed.session, 'tpl_child'), true);
});

test('formatTemplateSaveError formats 409, 404, network error, and HTTP fallback messages', () => {
  assert.match(formatTemplateSaveError({ status: 409 }), /已在其他地方保存/);
  assert.match(formatTemplateSaveError({ status: 404 }), /已不在服务器上/);
  assert.equal(
    formatTemplateSaveError({ status: 0, error: new Error('ECONNRESET') }),
    '保存模板失败: ECONNRESET',
  );
  assert.equal(formatTemplateSaveError({ status: 0, error: '离线' }), '保存模板失败: 离线');
  assert.equal(formatTemplateSaveError({ status: 0 }), '保存模板失败: 网络错误');
  assert.equal(
    formatTemplateSaveError({ status: 500, errorMessage: '磁盘只读' }),
    '保存模板失败: 磁盘只读',
  );
  assert.equal(formatTemplateSaveError({ status: 502 }), '保存模板失败: HTTP 502');
});
