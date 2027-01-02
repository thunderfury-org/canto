import { fireEvent, render, screen } from '@testing-library/svelte';
import { adoptTemplate, createTemplateSession } from '../src/data/templateDraft.js';
import TooltipWrapper from './TooltipWrapper.svelte';

export function renderWithProviders(Component, props = {}) {
  return render(TooltipWrapper, {
    props: {
      Component,
      componentProps: props,
    },
  });
}

export function seedStoreTemplates(
  store,
  templates,
  selectedTemplateId = null,
  subTab = 'node_groups',
) {
  store.isAuthenticated = true;
  store.templatesLoaded = true;
  store.templates = templates;
  store.templateSession = templates.reduce(
    (session, tpl) => adoptTemplate(session, tpl),
    createTemplateSession(),
  );
  store.selectedTemplateId = selectedTemplateId;
  store.templateSubTab = subTab;
}

export async function switchTemplateTab(tabKey) {
  const tab = document.getElementById(`template-tab-${tabKey}`);
  if (!tab) {
    throw new Error(`template tab not found: #template-tab-${tabKey}`);
  }
  await fireEvent.click(tab);
  return tab;
}

export async function openNodeGroupEditDrawer(tag) {
  await fireEvent.click(screen.getByRole('button', { name: `操作节点分组 ${tag}` }));
  await fireEvent.click(screen.getByRole('menuitem', { name: '编辑分组' }));
  return document.querySelector('#drawer-ng-tag');
}

export async function openDnsServerEditDrawer(buttonName = '编辑此 DNS 服务器') {
  await fireEvent.click(screen.getByRole('button', { name: buttonName }));
  return document.querySelector('input[name="dnsServerTag"]');
}

export async function closeActiveDrawer() {
  await fireEvent.click(screen.getByRole('button', { name: '取消' }));
}

export async function confirmActiveModal(buttonText = '删除') {
  await fireEvent.click(screen.getByRole('button', { name: buttonText }));
}
