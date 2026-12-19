import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import MultiSelect from '../src/components/MultiSelect.svelte';
import ConfirmModal from '../src/components/ConfirmModal.svelte';
import Drawer from '../src/components/Drawer.svelte';
import RuleConditionsEditor from '../src/components/RuleConditionsEditor.svelte';
import TagRenameInput from '../src/components/TagRenameInput.svelte';
import DnsEditor from '../src/views/DnsEditor.svelte';
import TemplateEditor from '../src/views/TemplateEditor.svelte';
import TemplateCardGrid from '../src/components/TemplateCardGrid.svelte';
import InboundEditor from '../src/views/InboundEditor.svelte';
import ExperimentalEditor from '../src/views/ExperimentalEditor.svelte';
import { adoptTemplate, createTemplateSession } from '../src/data/templateDraft.js';
import { store } from '../src/data/store.svelte.js';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  store.confirmState = {
    open: false,
    title: '',
    message: '',
    impacts: null,
    tone: 'danger',
    confirmText: '删除',
    cancelText: '取消',
    resolve: null,
  };
  store.isAuthenticated = false;
  store.templates = [];
  store.sources = [];
  store.profiles = [];
  store.selectedTemplateId = null;
  store.templateSubTab = 'node_groups';
  store.templatesLoaded = false;
  store.templateSession = createTemplateSession();
  store.templateSaveError = '';
  store.draftEpoch = 0;
});

describe('MultiSelect', () => {
  it('toggles once when clicking option row or its checkbox and closes on Escape', async () => {
    const onChange = vi.fn();
    const { container } = render(MultiSelect, {
      props: {
        options: [
          { value: '香港节点', label: '香港节点', type: 'node_group' },
          { value: '直连', label: '直连', type: 'direct' },
        ],
        selected: [],
        onChange,
      },
    });

    await fireEvent.click(screen.getByText('选择节点分组…'));

    const popover = container.querySelector('.max-w-lg');
    expect(popover).not.toBeNull();
    expect(popover.className).not.toContain('min-w-[340px]');

    const checkbox = container.querySelector('input[type="checkbox"]');
    expect(checkbox).not.toBeNull();
    await fireEvent.click(checkbox);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenLastCalledWith(['香港节点']);

    await fireEvent.keyDown(screen.getByPlaceholderText('搜索分组或出站…'), { key: 'Escape' });
    expect(screen.queryByPlaceholderText('搜索分组或出站…')).toBeNull();
  });
});

describe('ConfirmModal', () => {
  it('focuses cancel button initially, renders impacts, and resolves promise', async () => {
    render(ConfirmModal);

    const promise = store.confirm({
      title: '删除模板',
      message: '确定删除吗？',
      impacts: {
        title: '受影响订阅',
        items: ['家庭网关'],
        warning: '删除后失效！',
      },
      tone: 'danger',
      confirmText: '删除',
      cancelText: '取消',
    });

    expect(await screen.findByText('删除模板')).toBeInTheDocument();
    expect(screen.getByText('家庭网关')).toBeInTheDocument();
    expect(screen.getByText('删除后失效！')).toBeInTheDocument();

    const cancelBtn = screen.getByRole('button', { name: '取消' });
    await waitFor(() => {
      expect(document.activeElement).toBe(cancelBtn);
    });

    await fireEvent.click(screen.getByRole('button', { name: '删除' }));
    await expect(promise).resolves.toBe(true);
  });
});

describe('Drawer dirty discard guard', () => {
  it('asks confirmation before closing when dirty and closes when confirmed', async () => {
    const onclose = vi.fn();
    render(ConfirmModal);
    render(Drawer, {
      props: {
        title: '编辑规则',
        dirty: true,
        onclose,
        onconfirm: () => {},
      },
    });

    const cancelButtons = screen.getAllByRole('button', { name: '取消' });
    await fireEvent.click(cancelButtons[0]);

    expect(await screen.findByText('放弃未保存的修改？')).toBeInTheDocument();
    expect(onclose).not.toHaveBeenCalled();

    await fireEvent.click(screen.getByRole('button', { name: '继续编辑' }));
    expect(onclose).not.toHaveBeenCalled();

    await fireEvent.click(cancelButtons[0]);
    expect(await screen.findByText('放弃未保存的修改？')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '放弃' }));
    await waitFor(() => {
      expect(onclose).toHaveBeenCalledTimes(1);
    });
  });
});

