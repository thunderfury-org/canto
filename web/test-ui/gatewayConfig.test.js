import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import App from '../src/App.svelte';
import { store } from '../src/data/store.svelte.js';
import { gatewayStore } from '../src/data/gatewayStore.svelte.js';
import { AUTH_CHECKING } from '../src/data/studioAuth.js';

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeGatewayStatus(overrides = {}) {
  return {
    lifecycle: 'uninitialized',
    gatewayPid: 1200,
    startedAt: '2026-12-29T00:00:00Z',
    networkCaptureActive: false,
    source: {
      locator: '',
      kind: 'file',
      startupSource: 'file',
      refreshIntervalSecs: 86400,
      inFlight: false,
      consecutiveFailures: 0,
      scheduleMode: 'disabled',
    },
    cnIp: {
      enabled: true,
      cidrCount: 0,
      configuredSources: [],
      refreshIntervalSecs: 604800,
      inFlight: false,
      consecutiveFailures: 0,
      scheduleMode: 'disabled',
    },
    singBox: {
      binaryPath: '/opt/canto/bin/sing-box',
      managed: true,
      installedVersion: undefined,
      versionSpec: '1.14',
      assetTarget: 'linux-amd64-musl',
      keepBackup: false,
      hasBackup: false,
      inFlight: false,
    },
    diagnostics: {
      nftAvailable: true,
      ipAvailable: true,
      fw4SynFloodWarning: {
        message: 'fw4 syn_flood 启用，可能拦截 tproxy 回包',
        fixCommand: 'fw4 reload',
      },
      brNetfilterWarning: {
        message: 'br-lan 启用了 bridge-nf-call-iptables',
        fixCommand: 'sysctl -w net.bridge.bridge-nf-call-iptables=0',
      },
      lanIpv4Cidrs: ['192.168.10.0/24'],
      lanIpv6Cidrs: ['fe80::/10'],
      dnsBypassGids: [453],
      fakeipIpv4: [],
      clashApiProtected: false,
      webPortProtected: false,
      captureIntent: {
        enabled: false,
        lan: true,
        local: true,
        docker: false,
        tcp: true,
        udp: false,
        ports: 'common',
        bypassCn: true,
      },
    },
    ...overrides,
  };
}

class FakeEventSource {
  constructor() {
    this.readyState = 1;
  }
  close() {}
}

beforeEach(() => {
  vi.stubGlobal('EventSource', FakeEventSource);
  window.location.hash = '';
  gatewayStore.reset();
  gatewayStore.capabilities = {
    studioEnabled: true,
    gatewayEnabled: false,
    setupRequired: false,
    passwordEnvLocked: false,
    wanAccess: false,
  };
  store.authPhase = AUTH_CHECKING;
  store.isAuthenticated = false;
  store.authStatusMessage = '';
  store.currentTab = 'dashboard';
  store.sources = [];
  store.templates = [];
  store.profiles = [];
  store.toasts = [];
  store.resolveConfirm(false);
});

