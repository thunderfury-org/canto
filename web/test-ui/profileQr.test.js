import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import App from '../src/App.svelte';
import { store } from '../src/data/store.svelte.js';
import { AUTH_CHECKING } from '../src/data/studioAuth.js';

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function mockStudioApi(profiles) {
  vi.stubGlobal(
    'fetch',
    vi.fn(async (input) => {
      const url = typeof input === 'string' ? input : input.url;
      if (url.endsWith('/api/auth/capabilities')) {
        return jsonResponse({
          studioEnabled: true,
          gatewayEnabled: false,
          passwordConfigured: true,
          initialized: true,
        });
      }
      if (url.endsWith('/api/auth/verify')) {
        return jsonResponse({ ok: true });
      }
      if (url.endsWith('/api/templates')) {
        return jsonResponse([{ id: 'tpl_1', name: '基础模板', description: '', content: {} }]);
      }
      if (url.endsWith('/api/sources')) {
        return jsonResponse([
          { id: 'src_1', name: '机场节点源', type: 'subscription', nodes: [{ tag: 'HK-1' }] },
        ]);
      }
      if (url.endsWith('/api/profiles')) {
        return jsonResponse(profiles);
      }
      if (url.endsWith('/api/status')) {
        return jsonResponse({
          startedAt: '2026-12-29T00:00:00Z',
          uptimeSecs: 120,
        });
      }
      return jsonResponse({ error: `unexpected fetch: ${url}` }, 404);
    }),
  );
}

function resetStore() {
  window.location.hash = '';
  store.authPhase = AUTH_CHECKING;
  store.isAuthenticated = false;
  store.currentTab = 'dashboard';
  store.templates = [];
  store.sources = [];
  store.profiles = [];
  store.templatesLoaded = false;
  store.sourcesLoaded = false;
  store.profilesLoaded = false;
  store.selectedProfileId = null;
  store.creatingProfile = false;
  store.profileDraft = null;
  store.profileSaveError = '';
}

beforeEach(() => {
  resetStore();
  window.location.hash = '#/profiles';
  store.currentTab = 'profiles';
  mockStudioApi([
    {
      id: 'prof_demo',
      name: '主力订阅',
      description: '移动端使用',
      templateId: 'tpl_1',
      sourceIds: ['src_1'],
      token: 'tok_demo',
      publicUrl: 'http://0.0.0.0:5800/sub/tok_demo',
    },
  ]);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  resetStore();
});

describe('ProfileView QR modal', () => {
  test('opens QR modal from profile list row and falls back wildcard host to window origin', async () => {
    render(App);

    const qrBtn = await screen.findByRole('button', { name: '二维码' });
    await fireEvent.click(qrBtn);

    const dialog = screen.getByRole('dialog', { name: '扫码导入 sing-box' });
    expect(dialog).toHaveAttribute('open');

    const expectedSubUrl = `${window.location.origin}/sub/tok_demo`;
    const expectedImportUrl = `sing-box://import-remote-profile?url=${encodeURIComponent(expectedSubUrl)}#${encodeURIComponent('主力订阅')}`;

    expect(
      within(dialog).getByRole('img', { name: 'sing-box 导入链接二维码：主力订阅' }),
    ).toBeInTheDocument();
    expect(within(dialog).getByRole('link', { name: '在 sing-box 中打开' })).toHaveAttribute(
      'href',
      expectedImportUrl,
    );
    expect(within(dialog).getByRole('button', { name: '复制导入链接' })).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: '复制原始链接' })).toBeInTheDocument();
    expect(within(dialog).getByText(expectedSubUrl)).toBeInTheDocument();
    expect(dialog.textContent).not.toContain('0.0.0.0');

    // Close via button
    await fireEvent.click(within(dialog).getByRole('button', { name: '关闭' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '扫码导入 sing-box' })).toBeNull();
    });
  });

  test('keeps QR button enabled in drawer when dirty and uses saved profile name with warning', async () => {
    window.location.hash = '#/profiles?id=prof_https';
    store.selectedProfileId = 'prof_https';
    mockStudioApi([
      {
        id: 'prof_https',
        name: '已保存名称',
        description: '',
        templateId: 'tpl_1',
        sourceIds: ['src_1'],
        token: 'tok_https',
        publicUrl: 'https://canto.example.com/sub/tok_https',
      },
    ]);

    render(App);

    const nameInput = await screen.findByLabelText('订阅名称');
    await fireEvent.input(nameInput, { target: { value: '未保存的新名称' } });

    const drawer = screen.getByRole('dialog', { name: '编辑订阅' });
    const drawerQrBtn = within(drawer).getByRole('button', { name: '二维码' });
    expect(drawerQrBtn).not.toBeDisabled();

    await fireEvent.click(drawerQrBtn);

    const qrDialog = screen.getByRole('dialog', { name: '扫码导入 sing-box' });
    expect(qrDialog).toHaveAttribute('open');
    expect(
      within(qrDialog).getByText('当前二维码对应已保存版本，未保存的修改需保存后生效。'),
    ).toBeInTheDocument();
    const expectedImportUrl = `sing-box://import-remote-profile?url=${encodeURIComponent('https://canto.example.com/sub/tok_https')}#${encodeURIComponent('已保存名称')}`;
    expect(within(qrDialog).getByRole('link', { name: '在 sing-box 中打开' })).toHaveAttribute(
      'href',
      expectedImportUrl,
    );

    // Close via cancel (Escape) event without closing the underlying drawer
    await fireEvent(qrDialog, new Event('cancel', { cancelable: true }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: '扫码导入 sing-box' })).toBeNull();
    });
    expect(screen.getByRole('dialog', { name: '编辑订阅' })).toHaveAttribute('open');
  });
});