describe('TemplateEditor create flow', () => {
  it('creates a template without throwing ReferenceError', async () => {
    store.isAuthenticated = true;
    store.templatesLoaded = true;
    store.templates = [];

    const createdTemplate = {
      id: 'tpl_new_1',
      name: '新配置模板 1',
      description: '新建的自定义配置模板',
      updatedAt: '2026-12-04T12:00:00Z',
      content: {
        policy_groups: [{ type: 'direct', tag: '直连' }],
        node_groups: [],
        rule_sets: [],
        route: { rules: [] },
        dns: { servers: [], rules: [] },
        inbounds: [],
        endpoints: [],
      },
    };

    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates' && init?.method === 'POST') {
          return new Response(JSON.stringify(createdTemplate), {
            status: 201,
            headers: { 'Content-Type': 'application/json' },
          });
        }
        return new Response(JSON.stringify([]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }),
    );

    render(TemplateEditor);

    await fireEvent.click(screen.getByRole('button', { name: '新建配置模板' }));

    await waitFor(() => {
      expect(store.selectedTemplateId).toBe('tpl_new_1');
    });
    expect(screen.queryByText(/lastSyncedTplId/)).toBeNull();
  });
});

describe('TagRenameInput and TemplateEditor cascade rename', () => {
  it('commits on Enter/blur, reverts on conflict, and restores on Escape', async () => {
    const onCommit = vi.fn((nextTag) => {
      if (nextTag.trim() === '已存在') {
        return { ok: false, error: '标签「已存在」已存在' };
      }
      return { ok: true, nextTag: nextTag.trim() };
    });

    const { rerender } = render(TagRenameInput, {
      props: {
        value: '香港节点',
        ariaLabel: '测试标签',
        validate: (raw) =>
          raw.trim() === '已存在'
            ? { ok: false, error: '标签「已存在」已存在' }
            : { ok: true, error: '' },
        onCommit,
      },
    });

    const input = screen.getByLabelText('测试标签');
    await fireEvent.focus(input);
    await fireEvent.input(input, { target: { value: '临时改动' } });
    // Typing alone never commits
    expect(onCommit).not.toHaveBeenCalled();

    // Escape restores original tag without committing
    await fireEvent.keyDown(input, { key: 'Escape' });
    expect(input.value).toBe('香港节点');
    expect(onCommit).not.toHaveBeenCalled();

    // Conflict on blur reverts to original tag and shows notice
    await fireEvent.focus(input);
    await fireEvent.input(input, { target: { value: '已存在' } });
    expect(screen.getByText('标签「已存在」已存在')).toBeInTheDocument();
    await fireEvent.blur(input);
    expect(onCommit).toHaveBeenCalledTimes(1);
    expect(input.value).toBe('香港节点');
    expect(screen.getByText('标签「已存在」已存在，已还原')).toBeInTheDocument();

    // Valid rename commits on Enter and reflects updated controlled value
    await fireEvent.focus(input);
    await fireEvent.input(input, { target: { value: 'HK节点' } });
    await fireEvent.keyDown(input, { key: 'Enter' });
    expect(onCommit).toHaveBeenCalledTimes(2);
    expect(onCommit).toHaveBeenLastCalledWith('HK节点');
    await rerender({
      value: 'HK节点',
      ariaLabel: '测试标签',
      onCommit,
    });
    expect(input.value).toBe('HK节点');
  });

  it('cascades policy group rename across route/dns references and shows sync notice', async () => {
    store.isAuthenticated = true;
    store.templatesLoaded = true;
    store.templateSubTab = 'policy_groups';
    store.templates = [
      {
        id: 'tpl_cascade_1',
        name: '联动测试模板',
        description: '',
        updatedAt: '2026-12-09T00:00:00Z',
        content: {
          node_groups: [{ tag: '香港节点', type: 'urltest', outbounds: ['{hk}'] }],
          policy_groups: [
            { tag: '直连', type: 'direct' },
            { tag: 'AI', type: 'selector', outbounds: ['香港节点', '直连'], default: '香港节点' },
          ],
          rule_sets: [{ type: 'remote', tag: ['ai'], url: 'https://example.com/{tag}.srs' }],
          route: {
            final: 'AI',
            rules: [{ rule_set: ['ai'], outbound: 'AI' }],
          },
          dns: {
            final: 'dns_ai',
            servers: [{ tag: 'dns_ai', type: 'https', server: '1.1.1.1', detour: 'AI' }],
            rules: [],
          },
          inbounds: [],
          endpoints: [],
        },
      },
    ];
    store.selectedTemplateId = 'tpl_cascade_1';

    vi.stubGlobal(
      'fetch',
      vi.fn(
        async () =>
          new Response(JSON.stringify(store.templates), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          }),
      ),
    );

    render(TemplateEditor);

    await fireEvent.click(screen.getByText('AI'));

    const policyTagInput = await screen.findByLabelText('策略组标签');
    await fireEvent.focus(policyTagInput);
    await fireEvent.input(policyTagInput, { target: { value: 'OpenAI' } });
    await fireEvent.keyDown(policyTagInput, { key: 'Enter' });

    await waitFor(() => {
      expect(
        screen.getByText('已将「AI」重命名为「OpenAI」，同步更新 3 处引用'),
      ).toBeInTheDocument();
    });

    const content = store.selectedTemplate.content;
    expect(content.policy_groups[1].tag).toBe('OpenAI');
    expect(content.route.final).toBe('OpenAI');
    expect(content.route.rules[0].outbound).toBe('OpenAI');
    expect(content.dns.servers[0].detour).toBe('OpenAI');
  });
});

