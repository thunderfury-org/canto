import { afterEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import MultiSelect from '../src/components/MultiSelect.svelte';
import ConfirmModal from '../src/components/ConfirmModal.svelte';
import Drawer from '../src/components/Drawer.svelte';
import TemplateEditor from '../src/views/TemplateEditor.svelte';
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
  store.templatesLoaded = false;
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

    await fireEvent.click(screen.getByText('选择节点分组...'));

    const popover = container.querySelector('.max-w-lg');
    expect(popover).not.toBeNull();
    expect(popover.className).not.toContain('min-w-[340px]');

    const checkbox = container.querySelector('input[type="checkbox"]');
    expect(checkbox).not.toBeNull();
    await fireEvent.click(checkbox);
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenLastCalledWith(['香港节点']);

    await fireEvent.keyDown(screen.getByPlaceholderText('搜索分组或出站...'), { key: 'Escape' });
    expect(screen.queryByPlaceholderText('搜索分组或出站...')).toBeNull();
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

    await fireEvent.click(screen.getByRole('button', { name: '新建空白模板' }));

    await waitFor(() => {
      expect(store.selectedTemplateId).toBe('tpl_new_1');
    });
    expect(screen.queryByText(/lastSyncedTplId/)).toBeNull();
  });
});