describe('DashboardView QR modal reachability notices', () => {
  test('shows amber warning for loopback URL', async () => {
    window.location.hash = '#/dashboard';
    store.currentTab = 'dashboard';
    mockStudioApi([
      {
        id: 'prof_local',
        name: '本地测试',
        description: '',
        templateId: 'tpl_1',
        sourceIds: ['src_1'],
        token: 'tok_local',
        publicUrl: 'http://127.0.0.1:5800/sub/tok_local',
      },
    ]);

    render(App);

    await screen.findByText('本地测试');
    await fireEvent.click(screen.getByRole('button', { name: '二维码' }));
    const dialog = screen.getByRole('dialog', { name: '扫码导入 sing-box' });
    expect(within(dialog).getByText(/本机回环或通配地址/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/当前使用明文 HTTP 地址/)).toBeNull();
  });

  test('shows info hint for non-loopback HTTP URL', async () => {
    window.location.hash = '#/dashboard';
    store.currentTab = 'dashboard';
    mockStudioApi([
      {
        id: 'prof_lan',
        name: '局域网订阅',
        description: '',
        templateId: 'tpl_1',
        sourceIds: ['src_1'],
        token: 'tok_lan',
        publicUrl: 'http://192.168.1.10:5800/sub/tok_lan',
      },
    ]);

    render(App);

    await screen.findByText('局域网订阅');
    await fireEvent.click(screen.getByRole('button', { name: '二维码' }));
    const dialog = screen.getByRole('dialog', { name: '扫码导入 sing-box' });
    expect(within(dialog).getByText(/当前使用明文 HTTP 地址/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/本机回环或通配地址/)).toBeNull();
  });

  test('shows no warning or HTTP notice for HTTPS URL', async () => {
    window.location.hash = '#/dashboard';
    store.currentTab = 'dashboard';
    mockStudioApi([
      {
        id: 'prof_tls',
        name: '公网 HTTPS',
        description: '',
        templateId: 'tpl_1',
        sourceIds: ['src_1'],
        token: 'tok_tls',
        publicUrl: 'https://canto.example.com/sub/tok_tls',
      },
    ]);

    render(App);

    await screen.findByText('公网 HTTPS');
    await fireEvent.click(screen.getByRole('button', { name: '二维码' }));
    const dialog = screen.getByRole('dialog', { name: '扫码导入 sing-box' });
    expect(within(dialog).queryByText(/本机回环或通配地址/)).toBeNull();
    expect(within(dialog).queryByText(/当前使用明文 HTTP 地址/)).toBeNull();
  });
});
