import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import {
  canSave,
  createDraft,
  isDirty,
  leavePrompt,
  preselect,
  resolveNavigationPendingKind,
  resolvePendingKind,
  saveBlocker,
  unsavedKind,
} from '../src/data/subscriptionDraft.js';

const published = {
  name: '家里的网关',
  description: '给网关拉',
  templateId: 'tpl_1',
  sourceIds: ['src_1'],
};

test('preselects only when there is exactly one choice', () => {
  assert.deepEqual(preselect([{ id: 'tpl_1' }], [{ id: 'src_1' }]), {
    templateId: 'tpl_1',
    sourceIds: ['src_1'],
  });
  assert.deepEqual(
    preselect([{ id: 'tpl_1' }, { id: 'tpl_2' }], [{ id: 'src_1' }, { id: 'src_2' }]),
    { templateId: '', sourceIds: [] },
  );
});

test('a new draft is unsaved and not published', () => {
  const draft = createDraft([{ id: 'tpl_1' }], [{ id: 'src_1' }]);
  assert.equal(draft.name, '新订阅');
  assert.equal(isDirty(draft, null), true);
  assert.equal(canSave(draft, null), true);
});

test('save stays unavailable until name, template, and one source are present', () => {
  const draft = { name: '', description: '', templateId: '', sourceIds: [] };
  assert.equal(saveBlocker(draft), '填写名称后才能保存');
  assert.equal(canSave(draft, null), false);

  draft.name = '网关';
  assert.equal(saveBlocker(draft), '选择一份配置模板后才能保存');
  draft.templateId = 'tpl_1';
  assert.equal(saveBlocker(draft), '至少选择一个节点源后才能保存');
  draft.sourceIds = ['src_1'];
  assert.equal(saveBlocker(draft), '');
  assert.equal(canSave(draft, null), true);
});

test('an unchanged published subscription is not dirty', () => {
  assert.equal(isDirty({ ...published, sourceIds: ['src_1'] }, published), false);
  assert.equal(canSave({ ...published, sourceIds: ['src_1'] }, published), false);
  assert.equal(isDirty({ ...published, sourceIds: ['src_2'] }, published), true);
});

test('navigation reads the pending kind that the store exposes', () => {
  const source = readFileSync(new URL('../src/data/store.svelte.js', import.meta.url), 'utf8');
  assert.doesNotMatch(source, /this\.unsavedKind\(/);
  assert.match(source, /pendingKind\(\)/);
});

test('leave copy names whichever drafts are actually unsaved', () => {
  assert.equal(unsavedKind({ subscription: true }), 'subscription');
  assert.equal(unsavedKind({ source: true }), 'source');
  assert.equal(leavePrompt('subscription').title, '还有未保存的订阅');
  assert.equal(leavePrompt('template').title, '还有未保存的配置模板');
  assert.equal(leavePrompt('source').title, '还有未保存的节点源');
  assert.equal(leavePrompt('both').title, '还有未保存的修改');
  assert.match(leavePrompt('both').body, /订阅/);
  assert.match(leavePrompt('both').body, /配置模板/);

  const tplAndSource = unsavedKind({ template: true, source: true });
  assert.equal(leavePrompt(tplAndSource).title, '还有未保存的修改');
  assert.match(leavePrompt(tplAndSource).body, /配置模板/);
  assert.match(leavePrompt(tplAndSource).body, /节点源/);

  const allThree = unsavedKind({ subscription: true, template: true, source: true });
  assert.equal(leavePrompt(allThree).title, '还有未保存的修改');
  assert.match(leavePrompt(allThree).body, /订阅/);
  assert.match(leavePrompt(allThree).body, /配置模板/);
  assert.match(leavePrompt(allThree).body, /节点源/);

  assert.equal(unsavedKind({ gateway: true }), 'gateway');
  assert.equal(leavePrompt('gateway').title, '还有未保存的网关配置');
  assert.match(leavePrompt('gateway').body, /网关配置/);

  const gwAndTpl = unsavedKind({ template: true, gateway: true });
  assert.equal(leavePrompt(gwAndTpl).title, '还有未保存的修改');
  assert.match(leavePrompt(gwAndTpl).body, /配置模板/);
  assert.match(leavePrompt(gwAndTpl).body, /网关配置/);

  assert.equal(leavePrompt('none').title, '');
  assert.equal(leavePrompt('none').body, '');
});

test('confirmLeaveSave checks saveBlocker before attempting save', () => {
  const source = readFileSync(new URL('../src/data/store.svelte.js', import.meta.url), 'utf8');
  assert.match(source, /saveBlocker\(/);
});

test('ProfileView delegates drawer to Drawer and Drawer guards leave modal Escape', () => {
  const profileSource = readFileSync(
    new URL('../src/views/ProfileView.svelte', import.meta.url),
    'utf8',
  );
  const drawerSource = readFileSync(
    new URL('../src/components/Drawer.svelte', import.meta.url),
    'utf8',
  );
  assert.match(profileSource, /<Drawer/);
  assert.match(drawerSource, /handleCancel[\s\S]*?store\.leaveOpen/);
});

test('resolvePendingKind and resolveNavigationPendingKind separate logout and navigation scopes', () => {
  assert.equal(
    resolveNavigationPendingKind({
      destinationChanged: false,
      onProfiles: true,
      subscription: true,
    }),
    'none',
  );
  assert.equal(
    resolveNavigationPendingKind({
      destinationChanged: true,
      onProfiles: true,
      subscription: true,
    }),
    'subscription',
  );
  assert.equal(
    resolveNavigationPendingKind({
      destinationChanged: true,
      onGatewayConfig: true,
      gateway: true,
    }),
    'gateway',
  );
  assert.equal(
    resolveNavigationPendingKind({
      destinationChanged: true,
      onProfiles: false,
      onGatewayConfig: false,
      subscription: true,
      gateway: true,
    }),
    'none',
  );

  assert.equal(
    resolvePendingKind('navigation', {
      onGatewayConfig: true,
      gateway: true,
      template: true,
    }),
    'gateway',
  );
  assert.equal(
    resolvePendingKind('logout', {
      onGatewayConfig: false,
      gateway: true,
      template: true,
    }),
    'template+gateway',
  );
});
