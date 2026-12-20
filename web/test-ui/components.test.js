import { afterEach, describe, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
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
import RouteRules from '../src/views/RouteRules.svelte';
import { createTemplateSession } from '../src/data/templateDraft.js';
import { store } from '../src/data/store.svelte.js';
import {
  closeActiveDrawer,
  confirmActiveModal,
  openDnsServerEditDrawer,
  openNodeGroupEditDrawer,
  seedStoreTemplates,
  switchTemplateTab,
} from './helpers.js';

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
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
    seedStoreTemplates(
      store,
      [
        {
          id: 'tpl_cascade_1',
          name: '联动测试模板',
          description: '',
          updatedAt: '2026-12-09T00:00:00Z',
          content: {
            node_groups: [{ tag: '香港节点', type: 'urltest', outbounds: ['{hk}'] }],
            policy_groups: [
              { tag: '直连', type: 'direct' },
              {
                tag: 'AI',
                type: 'selector',
                outbounds: ['香港节点', '直连'],
                default: '香港节点',
              },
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
      ],
      'tpl_cascade_1',
      'policy_groups',
    );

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
        screen.getByText('已将「AI」重命名为「OpenAI」，联动更新 3 处引用'),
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
    seedStoreTemplates(store, [base, derived], 'tpl_child', 'node_groups');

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

    seedStoreTemplates(store, [base, derived], 'tpl_child', 'inbounds');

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

describe('Route and DNS Overlay UI (#82)', () => {
  it('renders derived RouteRules in prepend -> base -> append order, handles suppress, stale cleanup, scalar override, and draft save', async () => {
    const { base, derived } = makeBaseAndDerived();
    base.content.route = {
      final: '默认代理',
      default_domain_resolver: 'local_dns',
      auto_detect_interface: true,
      rules: [{ action: 'sniff' }, { protocol: 'dns', action: 'hijack-dns' }],
    };
    derived.overlay = {
      modules: {},
      route: {
        rules: {
          prepend: [{ wifi_ssid: ['Office'], outbound: '默认代理' }],
          append: [{ ip_is_private: true, outbound: '直连' }],
          suppress: [{ domain: ['stale.example'], outbound: '直连' }],
        },
      },
    };
    derived.content = {
      ...JSON.parse(JSON.stringify(base.content)),
      route: {
        final: '默认代理',
        default_domain_resolver: 'local_dns',
        auto_detect_interface: true,
        rules: [
          { wifi_ssid: ['Office'], outbound: '默认代理' },
          { action: 'sniff' },
          { protocol: 'dns', action: 'hijack-dns' },
          { ip_is_private: true, outbound: '直连' },
        ],
      },
    };

    seedStoreTemplates(store, [base, derived], 'tpl_child', 'route');

    let savedBody = null;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates/tpl_child' && init?.method === 'PUT') {
          savedBody = JSON.parse(init.body);
          return new Response(
            JSON.stringify({
              ...derived,
              updatedAt: '2026-12-10T03:00:00Z',
              overlay: savedBody.overlay,
              content: JSON.parse(JSON.stringify(store.selectedTemplate.content)),
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        if (url === '/api/templates/tpl_child') {
          return new Response(
            JSON.stringify({
              ...derived,
              updatedAt: '2026-12-10T03:00:00Z',
              overlay: savedBody ? savedBody.overlay : derived.overlay,
              content: derived.content,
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

    render(ConfirmModal);
    render(TemplateEditor);

    // Execution order: prepend -> base -> append
    const listItems = Array.from(document.querySelectorAll('[role="listitem"][data-rule-zone]'));
    expect(listItems.map((el) => el.getAttribute('data-rule-zone'))).toEqual([
      'prepend',
      'base',
      'base',
      'append',
    ]);

    // Stale suppress alert + cleanup
    expect(screen.getByText(/失效屏蔽项：/)).toBeInTheDocument();
    expect(screen.getByText(/stale\.example/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '一键清理失效屏蔽项' }));
    expect(screen.queryByText(/失效屏蔽项：/)).toBeNull();
    expect(store.selectedTemplate.overlay.route.rules.suppress).toBeUndefined();
    expect(store.isTemplateDirty('tpl_child')).toBe(true);

    // Suppress second base rule (hijack-dns), then verify synthesized route.rules & unsuppress
    const suppressBtns = screen.getAllByRole('button', { name: '屏蔽此基础规则' });
    expect(suppressBtns.length).toBe(2);
    await fireEvent.click(suppressBtns[1]);
    expect(screen.getByText('已屏蔽')).toBeInTheDocument();
    expect(store.selectedTemplate.content.route.rules).toHaveLength(3);
    expect(store.selectedTemplate.content.route.rules.map((r) => r.action)).not.toContain(
      'hijack-dns',
    );

    // Scalar override on route.final (last "覆写" button is on final row)
    expect(document.querySelector('select[name="routeFinal"]')).toBeDisabled();
    const overrideBtns = screen.getAllByRole('button', { name: '覆写' });
    await fireEvent.click(overrideBtns[overrideBtns.length - 1]);
    const finalSelect = document.querySelector('select[name="routeFinal"]');
    expect(finalSelect).not.toBeDisabled();
    await fireEvent.change(finalSelect, { target: { value: '直连' } });
    expect(store.selectedTemplate.overlay.route.scalars.final).toBe('直连');

    // Add a prepended rule via "前置规则" Drawer
    await fireEvent.click(screen.getByRole('button', { name: '前置规则' }));
    const outboundSelect = document.querySelector('select[name="routeRuleOutbound"]');
    await fireEvent.change(outboundSelect, { target: { value: '直连' } });
    await fireEvent.click(screen.getByRole('button', { name: '确定' }));
    expect(store.selectedTemplate.overlay.route.rules.prepend).toHaveLength(2);
    expect(store.selectedTemplate.content.route.rules[1]).toEqual({ outbound: '直连' });

    // Save sends route overlay accurately
    await fireEvent.click(screen.getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(savedBody).not.toBeNull();
    });
    expect(savedBody.overlay.route.scalars.final).toBe('直连');
    expect(savedBody.overlay.route.rules.prepend).toHaveLength(2);
    expect(savedBody.overlay.route.rules.suppress).toEqual([
      { action: 'hijack-dns', protocol: 'dns' },
    ]);

    // Unsuppress restores inherited rule into draft & marks dirty
    await fireEvent.click(screen.getByRole('button', { name: '取消屏蔽' }));
    expect(screen.queryByText('已屏蔽')).toBeNull();
    expect(store.isTemplateDirty('tpl_child')).toBe(true);

    // Discard restores saved snapshot
    await fireEvent.click(screen.getByRole('button', { name: '放弃' }));
    await waitFor(() => {
      expect(store.selectedTemplate.overlay.route.rules.suppress).toEqual([
        { action: 'hijack-dns', protocol: 'dns' },
      ]);
    });
  });

  it('supports dns.servers tag partial merge, scalar overrides, stale cleanup, and dns.rules overlay in DnsEditor', async () => {
    const baseContent = {
      dns: {
        servers: [
          { tag: 'dns_direct', type: 'local' },
          { tag: 'dns_proxy', type: 'https', server: '1.1.1.1', path: '/dns-query' },
          {
            tag: 'dns_fakeip',
            type: 'fakeip',
            inet4_range: '198.18.0.0/15',
            inet6_range: 'fc00::/18',
          },
        ],
        strategy: 'prefer_ipv4',
        final: 'dns_direct',
        disable_cache: false,
        client_subnet: '114.114.114.114/24',
        cache_capacity: 4096,
        rules: [
          { domain_keyword: ['stun.'], server: 'dns_direct' },
          { rule_set: ['cn'], server: 'dns_direct' },
        ],
      },
    };
    let overlay = {
      modules: {},
      dns: {
        servers: {
          suppress: ['gone_server'],
        },
        rules: {
          prepend: [{ clash_mode: 'global', server: 'dns_proxy' }],
          append: [{ domain_suffix: ['lan'], server: 'dns_direct' }],
          suppress: [{ domain: ['gone.example'], server: 'dns_direct' }],
        },
      },
    };
    const onCommitOverlay = vi.fn((next) => {
      overlay = next;
    });

    render(ConfirmModal);
    const { rerender } = render(DnsEditor, {
      props: {
        dns: {
          ...baseContent.dns,
          rules: [
            ...overlay.dns.rules.prepend,
            ...baseContent.dns.rules,
            ...overlay.dns.rules.append,
          ],
        },
        isDerived: true,
        baseContent,
        overlay,
        outboundTags: ['直连'],
        ruleTags: ['cn'],
        templateContent: baseContent,
        onCommitOverlay,
      },
    });

    // DNS scalars start inherited & disabled until explicitly overridden
    expect(screen.getByRole('button', { name: '新增服务器' })).not.toBeDisabled();
    expect(document.querySelector('select[name="dnsStrategy"]')).toBeDisabled();
    expect(document.querySelector('select[name="dnsFinal"]')).toBeDisabled();
    expect(document.querySelector('input[name="dnsFlag-disable_cache"]')).toBeDisabled();
    expect(document.querySelector('input[name="dnsGlobalClientSubnet"]')).toBeDisabled();
    expect(document.querySelector('input[name="dnsCacheCapacity"]')).toBeDisabled();

    // Execution order: prepend -> base -> base -> append
    const listItems = Array.from(document.querySelectorAll('[role="listitem"][data-rule-zone]'));
    expect(listItems.map((el) => el.getAttribute('data-rule-zone'))).toEqual([
      'prepend',
      'base',
      'base',
      'append',
    ]);

    // Stale suppress cleanup (rules + servers)
    expect(screen.getByText(/失效屏蔽项：/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '一键清理失效屏蔽项' }));
    expect(overlay.dns.rules.suppress).toBeUndefined();
    await rerender({ overlay });

    expect(screen.getByText(/失效服务器 Overlay：/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '一键清理失效服务器 Overlay' }));
    expect(overlay.dns.servers).toBeUndefined();
    await rerender({ overlay });

    // Partial patch on dns_fakeip: tag is locked; clearing inet6_range writes null into patch
    const patchBtns = screen.getAllByRole('button', { name: '局部覆写' });
    await fireEvent.click(patchBtns[2]);
    const tagInput = document.querySelector('input[name="dnsServerTag"]');
    expect(tagInput).toBeDisabled();
    expect(tagInput.value).toBe('dns_fakeip');
    const inet4Input = document.querySelector('input[name="dnsServerInet4Range"]');
    const inet6Input = document.querySelector('input[name="dnsServerInet6Range"]');
    await fireEvent.input(inet4Input, { target: { value: '198.19.0.0/16' } });
    await fireEvent.input(inet6Input, { target: { value: '' } });
    await fireEvent.click(screen.getByRole('button', { name: '完成' }));

    expect(overlay.dns.servers.patch.dns_fakeip).toEqual({
      inet4_range: '198.19.0.0/16',
      inet6_range: null,
    });
    await rerender({ overlay });
    expect(document.querySelector('[data-dns-server-status="patched"]')).toBeInTheDocument();

    // Restore inheritance on patched server clears patch
    await fireEvent.click(screen.getByRole('button', { name: '恢复继承' }));
    expect(overlay.dns.servers).toBeUndefined();
    await rerender({ overlay });

    // Adding a server with an unsuppressed base tag is blocked until that base server is suppressed
    await fireEvent.click(screen.getByRole('button', { name: '新增服务器' }));
    await fireEvent.input(document.querySelector('input[name="dnsServerTag"]'), {
      target: { value: 'dns_direct' },
    });
    expect(screen.getByText(/与未屏蔽的基础 DNS 服务器 Tag「dns_direct」重名/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '完成' })).toBeDisabled();
    await fireEvent.click(screen.getAllByRole('button', { name: '取消' })[0]);
    await fireEvent.click(await screen.findByRole('button', { name: '放弃' }));

    // Suppress base dns_direct, then replace it via + 新增服务器
    const serverSuppressBtns = screen.getAllByRole('button', { name: '屏蔽' });
    await fireEvent.click(serverSuppressBtns[0]);
    expect(overlay.dns.servers.suppress).toEqual(['dns_direct']);
    await rerender({ overlay });
    expect(screen.getByText('已屏蔽')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: '新增服务器' }));
    await fireEvent.input(document.querySelector('input[name="dnsServerTag"]'), {
      target: { value: 'dns_direct' },
    });
    await fireEvent.change(document.querySelector('select[name="dnsServerType"]'), {
      target: { value: 'dhcp' },
    });
    await fireEvent.input(document.querySelector('input[name="dnsServerInterface"]'), {
      target: { value: 'br-lan' },
    });
    await fireEvent.click(screen.getByRole('button', { name: '完成' }));
    expect(overlay.dns.servers.add).toEqual([
      { tag: 'dns_direct', type: 'dhcp', interface: 'br-lan' },
    ]);
    await rerender({ overlay });
    const rows = Array.from(document.querySelectorAll('[role="listitem"][data-dns-server-status]'));
    expect(rows.some((r) => r.getAttribute('data-dns-server-status') === 'added')).toBe(true);

    // DNS scalar overrides: strategy, client_subnet, cache_capacity, final
    const scalarOverrideBtns = screen.getAllByRole('button', { name: '覆写' });
    // First scalar button is dns.strategy, last is dns.final
    await fireEvent.click(scalarOverrideBtns[0]);
    await rerender({ overlay });
    const strategySelect = document.querySelector('select[name="dnsStrategy"]');
    expect(strategySelect).not.toBeDisabled();
    await fireEvent.change(strategySelect, { target: { value: 'ipv4_only' } });
    expect(overlay.dns.scalars.strategy).toBe('ipv4_only');
    await rerender({ overlay });

    const finalOverrideBtn = screen.getAllByRole('button', { name: '覆写' }).at(-1);
    await fireEvent.click(finalOverrideBtn);
    await rerender({ overlay });
    const finalSelect = document.querySelector('select[name="dnsFinal"]');
    expect(finalSelect).not.toBeDisabled();
    await fireEvent.change(finalSelect, { target: { value: 'dns_proxy' } });
    expect(overlay.dns.scalars.final).toBe('dns_proxy');
    await rerender({ overlay });

    // Scalar override: disable_cache flag, client_subnet, cache_capacity, then clear strategy
    const allOverrideBtns = screen.getAllByRole('button', { name: '覆写' });
    await fireEvent.click(allOverrideBtns[0]); // disable_cache
    await rerender({ overlay });
    const cacheCheck = document.querySelector('input[name="dnsFlag-disable_cache"]');
    expect(cacheCheck).not.toBeDisabled();
    await fireEvent.click(cacheCheck);
    expect(overlay.dns.scalars.disable_cache).toBe(true);
    await rerender({ overlay });

    // client_subnet override + clear to null
    const nextOverrideBtns = screen.getAllByRole('button', { name: '覆写' });
    await fireEvent.click(nextOverrideBtns[2]); // client_subnet (after disable_expire, reverse_mapping)
    await rerender({ overlay });
    const subnetInput = document.querySelector('input[name="dnsGlobalClientSubnet"]');
    expect(subnetInput).not.toBeDisabled();
    await fireEvent.change(subnetInput, { target: { value: '' } });
    expect(overlay.dns.scalars.client_subnet).toBeNull();
    await rerender({ overlay });

    // cache_capacity override
    const capOverrideBtn = screen.getAllByRole('button', { name: '覆写' })[2];
    await fireEvent.click(capOverrideBtn);
    await rerender({ overlay });
    const capInput = document.querySelector('input[name="dnsCacheCapacity"]');
    expect(capInput).not.toBeDisabled();
    await fireEvent.change(capInput, { target: { value: '8192' } });
    expect(overlay.dns.scalars.cache_capacity).toBe(8192);
    await rerender({ overlay });

    // Clear strategy override -> restores inheritance
    await fireEvent.click(screen.getAllByRole('button', { name: '恢复继承' })[0]);
    expect(overlay.dns.scalars.strategy).toBeUndefined();

    // Standalone RouteRules smoke check
    cleanup();
    const onRouteOverlay = vi.fn();
    render(RouteRules, {
      props: {
        route: { final: '直连', rules: [{ action: 'sniff' }] },
        isDerived: true,
        baseContent: { route: { final: '直连', rules: [{ action: 'sniff' }] } },
        overlay: { modules: {} },
        policyTags: ['直连'],
        onCommitOverlay: onRouteOverlay,
      },
    });
    await fireEvent.click(screen.getByRole('button', { name: '屏蔽此基础规则' }));
    expect(onRouteOverlay).toHaveBeenCalledWith({
      modules: {},
      route: { rules: { suppress: [{ action: 'sniff' }] } },
    });
  });

  it('persists derived DNS servers patch and scalar overrides through TemplateEditor save & discard workflow', async () => {
    const base = {
      id: 'tpl_base',
      name: '基础模板',
      description: '',
      updatedAt: '2026-12-10T01:00:00Z',
      content: {
        node_groups: [{ type: 'urltest', tag: 'HK', outbounds: ['{hk}'] }],
        policy_groups: [
          { type: 'direct', tag: '直连' },
          { type: 'selector', tag: '默认代理', outbounds: ['HK', '直连'] },
        ],
        rule_sets: [{ type: 'inline', tag: 'cn', rules: [{ domain_suffix: ['cn'] }] }],
        dns: {
          strategy: 'prefer_ipv4',
          final: 'dns_direct',
          servers: [
            { tag: 'dns_direct', type: 'udp', server: '223.5.5.5', detour: '直连' },
            { tag: 'dns_proxy', type: 'https', server: '1.1.1.1', detour: '默认代理' },
          ],
          rules: [{ rule_set: ['cn'], server: 'dns_direct' }],
        },
        route: { final: '默认代理', rules: [{ action: 'sniff' }] },
      },
    };
    const derived = {
      id: 'tpl_child',
      name: 'OpenWrt 网关 (派生)',
      description: '',
      updatedAt: '2026-12-10T02:00:00Z',
      baseTemplateId: 'tpl_base',
      overlay: { modules: {} },
      content: JSON.parse(JSON.stringify(base.content)),
    };

    seedStoreTemplates(store, [base, derived], 'tpl_child', 'dns');

    let savedBody = null;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates/tpl_child' && init?.method === 'PUT') {
          savedBody = JSON.parse(init.body);
          return new Response(
            JSON.stringify({
              ...derived,
              updatedAt: '2026-12-10T03:00:00Z',
              overlay: savedBody.overlay,
              content: JSON.parse(JSON.stringify(store.selectedTemplate.content)),
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        if (url === '/api/templates/tpl_child') {
          return new Response(
            JSON.stringify({
              ...derived,
              updatedAt: '2026-12-10T03:00:00Z',
              overlay: savedBody ? savedBody.overlay : derived.overlay,
              content: derived.content,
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

    render(ConfirmModal);
    render(TemplateEditor);

    // Patch dns_direct server address -> synthesized content & overlay update live
    await fireEvent.click(screen.getAllByRole('button', { name: '局部覆写' })[0]);
    await fireEvent.input(document.querySelector('input[name="dnsServerAddress"]'), {
      target: { value: '119.29.29.29' },
    });
    await fireEvent.click(screen.getByRole('button', { name: '完成' }));
    expect(store.selectedTemplate.overlay.dns.servers.patch.dns_direct).toEqual({
      server: '119.29.29.29',
    });
    expect(store.selectedTemplate.content.dns.servers[0]).toEqual({
      tag: 'dns_direct',
      type: 'udp',
      server: '119.29.29.29',
      detour: '直连',
    });
    expect(store.isTemplateDirty('tpl_child')).toBe(true);

    // Save sends overlay.dns.servers.patch
    await fireEvent.click(screen.getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(savedBody).not.toBeNull();
    });
    expect(savedBody.overlay.dns.servers.patch.dns_direct).toEqual({
      server: '119.29.29.29',
    });

    // Clear patch -> marks dirty -> Discard restores saved patch
    await fireEvent.click(screen.getByRole('button', { name: '恢复继承' }));
    expect(store.selectedTemplate.overlay.dns).toBeUndefined();
    expect(store.isTemplateDirty('tpl_child')).toBe(true);

    await fireEvent.click(screen.getByRole('button', { name: '放弃' }));
    await waitFor(() => {
      expect(store.selectedTemplate.overlay.dns?.servers?.patch?.dns_direct).toEqual({
        server: '119.29.29.29',
      });
    });
  });

  it('shows derived template + profile impacts when deleting base template from list or edit page and surfaces 409 error', async () => {
    const base = {
      id: 'tpl_base',
      name: '网关基础模板',
      description: '基础',
      updatedAt: '2026-12-10T01:00:00Z',
      content: {
        node_groups: [{ type: 'urltest', tag: 'HK', outbounds: ['{hk}'] }],
        policy_groups: [{ type: 'direct', tag: '直连' }],
      },
    };
    const childA = {
      id: 'tpl_child_a',
      name: 'OpenWrt 变体',
      description: '',
      updatedAt: '2026-12-10T02:00:00Z',
      baseTemplateId: 'tpl_base',
      overlay: { modules: { log: { level: 'debug' } } },
      content: JSON.parse(JSON.stringify(base.content)),
    };
    const childB = {
      id: 'tpl_child_b',
      name: 'AppleTV 变体',
      description: '',
      updatedAt: '2026-12-10T03:00:00Z',
      baseTemplateId: 'tpl_base',
      overlay: { modules: {} },
      content: JSON.parse(JSON.stringify(base.content)),
    };

    seedStoreTemplates(store, [base, childA, childB], null, 'node_groups');
    store.profiles = [{ id: 'prof_1', name: '客厅路由器', templateId: 'tpl_base', sourceIds: [] }];

    const deleteCalls = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (init?.method === 'DELETE') {
          deleteCalls.push(url);
          if (url === '/api/templates/tpl_base') {
            return new Response(
              JSON.stringify({
                error:
                  "cannot delete base template '网关基础模板': inherited by derived templates 'OpenWrt 变体', 'AppleTV 变体'",
              }),
              { status: 409, headers: { 'Content-Type': 'application/json' } },
            );
          }
          return new Response(null, { status: 204 });
        }
        return new Response(JSON.stringify([base, childA, childB]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }),
    );

    render(ConfirmModal);
    render(TemplateEditor);

    // 1. Delete from card list view
    await fireEvent.click(screen.getByRole('button', { name: '更多操作：网关基础模板' }));
    await fireEvent.click(screen.getByRole('menuitem', { name: '删除模板' }));
    expect(await screen.findByText(/存在 2 个派生模板继承与 1 个订阅引用/)).toBeInTheDocument();
    expect(screen.getByText(/派生模板：OpenWrt 变体/)).toBeInTheDocument();
    expect(screen.getByText(/派生模板：AppleTV 变体/)).toBeInTheDocument();
    expect(screen.getByText(/订阅：客厅路由器/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '删除' }));
    await waitFor(() => {
      expect(deleteCalls).toContain('/api/templates/tpl_base');
    });
    expect(
      await screen.findByText(/cannot delete base template '网关基础模板'/),
    ).toBeInTheDocument();

    // 2. Delete from TemplateEditor edit page
    store.selectedTemplateId = 'tpl_base';
    await tick();
    await fireEvent.click(screen.getByRole('button', { name: '删除模板' }));
    expect(await screen.findByText(/存在 2 个派生模板继承与 1 个订阅引用/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '取消' }));

    // 3. Delete unprotected derived template from edit page navigates back
    store.selectedTemplateId = 'tpl_child_b';
    await tick();
    await fireEvent.click(screen.getByRole('button', { name: '删除模板' }));
    expect(await screen.findByText(/确定删除配置模板「AppleTV 变体」吗/)).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '删除' }));
    await waitFor(() => {
      expect(store.selectedTemplateId).toBeNull();
    });
  });

  it('cascades base template tag renames across derived template overlays and saves atomically with derivedUpdates', async () => {
    const base = {
      id: 'tpl_base',
      name: '基础网关',
      description: '',
      updatedAt: '2026-12-10T01:00:00Z',
      content: {
        node_groups: [{ type: 'urltest', tag: '香港节点', outbounds: ['{hk}'] }],
        policy_groups: [
          { type: 'direct', tag: '直连' },
          {
            type: 'selector',
            tag: '默认代理',
            outbounds: ['香港节点', '直连'],
            default: '香港节点',
          },
        ],
        rule_sets: [
          { type: 'inline', tag: 'corp-local', rules: [{ domain_suffix: ['corp.internal'] }] },
        ],
        dns: {
          final: 'dns_local',
          servers: [{ tag: 'dns_local', type: 'udp', server: '223.5.5.5', detour: '直连' }],
          rules: [{ rule_set: ['corp-local'], server: 'dns_local' }],
        },
        route: {
          final: '默认代理',
          rules: [{ rule_set: ['corp-local'], outbound: '香港节点' }],
        },
      },
    };
    const childAffected = {
      id: 'tpl_child_1',
      name: 'OpenWrt',
      description: '',
      updatedAt: '2026-12-10T02:00:00Z',
      baseTemplateId: 'tpl_base',
      overlay: {
        modules: {},
        route: {
          scalars: { final: '香港节点' },
          rules: {
            prepend: [{ domain: ['a.example'], outbound: '香港节点', rule_set: ['corp-local'] }],
            suppress: [{ outbound: '香港节点', rule_set: ['corp-local'] }],
          },
        },
        dns: {
          servers: {
            patch: { dns_local: { detour: '香港节点' } },
          },
          rules: {
            suppress: [{ rule_set: ['corp-local'], server: 'dns_local' }],
          },
        },
      },
      content: {},
    };
    const childClean = {
      id: 'tpl_child_2',
      name: '旁路由',
      description: '',
      updatedAt: '2026-12-10T03:00:00Z',
      baseTemplateId: 'tpl_base',
      overlay: { modules: { log: { level: 'debug' } } },
      content: {},
    };

    seedStoreTemplates(store, [base, childAffected, childClean], 'tpl_base', 'node_groups');

    let putBody = null;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates/tpl_base' && init?.method === 'PUT') {
          putBody = JSON.parse(init.body);
          return new Response(
            JSON.stringify({
              ...base,
              updatedAt: '2026-12-10T05:00:00Z',
              content: putBody.content,
            }),
            { status: 200, headers: { 'Content-Type': 'application/json' } },
          );
        }
        return new Response(
          JSON.stringify([
            { ...base, updatedAt: '2026-12-10T05:00:00Z' },
            {
              ...childAffected,
              updatedAt: '2026-12-10T05:00:01Z',
              overlay: putBody?.derivedUpdates?.[0]?.overlay ?? childAffected.overlay,
            },
            childClean,
          ]),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }),
    );

    render(ConfirmModal);
    render(TemplateEditor);

    // 1. Rename node group 香港节点 -> HK节点
    const ngTagInput = await openNodeGroupEditDrawer('香港节点');
    expect(ngTagInput).not.toBeNull();
    await fireEvent.input(ngTagInput, { target: { value: 'HK节点' } });
    await fireEvent.blur(ngTagInput);
    await closeActiveDrawer();

    expect(store.isTemplateDirty('tpl_base')).toBe(true);
    expect(store.isTemplateDirty('tpl_child_1')).toBe(true);
    expect(store.isTemplateDirty('tpl_child_2')).toBe(false);
    expect(store.templates.find((t) => t.id === 'tpl_child_1').overlay.route.scalars.final).toBe(
      'HK节点',
    );
    expect(
      store.templates.find((t) => t.id === 'tpl_child_1').overlay.dns.servers.patch.dns_local
        .detour,
    ).toBe('HK节点');
    expect(screen.getByText(/联动更新 1 个派生模板（「OpenWrt」）/)).toBeInTheDocument();

    // 2. Switch to rule_sets tab & rename inline corp-local -> office-local
    await switchTemplateTab('rule_sets');
    const rsTagInput = document.querySelector('#rule-inline-tag-0');
    expect(rsTagInput).not.toBeNull();
    await fireEvent.input(rsTagInput, { target: { value: 'office-local' } });
    await fireEvent.blur(rsTagInput);
    expect(
      store.templates.find((t) => t.id === 'tpl_child_1').overlay.route.rules.suppress[0].rule_set,
    ).toEqual(['office-local']);

    // 3. Switch to dns tab & rename dns_local -> dns_cn via drawer
    await switchTemplateTab('dns');
    const srvTagInput = await openDnsServerEditDrawer();
    await fireEvent.input(srvTagInput, { target: { value: 'dns_cn' } });
    await fireEvent.click(screen.getByRole('button', { name: '完成' }));

    const updatedOverlay = store.templates.find((t) => t.id === 'tpl_child_1').overlay;
    expect(updatedOverlay.dns.servers.patch.dns_local).toBeUndefined();
    expect(updatedOverlay.dns.servers.patch.dns_cn).toEqual({ detour: 'HK节点' });
    expect(updatedOverlay.dns.rules.suppress[0].server).toBe('dns_cn');

    // 4. Save base sends single atomic PUT with derivedUpdates and clears dirty on both
    await fireEvent.click(screen.getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(putBody).not.toBeNull();
    });
    expect(putBody.derivedUpdates).toHaveLength(1);
    expect(putBody.derivedUpdates[0].id).toBe('tpl_child_1');
    expect(putBody.derivedUpdates[0].overlay.route.scalars.final).toBe('HK节点');
    expect(putBody.derivedUpdates[0].overlay.dns.servers.patch.dns_cn).toEqual({
      detour: 'HK节点',
    });
    await waitFor(() => {
      expect(store.isTemplateDirty('tpl_base')).toBe(false);
    });
    expect(store.isTemplateDirty('tpl_child_1')).toBe(false);
  });

  it('displays server 400 error when base template save breaks derived closed loop, and discards cascaded drafts cleanly', async () => {
    const base = {
      id: 'tpl_base',
      name: '基础网关',
      description: '',
      updatedAt: '2026-12-10T01:00:00Z',
      content: {
        node_groups: [{ type: 'urltest', tag: '香港节点', outbounds: ['{hk}'] }],
        policy_groups: [
          { type: 'direct', tag: '直连' },
          {
            type: 'selector',
            tag: '默认代理',
            outbounds: ['香港节点', '直连'],
            default: '香港节点',
          },
        ],
        dns: { servers: [{ tag: 'dns_direct', type: 'local' }] },
        route: { final: '默认代理', rules: [{ action: 'sniff' }] },
      },
    };
    const child = {
      id: 'tpl_child',
      name: 'OpenWrt 派生',
      description: '',
      updatedAt: '2026-12-10T02:00:00Z',
      baseTemplateId: 'tpl_base',
      overlay: { modules: {}, route: { scalars: { final: '香港节点' } } },
      content: JSON.parse(JSON.stringify(base.content)),
    };

    seedStoreTemplates(store, [base, child], 'tpl_base', 'node_groups');

    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates/tpl_base' && init?.method === 'PUT') {
          return new Response(
            JSON.stringify({
              error:
                'cannot save base template: derived template "OpenWrt 派生": route.final references undefined outbound "香港节点"',
            }),
            { status: 400, headers: { 'Content-Type': 'application/json' } },
          );
        }
        if (url === '/api/templates/tpl_base') {
          return new Response(JSON.stringify(base), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          });
        }
        if (url === '/api/templates/tpl_child') {
          return new Response(JSON.stringify(child), {
            status: 200,
            headers: { 'Content-Type': 'application/json' },
          });
        }
        return new Response(JSON.stringify([base, child]), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        });
      }),
    );

    render(ConfirmModal);
    render(TemplateEditor);

    // 1. Trigger a cascade rename, verify child dirty, then save -> backend returns 400 naming derived template
    const ngTagInput = await openNodeGroupEditDrawer('香港节点');
    await fireEvent.input(ngTagInput, { target: { value: 'HK' } });
    await fireEvent.blur(ngTagInput);
    await closeActiveDrawer();

    expect(store.isTemplateDirty('tpl_base')).toBe(true);
    expect(store.isTemplateDirty('tpl_child')).toBe(true);

    await fireEvent.click(screen.getByRole('button', { name: '保存' }));
    expect(
      await screen.findByText(/cannot save base template: derived template "OpenWrt 派生"/),
    ).toBeInTheDocument();
    expect(store.isTemplateDirty('tpl_base')).toBe(true);

    // 2. Discarding base confirms and resets BOTH base and cascaded child drafts cleanly
    await fireEvent.click(screen.getByRole('button', { name: '放弃' }));
    expect(await screen.findByText(/放弃基础模板及联动派生草稿/)).toBeInTheDocument();
    await confirmActiveModal('一并放弃');
    await waitFor(() => {
      expect(store.isTemplateDirty('tpl_base')).toBe(false);
    });
    expect(store.isTemplateDirty('tpl_child')).toBe(false);
    expect(store.templates.find((t) => t.id === 'tpl_child').overlay.route.scalars.final).toBe(
      '香港节点',
    );
  });

  it('allows read-only browsing, search, and drawer inspection on inherited node_groups/policy_groups/rule_sets while disabling mutations (Spec #1)', async () => {
    const { base, derived } = makeBaseAndDerived();
    base.content.node_groups.push({ tag: '日本节点', type: 'selector', outbounds: ['{jp}'] });
    base.content.rule_sets = [
      {
        name: 'GeoSite',
        type: 'remote',
        tag_prefix: 'geosite-',
        tag: ['cn'],
        format: 'binary',
        url: 'https://example.com/{tag}.srs',
      },
    ];
    derived.content = JSON.parse(JSON.stringify(base.content));
    seedStoreTemplates(store, [base, derived], 'tpl_child', 'node_groups');

    render(TemplateEditor);

    // 1. node_groups: 继承 badge + search enabled + readonly drawer opens + mutation disabled
    expect(screen.getAllByText('继承').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByRole('button', { name: '添加节点分组' })).toBeDisabled();
    const ngSearch = screen.getByLabelText('搜索节点分组或正则');
    expect(ngSearch).not.toBeDisabled();
    await fireEvent.input(ngSearch, { target: { value: '日本' } });
    expect(screen.queryByText('香港节点')).toBeNull();
    expect(screen.getByText('日本节点')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: '操作节点分组 日本节点' }));
    await fireEvent.click(await screen.findByRole('menuitem', { name: '查看详情' }));
    const ngTagInput = document.querySelector('#drawer-ng-tag');
    expect(ngTagInput).not.toBeNull();
    expect(ngTagInput).toBeDisabled();
    await fireEvent.click(screen.getByRole('button', { name: '取消' }));

    // 2. policy_groups: 继承 badge + add disabled + readonly drawer opens
    await switchTemplateTab('policy_groups');
    expect(screen.getAllByText('继承').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByRole('button', { name: '添加出站策略组' })).toBeDisabled();
    await fireEvent.click(screen.getByRole('button', { name: '操作策略组 默认代理' }));
    await fireEvent.click(await screen.findByRole('menuitem', { name: '查看详情' }));
    const pgTagInput = document.querySelector('#drawer-pg-tag');
    expect(pgTagInput).not.toBeNull();
    expect(pgTagInput).toBeDisabled();
    await fireEvent.click(screen.getByRole('button', { name: '取消' }));

    // 3. rule_sets: 继承 badge + expand/collapse enabled + write controls disabled
    await switchTemplateTab('rule_sets');
    expect(screen.getAllByText('继承').length).toBeGreaterThanOrEqual(1);
    expect(screen.getByRole('button', { name: '添加规则源' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '删除此规则源' })).toBeDisabled();
    expect(screen.getByLabelText('规则源名称')).toBeDisabled();
    const toggleExpandBtn = screen.getByRole('button', { name: '收起此源' });
    expect(toggleExpandBtn).not.toBeDisabled();
    await fireEvent.click(toggleExpandBtn);
    expect(screen.getByRole('button', { name: '展开此源' })).toBeInTheDocument();
  });

  it('sends unsaved dirty baseContent in derived preview requests and re-synthesizes children on non-rename base edits (Spec #2)', async () => {
    const { base, derived } = makeBaseAndDerived();
    seedStoreTemplates(store, [base, derived], 'tpl_base', 'dns');

    let capturedPreviewBody = null;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/templates/tpl_child/preview' && init?.method === 'POST') {
          capturedPreviewBody = JSON.parse(init.body);
          return new Response(
            JSON.stringify({
              config: { dns: { strategy: 'ipv4_only' } },
              matchedMap: {},
              totalNodes: 0,
              usedCount: 0,
              etag: 'e1',
              singBoxCheck: { available: false, ok: true },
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

    // 1. Non-rename edit on base (edit DNS server strategy via scalar control in DnsEditor)
    const dnsFinalSelect = document.querySelector('select[name="dnsFinal"]');
    expect(dnsFinalSelect).not.toBeNull();
    // Add a second DNS server so changing base dns.rules re-synthesizes derived child immediately
    await fireEvent.click(screen.getByRole('button', { name: '添加 DNS 服务器' }));
    await fireEvent.input(document.querySelector('input[name="dnsServerTag"]'), {
      target: { value: 'dns_backup' },
    });
    await fireEvent.click(screen.getByRole('button', { name: '完成' }));

    expect(store.isTemplateDirty('tpl_base')).toBe(true);
    expect(store.isTemplateDirty('tpl_child')).toBe(false);
    expect(store.templates.find((t) => t.id === 'tpl_child').content.dns.servers).toHaveLength(2);

    // 2. Preview derived template while base is dirty -> sends baseContent + renders dirty-base banner
    store.selectedTemplateId = 'tpl_child';
    await tick();
    await fireEvent.click(screen.getByRole('button', { name: '预览编译' }));
    await waitFor(() => {
      expect(capturedPreviewBody).not.toBeNull();
    });
    expect(capturedPreviewBody.baseContent.dns.servers).toHaveLength(2);
    expect(
      screen.getByText(/当前正在基于基础模板「家庭主路由」未保存草稿实时预览合成效果/),
    ).toBeInTheDocument();
  });
});