describe('RuleConditionsEditor', () => {
  it('adds conditions, adds/removes tokens, and deletes conditions', async () => {
    const onAddCondition = vi.fn();
    const onRemoveCondition = vi.fn();
    const conditions = [
      { field: 'rule_set', kind: 'tokens', tokens: ['geosite-cn'] },
      { field: 'domain_suffix', kind: 'tokens', tokens: ['example.com'] },
      { field: 'invert', kind: 'boolean', bool: false },
    ];

    render(RuleConditionsEditor, {
      props: {
        conditions,
        availableFields: [
          { field: 'rule_set', kind: 'tokens' },
          { field: 'domain_suffix', kind: 'tokens' },
          { field: 'domain_keyword', kind: 'tokens' },
          { field: 'invert', kind: 'boolean' },
        ],
        ruleTags: ['geosite-cn', 'geosite-geolocation-!cn'],
        onAddCondition,
        onRemoveCondition,
      },
    });

    const picker = screen.getByLabelText('选择匹配条件字段');
    await fireEvent.change(picker, { target: { value: 'domain_keyword' } });
    expect(onAddCondition).toHaveBeenCalledWith('domain_keyword');

    const input = screen.getByLabelText('domain_suffix 匹配值');
    await fireEvent.input(input, { target: { value: 'openai.com' } });
    await fireEvent.keyDown(input, { key: 'Enter' });
    expect(conditions[1].tokens).toEqual(['example.com', 'openai.com']);

    await fireEvent.click(screen.getByRole('button', { name: '移除 example.com' }));
    expect(conditions[1].tokens).toEqual(['openai.com']);

    await fireEvent.click(screen.getByRole('button', { name: '删除条件 invert' }));
    expect(onRemoveCondition).toHaveBeenCalledWith('invert');
  });
});

describe('DnsEditor', () => {
  it('omits default server address when creating fakeip or local servers and cleans legacy entries', async () => {
    const onCommit = vi.fn();
    render(DnsEditor, {
      props: {
        dns: {
          servers: [{ tag: 'dns_legacy_local', type: 'local', server: '1.1.1.1' }],
          rules: [],
        },
        outboundTags: ['直连'],
        ruleTags: [],
        onCommit,
      },
    });

    expect(screen.getByText('不支持 server 字段（编辑保存后可清理）')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: '添加 DNS 服务器' }));

    const tagInput = document.querySelector('input[name="dnsServerTag"]');
    const typeSelect = document.querySelector('select[name="dnsServerType"]');
    await fireEvent.input(tagInput, { target: { value: 'dns_fakeip' } });
    await fireEvent.change(typeSelect, { target: { value: 'fakeip' } });
    await fireEvent.click(screen.getByRole('button', { name: '完成' }));

    expect(onCommit).toHaveBeenCalledTimes(1);
    const committedServers = onCommit.mock.calls[0][0].servers;
    expect(committedServers[1]).toEqual({ tag: 'dns_fakeip', type: 'fakeip' });
    expect(committedServers[1]).not.toHaveProperty('server');

    await fireEvent.click(screen.getByRole('button', { name: '编辑此 DNS 服务器' }));
    await fireEvent.click(screen.getByRole('button', { name: '完成' }));

    expect(onCommit).toHaveBeenCalledTimes(2);
    expect(onCommit.mock.calls[1][0].servers[0]).toEqual({
      tag: 'dns_legacy_local',
      type: 'local',
    });
  });
});