afterEach(() => {
  cleanup();
  gatewayStore.reset();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('Initial administrator password setup', () => {
  test('renders setup screen when gatewayEnabled && setupRequired, validates locally, and auto-enters console on success', async () => {
    let setupDone = false;
    const setupBodies = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: !setupDone,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          if (setupDone) return jsonResponse({ authenticated: true, message: 'ok' });
          return jsonResponse(
            { authenticated: false, message: 'Admin token is not configured on server' },
            401,
          );
        }
        if (url === '/api/auth/setup') {
          const body = JSON.parse(init.body);
          setupBodies.push(body);
          setupDone = true;
          return jsonResponse({
            authenticated: true,
            message: 'Initial admin password configured',
          });
        }
        if (url === '/api/status') {
          return jsonResponse({
            status: 'ok',
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
            bootstrap: { workDir: '/etc/canto/run', listen: '0.0.0.0:5800' },
          });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(makeGatewayStatus());
        }
        if (url === '/api/gateway/config') {
          return jsonResponse({ initialized: false, config: {} });
        }
        return jsonResponse({}, 404);
      }),
    );

    render(App);
    expect(await screen.findByRole('heading', { name: '初始化管理员密码' })).toBeInTheDocument();
    expect(screen.queryByText('网关还没有设置密码')).not.toBeInTheDocument();

    const newPwd = screen.getByLabelText('新密码');
    const confirmPwd = screen.getByLabelText('确认密码');
    const submitBtn = screen.getByRole('button', { name: /设置密码并进入/ });

    // Short password blocked locally
    await fireEvent.input(newPwd, { target: { value: '1234567' } });
    await fireEvent.input(confirmPwd, { target: { value: '1234567' } });
    await fireEvent.click(submitBtn);
    expect(await screen.findByText('密码长度至少为 8 位')).toBeInTheDocument();
    expect(setupBodies).toHaveLength(0);

    // Mismatch blocked locally
    await fireEvent.input(newPwd, { target: { value: 'strongpass1' } });
    await fireEvent.input(confirmPwd, { target: { value: 'strongpass2' } });
    await fireEvent.click(submitBtn);
    expect(await screen.findByText('两次输入的密码不一致')).toBeInTheDocument();
    expect(setupBodies).toHaveLength(0);

    // Valid password submits and auto-enters gateway console
    await fireEvent.input(confirmPwd, { target: { value: 'strongpass1' } });
    await fireEvent.click(submitBtn);

    await waitFor(() => {
      expect(setupBodies).toEqual([{ password: 'strongpass1' }]);
    });
    expect(await screen.findByRole('heading', { name: '网关控制台' })).toBeInTheDocument();
  });

  test('shows private-network guidance on 403 and validation error on 400', async () => {
    let nextStatus = 403;
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url) => {
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: true,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse(
            { authenticated: false, message: 'Admin token is not configured on server' },
            401,
          );
        }
        if (url === '/api/auth/setup') {
          return jsonResponse(
            nextStatus === 403
              ? { error: 'Initial password setup is restricted to private network clients' }
              : { error: 'Admin password must be at least 8 characters' },
            nextStatus,
          );
        }
        return jsonResponse({}, 404);
      }),
    );

    render(App);
    expect(await screen.findByRole('heading', { name: '初始化管理员密码' })).toBeInTheDocument();
    await fireEvent.input(screen.getByLabelText('新密码'), { target: { value: 'strongpass1' } });
    await fireEvent.input(screen.getByLabelText('确认密码'), { target: { value: 'strongpass1' } });
    await fireEvent.click(screen.getByRole('button', { name: /设置密码并进入/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/当前访问来源不在私网范围内/);

    nextStatus = 400;
    await fireEvent.click(await screen.findByRole('button', { name: /设置密码并进入/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent(/at least 8 characters/);
  });

  test('Pure Studio mode never renders initial setup screen', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url) => {
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: true,
            gatewayEnabled: false,
            setupRequired: true,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse(
            { authenticated: false, message: 'Admin token is not configured on server' },
            401,
          );
        }
        return jsonResponse({}, 404);
      }),
    );

    render(App);
    expect(await screen.findByLabelText('密码')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '初始化管理员密码' })).not.toBeInTheDocument();
  });
});

function makeApiConfig(overrides = {}) {
  return {
    enabled: false,
    clashApiUiUrl: '',
    singbox: {
      binary: '/opt/canto/bin/sing-box',
      source: '',
      configPath: '/etc/canto/run/config.json',
      refreshIntervalSecs: 86400,
      hostsEnabled: true,
      hostsPaths: ['/etc/hosts'],
      clashApiListen: '',
      update: {
        version: '1.14',
        autoDownload: false,
        keepBackup: false,
        target: '',
        downloadMirrors: [],
        apiBaseUrl: '',
      },
      ...(overrides.singbox || {}),
    },
    network: {
      enabled: true,
      bypassCn: true,
      tproxyPort: 7893,
      dnsPort: 1053,
      mixedPort: 7890,
      fwmark: 0x67891,
      routingMark: 0x67890,
      lanCidrs: [],
      lanIpv6Cidrs: [],
      dockerCidrs: [],
      bypassMarks: [],
      dnsBypassGids: [],
      cnIpUrls: [],
      cnIpRefreshIntervalSecs: 604800,
      rulePriority: 1000,
      lan: true,
      local: true,
      docker: false,
      tcp: true,
      udp: false,
      ports: 'common',
      ...(overrides.network || {}),
    },
    ...overrides,
  };
}

