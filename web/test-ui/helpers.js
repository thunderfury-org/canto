import { adoptTemplate, createTemplateSession } from '../src/data/templateDraft.js';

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