function makeBaseAndDerived() {
  const base = {
    id: 'tpl_base',
    name: '家庭主路由',
    description: '基础网关',
    updatedAt: '2026-12-10T00:00:00Z',
    content: {
      log: { level: 'warn', timestamp: true },
      experimental: { clash_api: { external_controller: '127.0.0.1:9090' } },
      inbounds: [{ type: 'tproxy', tag: 'tproxy-in', listen_port: 7893 }],
      endpoints: [],
      node_groups: [{ tag: '香港节点', type: 'urltest', outbounds: ['{hk}'] }],
      policy_groups: [
        { tag: '直连', type: 'direct' },
        { tag: '默认代理', type: 'selector', outbounds: ['香港节点', '直连'], default: '香港节点' },
      ],
      rule_sets: [],
      route: { final: '默认代理', rules: [] },
      dns: { final: 'local_dns', servers: [{ tag: 'local_dns', type: 'local' }], rules: [] },
      services: [{ type: 'resolved', tag: 'resolved-svc' }],
    },
  };
  const derived = {
    id: 'tpl_child',
    name: 'OpenWrt 派生',
    description: 'ShellCrash 变体',
    updatedAt: '2026-12-10T00:01:00Z',
    baseTemplateId: 'tpl_base',
    overlay: {
      modules: {
        inbounds: [],
      },
    },
    content: {
      ...JSON.parse(JSON.stringify(base.content)),
      inbounds: [],
    },
  };
  return { base, derived };
}