describe('Five-step gateway initialization wizard', () => {
  test('walks through all 5 steps in hybrid mode, keeps wizard alive across standby save, retries failed start, and enters overview on success', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(window, 'isSecureContext', { value: true, configurable: true });
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });

    let lifecycle = 'uninitialized';
    let installedVersion = undefined;
    let savedConfig = makeApiConfig();
    let initialized = false;
    let startAttempts = 0;
    const calls = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        calls.push(`${method} ${url}`);
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: true,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse({ authenticated: true, message: 'ok' });
        }
        if (url === '/api/status') {
          return jsonResponse({
            status: 'ok',
            studioEnabled: true,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
            bootstrap: { workDir: '/etc/canto/run', listen: '0.0.0.0:5800' },
          });
        }
        if (url === '/api/sources' || url === '/api/templates') return jsonResponse([]);
        if (url === '/api/profiles') {
          return jsonResponse([
            {
              id: 'prof_1',
              name: '家庭网关订阅',
              token: 'tok_home',
              publicUrl: 'https://studio.example.com/sub/tok_home',
            },
          ]);
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(
            makeGatewayStatus({
              lifecycle,
              networkCaptureActive: lifecycle === 'running',
              singBoxPid: lifecycle === 'running' ? 4321 : undefined,
              singBox: {
                ...makeGatewayStatus().singBox,
                installedVersion,
              },
            }),
          );
        }
        if (url === '/api/gateway/config' && method === 'GET') {
          return jsonResponse({ initialized, config: savedConfig });
        }
        if (url === '/api/gateway/config' && method === 'PUT') {
          savedConfig = JSON.parse(init.body);
          initialized = true;
          lifecycle = 'stopped';
          return jsonResponse({
            updatedNft: false,
            restartedSingBox: false,
            rolledBack: false,
            warnings: [],
            config: savedConfig,
            message: 'Gateway configuration saved (stopped)',
            lifecycle,
          });
        }
        if (url === '/api/gateway/singbox/install') {
          const body = JSON.parse(init.body);
          expect(body.downloadMirrors).toEqual(['https://mirror.example.com']);
          installedVersion = '1.14.9';
          return jsonResponse({
            lifecycle,
            message: 'sing-box binary installed (1.14.9)',
            networkCaptureActive: false,
            restartedSingBox: false,
          });
        }
        if (url === '/api/gateway/config/test-source') {
          return jsonResponse({
            ok: true,
            message: 'Source validated',
            fakeipIpv4: ['198.18.0.0/16'],
            clashApiPort: 9090,
            hasSniffRule: true,
            warnings: [{ message: 'sniff rule warning', fixCommand: 'echo ok' }],
          });
        }
        if (url === '/api/gateway/config/preview-nft') {
          const body = JSON.parse(init.body);
          expect(body.fakeipIpv4).toEqual(['198.18.0.0/16']);
          expect(body.clashApiPort).toBe(9090);
          return jsonResponse({
            ruleset: 'table inet canto {\n  chain input_protect {}\n}',
            warnings: [],
          });
        }
        if (url === '/api/gateway/start') {
          startAttempts += 1;
          if (startAttempts === 1) {
            lifecycle = 'error';
            return jsonResponse({ error: 'sing-box exited during health window' }, 500);
          }
          lifecycle = 'running';
          return jsonResponse({
            lifecycle,
            message: 'Gateway started',
            singBoxPid: 4321,
            networkCaptureActive: true,
            restartedSingBox: true,
          });
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway';
    store.currentTab = 'gateway';
    gatewayStore.section = 'overview';
    render(App);

    // Step 1: auto-presented on uninitialized, copy fix command
    expect(await screen.findByRole('heading', { name: '网关初始化向导' })).toBeInTheDocument();
    expect(await screen.findByText(/不自动篡改宿主机/)).toBeInTheDocument();
    const copyButtons = await screen.findAllByRole('button', { name: /复制修复命令/ });
    await fireEvent.click(copyButtons[0]);
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('fw4 reload'));

    // Step 2: standby install passes mirrors inline without prematurely writing gateway.json
    await fireEvent.click(screen.getByRole('button', { name: '下一步' }));
    expect(
      await screen.findByRole('heading', { name: /Step 2 · 准备 sing-box 二进制/ }),
    ).toBeInTheDocument();
    await fireEvent.input(screen.getByLabelText(/下载镜像前缀/), {
      target: { value: 'https://mirror.example.com' },
    });
    await fireEvent.click(screen.getByRole('button', { name: /下载并安装 sing-box/ }));
    expect(await screen.findByText('1.14.9')).toBeInTheDocument();
    expect(calls).not.toContain('PUT /api/gateway/config');
    expect(calls).toContain('POST /api/gateway/singbox/install');
    expect(screen.getByRole('heading', { name: '网关初始化向导' })).toBeInTheDocument();

    // Step 3: hybrid mode profile quick-pick + test-source
    await fireEvent.click(screen.getByRole('button', { name: '下一步' }));
    expect(
      await screen.findByRole('heading', { name: /Step 3 · 配置源地址与预检/ }),
    ).toBeInTheDocument();
    const quickPick = await screen.findByLabelText('快捷引用本机订阅');
    await waitFor(() => {
      expect(within(quickPick).getByRole('option', { name: '家庭网关订阅' })).toBeInTheDocument();
    });
    await fireEvent.change(quickPick, { target: { value: 'prof_1' } });
    expect(screen.getByLabelText(/源地址/)).toHaveValue('https://studio.example.com/sub/tok_home');
    await fireEvent.click(screen.getByRole('button', { name: /测试拉取并校验/ }));
    expect(await screen.findByText('Source validated')).toBeInTheDocument();
    expect(screen.getByText('sniff rule warning')).toBeInTheDocument();

    // Step 4: capture intent + read-only nft preview
    await fireEvent.click(screen.getByRole('button', { name: '下一步' }));
    expect(
      await screen.findByRole('heading', { name: /Step 4 · 配置劫持意图与网络参数/ }),
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: /预览 nftables 规则/ }));
    expect(await screen.findByText(/chain input_protect/)).toBeInTheDocument();

    // Step 5: first start fails and stays in wizard; retry succeeds and enters overview
    await fireEvent.click(screen.getByRole('button', { name: '下一步' }));
    expect(
      await screen.findByRole('heading', { name: /Step 5 · 确认并启动网关/ }),
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: /保存配置并启动网关/ }));
    expect(await screen.findByText(/sing-box exited during health window/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: '网关初始化向导' })).toBeInTheDocument();

    await fireEvent.click(await screen.findByRole('button', { name: '重试启动' }));
    expect(await screen.findByRole('heading', { name: '网关运行态' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '网关初始化向导' })).not.toBeInTheDocument();
  });
});