describe('Template Inheritance UI (#81)', () => {
  it('renders inheritance badges on TemplateCardGrid and restricts derive action to non-derived templates', async () => {
    const { base, derived } = makeBaseAndDerived();
    const onDeriveTemplate = vi.fn();

    render(TemplateCardGrid, {
      props: {
        templates: [base, derived],
        profiles: [],
        onDeriveTemplate,
      },
    });

    expect(screen.getByText('被 1 个模板继承')).toBeInTheDocument();
    expect(screen.getByText('派生自 家庭主路由')).toBeInTheDocument();

    // Base template menu has "从此模板派生"
    await fireEvent.click(screen.getByRole('button', { name: '更多操作：家庭主路由' }));
    const deriveMenuItem = await screen.findByText('从此模板派生');
    await fireEvent.click(deriveMenuItem);
    expect(onDeriveTemplate).toHaveBeenCalledTimes(1);
    expect(onDeriveTemplate.mock.calls[0][0].id).toBe('tpl_base');

    // Derived template menu must NOT have "从此模板派生"
    await fireEvent.click(screen.getByRole('button', { name: '更多操作：OpenWrt 派生' }));
    expect(await screen.findByText('编辑模板')).toBeInTheDocument();
    expect(screen.queryByText('从此模板派生')).toBeNull();
  });

  it('shows read-only lock banner on inherited sub-tabs, supports base navigation and detach with ConfirmModal', async () => {
    const { base, derived } = makeBaseAndDerived();
    store.isAuthenticated = true;
    store.templatesLoaded = true;
    store.templates = [base, derived];
    store.templateSession = store.templateSession;
    store.selectedTemplateId = 'tpl_child';
    store.templateSubTab = 'node_groups';

    let detachCalled = false;
    const materialized = {
      id: 'tpl_child',
      name: 'OpenWrt 派生',
      description: 'ShellCrash 变体',
      updatedAt: '2026-12-10T01:00:00Z',
      content: JSON.parse(JSON.stringify(derived.content)),
    };

    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates/tpl_child/detach' && init?.method === 'POST') {
          detachCalled = true;
          return new Response(JSON.stringify(materialized), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          });
        }
        return new Response(JSON.stringify([base, derived]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }),
    );

    render(ConfirmModal);
    render(TemplateEditor);

    expect(screen.getByText('派生模板 · 派生自 家庭主路由')).toBeInTheDocument();
    expect(screen.getByText(/该分区当前只读并继承自基础模板「家庭主路由」/)).toBeInTheDocument();

    // Controls inside inherited node_groups fieldset are disabled
    const addNodeGroupBtn = screen.getByRole('button', { name: '添加节点分组' });
    expect(addNodeGroupBtn).toBeDisabled();

    // View base template navigates to base, then navigate back to derived
    const viewBaseBtns = screen.getAllByRole('button', { name: '查看基础模板' });
    await fireEvent.click(viewBaseBtns[0]);
    expect(store.selectedTemplateId).toBe('tpl_base');
    expect(screen.getByRole('button', { name: '从此模板派生' })).toBeInTheDocument();

    // Select derived again and detach with confirmation modal
    store.selectedTemplateId = 'tpl_child';
    await fireEvent.click(await screen.findByRole('button', { name: '脱离继承' }));
    expect(await screen.findByText('脱离继承并物化为独立模板')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '确认脱离继承' }));

    await waitFor(() => {
      expect(detachCalled).toBe(true);
      expect(store.selectedTemplate.baseTemplateId).toBeUndefined();
    });
    expect(screen.queryByText('派生模板 · 派生自 家庭主路由')).toBeNull();
  });

  it('toggles whole-module override and restore inherit in InboundEditor & TemplateEditor draft flow', async () => {
    const { base, derived } = makeBaseAndDerived();
    // Start child with no overrides at all
    derived.overlay = { modules: {} };
    derived.content = JSON.parse(JSON.stringify(base.content));

    store.isAuthenticated = true;
    store.templatesLoaded = true;
    store.templates = [base, derived];
    store.templateSession = adoptTemplate(adoptTemplate(createTemplateSession(), base), derived);
    store.selectedTemplateId = 'tpl_child';
    store.templateSubTab = 'inbounds';

    let savedBody = null;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates/tpl_child' && init?.method === 'PUT') {
          savedBody = JSON.parse(init.body);
          return new Response(
            JSON.stringify({
              ...derived,
              updatedAt: '2026-12-10T02:00:00Z',
              overlay: savedBody.overlay,
              content: { ...base.content, endpoints: savedBody.overlay.modules.endpoints ?? [] },
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        return new Response(JSON.stringify([base, derived]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }),
    );

    render(TemplateEditor);

    // Initially inherited -> add inbound & add endpoint are disabled
    expect(screen.getByRole('button', { name: '添加入站' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '添加端点' })).toBeDisabled();
    expect(screen.getAllByText('继承').length).toBeGreaterThanOrEqual(2);

    // Click override on endpoints (second "覆写本模块" button)
    const overrideButtons = screen.getAllByRole('button', { name: '覆写本模块' });
    await fireEvent.click(overrideButtons[1]);

    expect(screen.getByRole('button', { name: '添加端点' })).not.toBeDisabled();
    expect(screen.getByRole('button', { name: '添加入站' })).toBeDisabled();
    expect(store.isTemplateDirty('tpl_child')).toBe(true);

    // Save sends overlay without raw content
    await fireEvent.click(screen.getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(savedBody).not.toBeNull();
    });
    expect(savedBody.baseTemplateId).toBe('tpl_base');
    expect(savedBody.overlay).toEqual({ modules: { endpoints: [] } });
    expect(savedBody).not.toHaveProperty('content');

    // Restore inherit removes endpoints key from overlay
    await fireEvent.click(screen.getByRole('button', { name: '恢复继承' }));
    expect(store.selectedTemplate.overlay).toEqual({ modules: {} });
    expect(screen.getByRole('button', { name: '添加端点' })).toBeDisabled();
  });

  it('enforces read-only inherited state and per-module override toggles in ExperimentalEditor', async () => {
    const onToggleOverride = vi.fn();
    const onRestoreInherit = vi.fn();

    render(ExperimentalEditor, {
      props: {
        log: { level: 'warn' },
        experimental: { clash_api: { external_controller: '127.0.0.1:9090' } },
        ntp: null,
        certificate: null,
        services: [{ type: 'resolved', tag: 'resolved-svc' }],
        isDerived: true,
        overriddenModules: {
          log: true,
          experimental: false,
          ntp: false,
          certificate: false,
          services: false,
        },
        onToggleOverride,
        onRestoreInherit,
      },
    });

    // log is overridden -> editable & has "恢复继承"
    expect(document.querySelector('select[name="logLevel"]')).not.toBeDisabled();
    // experimental is inherited -> clash disable button is disabled
    expect(screen.getByRole('button', { name: '停用' })).toBeDisabled();

    await fireEvent.click(screen.getByRole('button', { name: '恢复继承' }));
    expect(onRestoreInherit).toHaveBeenCalledWith('log');

    const overrideBtns = screen.getAllByRole('button', { name: '覆写本模块' });
    await fireEvent.click(overrideBtns[0]);
    expect(onToggleOverride).toHaveBeenCalledWith('experimental');
  });

  it('renders InboundEditor read-only badges cleanly in standalone usage', () => {
    render(InboundEditor, {
      props: {
        inbounds: [{ type: 'tproxy', tag: 'tproxy-in', listen_port: 7893 }],
        endpoints: [],
        isDerived: true,
        inboundsOverridden: false,
        endpointsOverridden: true,
      },
    });

    expect(screen.getByText('继承')).toBeInTheDocument();
    expect(screen.getByText('本端覆写')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '添加入站' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '添加端点' })).not.toBeDisabled();
  });
});