describe('GatewayConfigView layered editor, security, and bootstrap info', () => {
  test('supports tiered sections, leave guard, confirm modal on running changes, Tier-2 rollback display, and password change', async () => {
    let savedConfig = makeApiConfig({
      enabled: true,
      singbox: { source: 'https://studio.example.com/sub/tok_a' },
    });
    let nextPutRollback = false;
    const passwordPayloads = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse({ authenticated: true, message: 'ok' });
        }
        if (url === '/api/status') {
          return jsonResponse({
            status: 'ok',
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
            bootstrap: { workDir: '/etc/canto/run', listen: '0.0.0.0:5800' },
          });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(
            makeGatewayStatus({
              lifecycle: 'running',
              networkCaptureActive: true,
              singBoxPid: 999,
            }),
          );
        }
        if (url === '/api/gateway/config' && method === 'GET') {
          return jsonResponse({ initialized: true, config: savedConfig });
        }
        if (url === '/api/gateway/config' && method === 'PUT') {
          if (nextPutRollback) {
            return jsonResponse(
              {
                updatedNft: false,
                restartedSingBox: false,
                rolledBack: true,
                warnings: [],
                config: savedConfig,
                message: 'rolled back',
                lifecycle: 'running',
                error: 'config apply failed and rolled back to previous config',
              },
              500,
            );
          }
          savedConfig = JSON.parse(init.body);
          return jsonResponse({
            updatedNft: true,
            restartedSingBox: false,
            rolledBack: false,
            warnings: [{ message: 'br_netfilter warning', fixCommand: 'sysctl -p' }],
            config: savedConfig,
            message: 'Network rules updated',
            lifecycle: 'running',
          });
        }
        if (url === '/api/auth/password') {
          passwordPayloads.push(JSON.parse(init.body));
          return jsonResponse({ authenticated: true, message: 'Admin password updated' });
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway/config';
    store.currentTab = 'gateway';
    gatewayStore.section = 'config';
    render(App);

    // Common expanded, Advanced collapsed by default
    expect(await screen.findByLabelText(/源地址/)).toBeInTheDocument();
    expect(screen.queryByLabelText('mixed_port')).not.toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: /高级配置/ }));
    expect(await screen.findByLabelText('mixed_port')).toBeInTheDocument();

    // Dirty state triggers leave guard on route navigation
    await fireEvent.click(screen.getByLabelText('UDP'));
    expect(await screen.findByText('有未保存修改')).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: '主导航' });
    await fireEvent.click(within(nav).getByRole('link', { name: '概览' }));
    expect(await screen.findByText('还有未保存的网关配置')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '取消' }));

    // Saving running network change requires confirm modal
    await fireEvent.click(screen.getByRole('button', { name: /保存并应用/ }));
    const netHeading = await screen.findByRole('heading', { name: '确认更新网络规则' });
    const netDialog = netHeading.closest('dialog') || document.body;
    await fireEvent.click(within(netDialog).getByRole('button', { name: '保存并应用' }));
    expect(await screen.findByText('br_netfilter warning')).toBeInTheDocument();

    // Tier-2 rollback surfaces prominent alert while keeping user draft
    nextPutRollback = true;
    await fireEvent.input(screen.getByLabelText(/源地址/), {
      target: { value: 'https://studio.example.com/sub/bad' },
    });
    await fireEvent.click(await screen.findByRole('button', { name: /保存并应用/ }));
    const rtHeading = await screen.findByRole('heading', {
      name: /确认保存并应用（将重启 sing-box）/,
    });
    const rtDialog = rtHeading.closest('dialog') || document.body;
    await fireEvent.click(within(rtDialog).getByRole('button', { name: '保存并应用' }));
    expect(await screen.findByText('已自动回滚至变更前配置')).toBeInTheDocument();
    expect(screen.getByLabelText(/源地址/)).toHaveValue('https://studio.example.com/sub/bad');

    // Online password change + read-only bootstrap info
    expect(screen.getByText('/etc/canto/run')).toBeInTheDocument();
    expect(screen.getByText('0.0.0.0:5800')).toBeInTheDocument();
    expect(screen.getAllByText(/canto\.toml/).length).toBeGreaterThan(0);
    await fireEvent.input(screen.getByLabelText('当前密码'), { target: { value: 'oldpass123' } });
    await fireEvent.input(screen.getByLabelText('新密码'), { target: { value: 'newpass123' } });
    await fireEvent.input(screen.getByLabelText('确认新密码'), { target: { value: 'newpass123' } });
    await fireEvent.click(screen.getByRole('button', { name: '更新管理员密码' }));
    await waitFor(() => {
      expect(passwordPayloads).toEqual([
        { currentPassword: 'oldpass123', newPassword: 'newpass123' },
      ]);
    });
  });

  test('disables password form when passwordEnvLocked is true and shows standby save label', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url) => {
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: true,
            wanAccess: true,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse({ authenticated: true, message: 'ok' });
        }
        if (url === '/api/status') {
          return jsonResponse({
            status: 'ok',
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: true,
            wanAccess: true,
            bootstrap: { workDir: '/data', listen: '127.0.0.1:5800' },
          });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(makeGatewayStatus({ lifecycle: 'stopped' }));
        }
        if (url === '/api/gateway/config') {
          return jsonResponse({ initialized: true, config: makeApiConfig() });
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway/config';
    store.currentTab = 'gateway';
    gatewayStore.section = 'config';
    render(App);

    expect(await screen.findByRole('button', { name: /保存配置/ })).toBeInTheDocument();
    expect(screen.getByText(/CANTO_ADMIN_TOKEN/)).toBeInTheDocument();
    expect(screen.getByLabelText('当前密码')).toBeDisabled();
    expect(screen.getByLabelText('新密码')).toBeDisabled();
    expect(screen.getByLabelText('确认新密码')).toBeDisabled();
    expect(screen.getByRole('button', { name: '更新管理员密码' })).toBeDisabled();
    expect(screen.getByText(/true（允许公网访问）/)).toBeInTheDocument();
  });

  test('renders editable recovery form when gateway.json loadError is returned', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url) => {
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse({ authenticated: true, message: 'ok' });
        }
        if (url === '/api/status') {
          return jsonResponse({
            status: 'ok',
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
            bootstrap: { workDir: '/data', listen: '127.0.0.1:5800' },
          });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(
            makeGatewayStatus({ lifecycle: 'error', lastError: 'corrupt gateway.json' }),
          );
        }
        if (url === '/api/gateway/config') {
          return jsonResponse({
            initialized: false,
            config: makeApiConfig(),
            loadError: 'Failed to parse gateway config: expected value',
          });
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway/config';
    store.currentTab = 'gateway';
    gatewayStore.section = 'config';
    render(App);

    expect(
      await screen.findByText(/当前 gateway\.json 损坏或无法解析（已加载默认恢复表单）/),
    ).toBeInTheDocument();
    expect(screen.getByLabelText(/源地址/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /保存配置/ })).not.toBeDisabled();
  });

  test('exposes startupDelaySecs under advanced config, validates 0-3600, saves as Tier-0 without confirm modal, and omits it from wizard', async () => {
    let savedConfig = makeApiConfig({
      enabled: true,
      startupDelaySecs: 10,
      singbox: { source: 'https://studio.example.com/sub/tok_a' },
    });
    const putBodies = [];

    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse({ authenticated: true, message: 'ok' });
        }
        if (url === '/api/status') {
          return jsonResponse({
            status: 'ok',
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
            bootstrap: { workDir: '/data', listen: '127.0.0.1:5800' },
          });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(
            makeGatewayStatus({
              lifecycle: 'running',
              networkCaptureActive: true,
              singBoxPid: 999,
            }),
          );
        }
        if (url === '/api/gateway/config' && method === 'GET') {
          return jsonResponse({ initialized: true, config: savedConfig });
        }
        if (url === '/api/gateway/config' && method === 'PUT') {
          const parsed = JSON.parse(init.body);
          putBodies.push(parsed);
          savedConfig = parsed;
          return jsonResponse({
            updatedNft: false,
            restartedSingBox: false,
            rolledBack: false,
            warnings: [],
            config: savedConfig,
            message: 'Metadata updated',
            lifecycle: 'running',
          });
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway/config';
    store.currentTab = 'gateway';
    gatewayStore.section = 'config';
    render(App);

    // Collapsed by default inside 高级配置
    expect(await screen.findByLabelText(/源地址/)).toBeInTheDocument();
    expect(screen.queryByLabelText(/冷启动延迟（秒）/)).not.toBeInTheDocument();

    // Expand advanced panel and verify validation + discard + Tier-0 save without confirm modal
    await fireEvent.click(screen.getByRole('button', { name: /高级配置/ }));
    const delayInput = await screen.findByLabelText(/冷启动延迟（秒）/);
    expect(delayInput).toHaveValue(10);

    await fireEvent.input(delayInput, { target: { value: '3601' } });
    expect(await screen.findByText('有未保存修改')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: /保存并应用/ }));
    expect((await screen.findAllByText(/0–3600 之间的整数/)).length).toBeGreaterThanOrEqual(1);
    expect(delayInput).toHaveFocus();
    expect(putBodies).toHaveLength(0);

    // Discard restores saved value (10)
    await fireEvent.click(screen.getByRole('button', { name: /放弃修改/ }));
    await fireEvent.click(await screen.findByRole('button', { name: '确认放弃' }));
    await waitFor(() => expect(delayInput).toHaveValue(10));

    // Valid Tier-0 edit saves directly without opening a confirm modal
    await fireEvent.input(delayInput, { target: { value: '45' } });
    await fireEvent.click(screen.getByRole('button', { name: /保存并应用/ }));
    await waitFor(() => expect(putBodies).toHaveLength(1));
    expect(putBodies[0].startupDelaySecs).toBe(45);
    expect(screen.queryByRole('heading', { name: /确认更新网络规则/ })).not.toBeInTheDocument();
    expect(
      screen.queryByRole('heading', { name: /确认保存并应用（将重启 sing-box）/ }),
    ).not.toBeInTheDocument();

    // Confirm Init Wizard does not contain 冷启动延迟（秒）
    cleanup();
    gatewayStore.reset();
    gatewayStore.wizardActive = true;
    gatewayStore.gatewayStatus = makeGatewayStatus({ lifecycle: 'uninitialized' });
    gatewayStore.gatewayConfigDraft = makeApiConfig();
    window.location.hash = '#/gateway';
    store.currentTab = 'gateway';
    gatewayStore.section = 'overview';
    render(App);
    expect(await screen.findByRole('heading', { name: '网关初始化向导' })).toBeInTheDocument();
    expect(screen.queryByLabelText(/冷启动延迟（秒）/)).not.toBeInTheDocument();
  });

  test('edits IPv6 policy, reveals cnIpv6Urls conditionally, passes fakeipIpv6 to preview-nft, and edits dockerIpv6Cidrs', async () => {
    const previewBodies = [];
    let savedConfig = {
      enabled: true,
      startupDelaySecs: 0,
      singbox: {
        binary: '/usr/bin/sing-box',
        source: '/etc/canto/source.json',
        configPath: './run/config.json',
        refreshIntervalSecs: 86400,
        hostsEnabled: true,
        hostsPaths: ['/etc/hosts'],
        update: { version: '1.14', autoDownload: false, keepBackup: false, downloadMirrors: [] },
      },
      network: {
        enabled: true,
        ipv6: 'passthrough',
        bypassCn: true,
        tproxyPort: 7893,
        dnsPort: 1053,
        mixedPort: 7890,
        fwmark: 0x67891,
        routingMark: 0x67890,
        lanCidrs: [],
        lanIpv6Cidrs: [],
        dockerCidrs: [],
        dockerIpv6Cidrs: [],
        bypassMarks: [],
        dnsBypassGids: [],
        cnIpUrls: [],
        cnIpv6Urls: [],
        cnIpRefreshIntervalSecs: 604800,
        rulePriority: 1000,
        lan: true,
        local: true,
        docker: false,
        tcp: true,
        udp: false,
        ports: 'common',
      },
    };
    const putBodies = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: false,
            gatewayEnabled: true,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
          });
        }
        if (url === '/api/auth/verify') {
          return jsonResponse({ authenticated: true, message: 'ok' });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(
            makeGatewayStatus({
              lifecycle: 'running',
              networkCaptureActive: true,
              singBoxPid: 999,
            }),
          );
        }
        if (url === '/api/gateway/config' && method === 'GET') {
          return jsonResponse({ initialized: true, config: savedConfig });
        }
        if (url === '/api/gateway/config/test-source' && method === 'POST') {
          return jsonResponse({
            ok: true,
            message: 'ok',
            fakeipIpv4: ['198.18.0.0/16'],
            fakeipIpv6: ['fc00::/18'],
            hasSniffRule: true,
            warnings: [],
          });
        }
        if (url === '/api/gateway/config/preview-nft' && method === 'POST') {
          previewBodies.push(JSON.parse(init.body));
          return jsonResponse({
            ruleset: 'table inet canto { set fakeip_ipv6 {} }',
            warnings: [
              {
                message: 'net.ipv6.conf.all.forwarding is 0',
                fixCommand: 'sysctl -w net.ipv6.conf.all.forwarding=1',
              },
            ],
          });
        }
        if (url === '/api/gateway/config' && method === 'PUT') {
          const parsed = JSON.parse(init.body);
          putBodies.push(parsed);
          savedConfig = parsed;
          return jsonResponse({
            updatedNft: true,
            restartedSingBox: false,
            rolledBack: false,
            warnings: [],
            config: savedConfig,
            message: 'Network rules updated',
            lifecycle: 'running',
          });
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway/config';
    store.currentTab = 'gateway';
    gatewayStore.section = 'config';
    render(App);

    const ipv6Select = await screen.findByLabelText('IPv6 策略');
    expect(ipv6Select).toHaveValue('passthrough');
    // Under passthrough, cnIpv6Urls textarea is hidden
    expect(screen.queryByLabelText(/大陆 IPv6 列表 URL/)).not.toBeInTheDocument();

    // Test source returns fakeipIpv6 badge
    await fireEvent.click(screen.getByRole('button', { name: /测试拉取并校验/ }));
    expect(await screen.findByText(/FakeIPv6: fc00::\/18/)).toBeInTheDocument();

    // Switching IPv6 policy to tproxy reveals cnIpv6Urls
    await fireEvent.change(ipv6Select, { target: { value: 'tproxy' } });
    const v6Urls = await screen.findByLabelText(/大陆 IPv6 列表 URL/);
    await fireEvent.input(v6Urls, { target: { value: 'https://mirror.example/cn_ipv6.txt' } });

    // Expand advanced panel and edit docker_ipv6_cidrs
    await fireEvent.click(screen.getByRole('button', { name: /高级配置/ }));
    const dockerV6 = await screen.findByLabelText(/docker_ipv6_cidrs/);
    await fireEvent.input(dockerV6, { target: { value: 'fd00:d0c::/64' } });

    // Preview nft sends ipv6, cnIpv6Urls, dockerIpv6Cidrs, and fakeipIpv6 and shows IPv6 warning
    await fireEvent.click(screen.getByRole('button', { name: /预览 nftables 规则/ }));
    await waitFor(() => expect(previewBodies).toHaveLength(1));
    expect(previewBodies[0].network.ipv6).toBe('tproxy');
    expect(previewBodies[0].network.cnIpv6Urls).toEqual(['https://mirror.example/cn_ipv6.txt']);
    expect(previewBodies[0].network.dockerIpv6Cidrs).toEqual(['fd00:d0c::/64']);
    expect(previewBodies[0].fakeipIpv6).toEqual(['fc00::/18']);
    expect(await screen.findByText(/net\.ipv6\.conf\.all\.forwarding is 0/)).toBeInTheDocument();

    // Save opens Tier-1 confirm modal (does not restart sing-box)
    await fireEvent.click(screen.getByRole('button', { name: /保存并应用/ }));
    expect(await screen.findByRole('heading', { name: /确认更新网络规则/ })).toBeInTheDocument();
    const confirmButtons = screen.getAllByRole('button', { name: '保存并应用' });
    await fireEvent.click(confirmButtons[confirmButtons.length - 1]);
    await waitFor(() => expect(putBodies).toHaveLength(1));
    expect(putBodies[0].network.ipv6).toBe('tproxy');
    expect(putBodies[0].network.cnIpv6Urls).toEqual(['https://mirror.example/cn_ipv6.txt']);
    expect(putBodies[0].network.dockerIpv6Cidrs).toEqual(['fd00:d0c::/64']);
  });
});
