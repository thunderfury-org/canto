import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import App from '../src/App.svelte';
import GatewayDiagnosticsPanel from '../src/components/GatewayDiagnosticsPanel.svelte';
import GatewayLogsView from '../src/views/GatewayLogsView.svelte';
import ToastContainer from '../src/components/ToastContainer.svelte';
import { store } from '../src/data/store.svelte.js';
import { gatewayStore } from '../src/data/gatewayStore.svelte.js';
import { AUTH_CHECKING, AUTH_ENTERED } from '../src/data/studioAuth.js';

function jsonResponse(body, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

function makeGatewayStatus(overrides = {}) {
  return {
    lifecycle: 'running',
    gatewayPid: 1200,
    startedAt: '2026-12-29T00:00:00Z',
    singBoxPid: 1234,
    networkCaptureActive: true,
    clashApiUiUrl: 'http://192.168.1.1:9090/ui',
    source: {
      locator: 'https://studio.example.com/sub/abc',
      kind: 'url',
      startupSource: 'live',
      refreshIntervalSecs: 1800,
      inFlight: false,
      lastAttemptAt: '2026-12-29T00:30:00Z',
      lastTrigger: 'periodic',
      lastSuccessAt: '2026-12-29T00:30:00Z',
      lastAppliedAt: '2026-12-29T00:30:00Z',
      lastOutcome: 'applied',
      lastReason: 'updated',
      consecutiveFailures: 0,
      scheduleMode: 'periodic',
      nextRefreshAt: '2026-12-29T01:00:00Z',
    },
    cnIp: {
      enabled: true,
      cidrCount: 5120,
      configuredSources: ['https://example.com/cn.txt'],
      activeSourceUrl: 'https://example.com/cn.txt',
      refreshIntervalSecs: 86400,
      inFlight: false,
      lastAttemptAt: '2026-12-29T00:10:00Z',
      lastTrigger: 'manual',
      lastSuccessAt: '2026-12-29T00:10:00Z',
      lastAppliedAt: '2026-12-29T00:10:00Z',
      lastOutcome: 'unchanged',
      consecutiveFailures: 0,
      scheduleMode: 'periodic',
      nextRefreshAt: '2026-12-30T00:10:00Z',
    },
    singBox: {
      binaryPath: '/opt/canto/bin/sing-box',
      managed: true,
      installedVersion: '1.12.1',
      versionSpec: '1.12.*',
      assetTarget: 'linux-amd64',
      keepBackup: true,
      hasBackup: true,
      backupVersion: '1.12.0',
      inFlight: false,
      lastOperationAt: '2026-12-28T23:00:00Z',
      lastOperation: 'update',
      lastTargetVersion: '1.12.1',
      lastOutcome: 'applied',
      lastReason: 'switched',
    },
    diagnostics: {
      nftAvailable: true,
      ipAvailable: true,
      fw4SynFloodWarning: {
        message: 'fw4 syn_flood 启用，可能拦截 tproxy 回包',
        fixCommand:
          'echo "meta mark 0x00067891 accept" > /etc/nftables.d/90-canto.nft && fw4 reload',
      },
      brNetfilterWarning: {
        message: 'br-lan 启用了 bridge-nf-call-iptables',
        fixCommand: 'ip link set br-lan type bridge nf_call_iptables 0',
      },
      missingSniffWarning: {
        message: 'route.rules 缺少 action="sniff" 规则',
      },
      lanIpv4Cidrs: ['192.168.10.0/24'],
      lanIpv6Cidrs: ['fe80::/10', 'fc00::/7'],
      dnsBypassGids: [453],
      fakeipIpv4: ['198.18.0.0/15'],
      clashApiPort: 9090,
      clashApiProtected: true,
      webPortProtected: true,
      captureIntent: {
        enabled: true,
        lan: true,
        local: false,
        docker: true,
        tcp: true,
        udp: true,
        ports: 'common',
        bypassCn: true,
      },
    },
    ...overrides,
  };
}

class FakeEventSource {
  static instances = [];

  constructor(url, init) {
    this.url = url;
    this.init = init;
    this.readyState = 0;
    this.closed = false;
    this.onopen = null;
    this.onmessage = null;
    this.onerror = null;
    FakeEventSource.instances.push(this);
  }

  emitOpen() {
    this.readyState = 1;
    this.onopen?.({});
  }

  emitMessage(data) {
    this.onmessage?.({ data: typeof data === 'string' ? data : JSON.stringify(data) });
  }

  emitError(closed = false) {
    this.readyState = closed ? 2 : 0;
    this.onerror?.({});
  }

  close() {
    this.closed = true;
    this.readyState = 2;
  }
}

beforeEach(() => {
  FakeEventSource.instances = [];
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

describe('3-state adaptive navigation', () => {
  test('Pure Studio mode keeps original 4 studio tabs and loads studio endpoints', async () => {
    const requestedUrls = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url) => {
        requestedUrls.push(String(url));
        if (url === '/api/auth/capabilities') {
          return jsonResponse({
            studioEnabled: true,
            gatewayEnabled: false,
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
            gatewayEnabled: false,
            setupRequired: false,
            passwordEnvLocked: false,
            wanAccess: false,
            bootstrap: { workDir: '/tmp/canto', listen: '127.0.0.1:5800' },
          });
        }
        if (url === '/api/sources' || url === '/api/templates' || url === '/api/profiles') {
          return jsonResponse([]);
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway/logs';
    store.currentTab = 'gateway';
    gatewayStore.section = 'logs';
    render(App);

    const nav = await screen.findByRole('navigation', { name: '主导航' });
    expect(within(nav).getByRole('link', { name: /仪表盘/ })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: /节点源/ })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: /配置模板/ })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: /订阅/ })).toBeInTheDocument();
    expect(within(nav).queryByRole('link', { name: /^网关$/ })).not.toBeInTheDocument();
    await waitFor(() => {
      expect(requestedUrls).toContain('/api/sources');
      expect(requestedUrls).toContain('/api/templates');
      expect(requestedUrls).toContain('/api/profiles');
    });
    expect(requestedUrls).not.toContain('/api/gateway/status');
    expect(store.currentTab).toBe('dashboard');
  });

  test('Pure Gateway mode shows gateway topbar and NEVER fetches Studio endpoints', async () => {
    const requestedUrls = [];
    const status = makeGatewayStatus();
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url) => {
        requestedUrls.push(String(url));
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
            bootstrap: { workDir: '/tmp/gw', listen: '0.0.0.0:5800' },
          });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(status);
        }
        if (url === '/api/gateway/config') {
          return jsonResponse({ initialized: true, config: {} });
        }
        return jsonResponse({ error: `unexpected ${url}` }, 404);
      }),
    );

    window.location.hash = '#/sources';
    store.currentTab = 'sources';
    render(App);

    const nav = await screen.findByRole('navigation', { name: '主导航' });
    expect(within(nav).getByRole('link', { name: '概览' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: '网关配置' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: '日志' })).toBeInTheDocument();
    expect(within(nav).queryByRole('link', { name: /仪表盘/ })).not.toBeInTheDocument();
    expect(within(nav).queryByRole('link', { name: /节点源/ })).not.toBeInTheDocument();
    expect(within(nav).queryByRole('link', { name: /配置模板/ })).not.toBeInTheDocument();
    expect(within(nav).queryByRole('link', { name: /订阅/ })).not.toBeInTheDocument();

    // No duplicate sub-bar in Pure Gateway mode
    expect(screen.queryByRole('navigation', { name: '网关控制台子导航' })).not.toBeInTheDocument();

    await waitFor(() => {
      expect(requestedUrls).toContain('/api/gateway/status');
    });
    expect(requestedUrls).not.toContain('/api/sources');
    expect(requestedUrls).not.toContain('/api/templates');
    expect(requestedUrls).not.toContain('/api/profiles');
    expect(store.currentTab).toBe('gateway');
    expect(window.location.hash).toBe('#/gateway');

    // Real GatewayConfigView renders cleanly
    await fireEvent.click(within(nav).getByRole('link', { name: '网关配置' }));
    expect(await screen.findByRole('heading', { name: '常用配置' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /保存并应用/ })).toBeInTheDocument();
    expect(window.location.hash).toBe('#/gateway/config');
  });

  test('Hybrid mode renders 5 topbar tabs and a horizontal sub-bar inside gateway', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url) => {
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
            bootstrap: { workDir: '/tmp/hybrid', listen: '0.0.0.0:5800' },
          });
        }
        if (url === '/api/gateway/status') {
          return jsonResponse(makeGatewayStatus());
        }
        if (url === '/api/sources' || url === '/api/templates' || url === '/api/profiles') {
          return jsonResponse([]);
        }
        return jsonResponse({}, 404);
      }),
    );

    window.location.hash = '#/gateway';
    store.currentTab = 'gateway';
    gatewayStore.section = 'overview';
    render(App);

    const nav = await screen.findByRole('navigation', { name: '主导航' });
    expect(within(nav).getAllByRole('link')).toHaveLength(5);
    expect(within(nav).getByRole('link', { name: '网关' })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: /仪表盘/ })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: /节点源/ })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: /配置模板/ })).toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: /订阅/ })).toBeInTheDocument();

    const subNav = await screen.findByRole('navigation', { name: '网关控制台子导航' });
    expect(within(subNav).getByRole('link', { name: '概览' })).toBeInTheDocument();
    expect(within(subNav).getByRole('link', { name: '配置' })).toBeInTheDocument();
    expect(within(subNav).getByRole('link', { name: '日志' })).toBeInTheDocument();
  });
});

describe('GatewayOverviewView', () => {
  function mountOverview(fetchImpl) {
    store.authPhase = AUTH_CHECKING;
    store.isAuthenticated = false;
    store.currentTab = 'gateway';
    gatewayStore.section = 'overview';
    window.location.hash = '#/gateway';
    vi.stubGlobal(
      'fetch',
      vi.fn(async (url, init) => {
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
            bootstrap: { workDir: '/tmp/gw', listen: '0.0.0.0:5800' },
          });
        }
        return fetchImpl(url, init);
      }),
    );
    render(App);
  }

  test('renders running state, diagnostics warnings with copyable fix commands, conditional clash_api link, and 3 ops cards', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(window, 'isSecureContext', { value: true, configurable: true });
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });

    mountOverview(vi.fn(async () => jsonResponse(makeGatewayStatus())));

    expect(await screen.findByText('运行中')).toBeInTheDocument();
    expect(screen.getByText('1200')).toBeInTheDocument();
    expect(screen.getByText('1234')).toBeInTheDocument();
    expect(screen.getByText('https://studio.example.com/sub/abc')).toBeInTheDocument();
    expect(screen.getByText('5,120')).toBeInTheDocument();
    expect(screen.getByText('1.12.1')).toBeInTheDocument();
    expect(screen.getByText(/有备份（1.12.0）/)).toBeInTheDocument();
    expect(screen.getByText('198.18.0.0/15')).toBeInTheDocument();
    expect(screen.getByText('192.168.10.0/24')).toBeInTheDocument();
    expect(screen.getByText('453')).toBeInTheDocument();
    expect(screen.getByText('常用端口')).toBeInTheDocument();
    expect(screen.getByText('绕过大陆 IP')).toBeInTheDocument();

    const uiLink = screen.getByRole('link', { name: /打开外部面板/ });
    expect(uiLink).toHaveAttribute('href', 'http://192.168.1.1:9090/ui');

    const copyButtons = screen.getAllByRole('button', { name: /复制修复命令/ });
    expect(copyButtons).toHaveLength(2);
    await fireEvent.click(copyButtons[0]);
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(
        'echo "meta mark 0x00067891 accept" > /etc/nftables.d/90-canto.nft && fw4 reload',
      );
    });
  });

  test('renders uninitialized, stopped, and error lifecycle states accurately without clash_api link when unset', async () => {
    mountOverview(
      vi.fn(async (url) => {
        if (url === '/api/gateway/config') {
          return jsonResponse({ initialized: false, config: {} });
        }
        return jsonResponse(
          makeGatewayStatus({
            lifecycle: 'uninitialized',
            singBoxPid: undefined,
            networkCaptureActive: false,
            clashApiUiUrl: undefined,
          }),
        );
      }),
    );
    expect(await screen.findByText('待初始化')).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: '网关初始化向导' })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: /Step 1 · 环境预检/ })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /打开外部面板/ })).not.toBeInTheDocument();
    cleanup();
    gatewayStore.reset();

    mountOverview(
      vi.fn(async () =>
        jsonResponse(
          makeGatewayStatus({
            lifecycle: 'stopped',
            singBoxPid: undefined,
            networkCaptureActive: false,
          }),
        ),
      ),
    );
    expect(await screen.findByText('已停止')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /启动网关/ })).toBeInTheDocument();
    cleanup();
    gatewayStore.reset();

    mountOverview(
      vi.fn(async () =>
        jsonResponse(
          makeGatewayStatus({
            lifecycle: 'error',
            lastError: 'sing-box exited unexpectedly (code 1)',
            singBoxPid: undefined,
            networkCaptureActive: false,
          }),
        ),
      ),
    );
    expect(await screen.findByText('异常')).toBeInTheDocument();
    expect(screen.getByText(/sing-box exited unexpectedly/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重试启动/ })).toBeInTheDocument();
  });

  test('disables refresh and rollback in stopped state and routes binary install/update to standby endpoint', async () => {
    const calls = [];
    mountOverview(
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        calls.push(`${method} ${url}`);
        if (url === '/api/gateway/singbox/install') {
          return jsonResponse({
            lifecycle: 'stopped',
            message: 'installed in standby',
            networkCaptureActive: false,
            restartedSingBox: false,
            updatedNft: false,
          });
        }
        return jsonResponse(
          makeGatewayStatus({
            lifecycle: 'stopped',
            singBoxPid: undefined,
            networkCaptureActive: false,
          }),
        );
      }),
    );

    expect(await screen.findByText('已停止')).toBeInTheDocument();
    for (const btn of screen.getAllByRole('button', { name: '立即刷新' })) {
      expect(btn).toBeDisabled();
    }
    for (const btn of screen.getAllByRole('button', { name: '强制刷新' })) {
      expect(btn).toBeDisabled();
    }
    expect(screen.getByRole('button', { name: /回滚/ })).toBeDisabled();

    await fireEvent.click(screen.getByRole('button', { name: /待机安装\/更新/ }));
    expect(
      await screen.findByRole('heading', { name: '安装 sing-box 二进制' }),
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '确认安装' }));
    await waitFor(() => expect(calls).toContain('POST /api/gateway/singbox/install'));
    expect(calls).not.toContain('POST /api/gateway/singbox/update');
  });

  test('gates stop, restart, update, and rollback behind Confirm Modal and surfaces 409 Conflict', async () => {
    const calls = [];
    let nextStopStatus = 200;
    let nextSourceStatus = 200;

    mountOverview(
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        calls.push(`${method} ${url}`);
        if (url === '/api/gateway/status') return jsonResponse(makeGatewayStatus());
        if (url === '/api/gateway/stop') {
          if (nextStopStatus === 409) {
            return jsonResponse({ error: '另一个网关任务正在执行' }, 409);
          }
          return jsonResponse({
            lifecycle: 'stopped',
            message: 'gateway stopped',
            networkCaptureActive: false,
            restartedSingBox: false,
          });
        }
        if (url === '/api/gateway/restart') {
          return jsonResponse({
            lifecycle: 'running',
            message: 'sing-box restarted',
            singBoxPid: 2222,
            networkCaptureActive: true,
            restartedSingBox: true,
          });
        }
        if (url === '/api/gateway/refresh/source') {
          return jsonResponse(
            nextSourceStatus === 409
              ? { error: '源配置刷新已在执行中' }
              : { status: 'applied', message: 'refreshed', restartedSingBox: true, source: 'x' },
            nextSourceStatus,
          );
        }
        if (url === '/api/gateway/singbox/check') {
          return jsonResponse({
            binaryPath: '/opt/canto/bin/sing-box',
            managed: true,
            installedVersion: '1.12.1',
            versionSpec: '1.12.*',
            targetVersion: '1.12.2',
            assetTarget: 'linux-amd64',
            assetName: 'sing-box-1.12.2.tar.gz',
            upToDate: false,
          });
        }
        if (url === '/api/gateway/singbox/update') {
          return jsonResponse({
            status: 'applied',
            message: 'updated to 1.12.2',
            restartedSingBox: true,
          });
        }
        if (url === '/api/gateway/singbox/rollback') {
          return jsonResponse({
            status: 'rolled_back',
            message: 'rolled back to 1.12.0',
            restartedSingBox: true,
          });
        }
        return jsonResponse({}, 404);
      }),
    );

    expect(await screen.findByText('运行中')).toBeInTheDocument();

    // Cancel Stop modal does not hit API
    await fireEvent.click(screen.getByRole('button', { name: /停止网关/ }));
    expect(screen.getByRole('heading', { name: '停止网关' })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '取消' }));
    expect(calls).not.toContain('POST /api/gateway/stop');

    // Confirm Restart modal hits API
    await fireEvent.click(screen.getByRole('button', { name: /重启 sing-box/ }));
    expect(screen.getByRole('heading', { name: /重启 sing-box/ })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '确认重启' }));
    await waitFor(() => expect(calls).toContain('POST /api/gateway/restart'));

    // Read-only check update
    await fireEvent.click(screen.getByRole('button', { name: /检查新版本/ }));
    expect(await screen.findByText(/可更新至/)).toHaveTextContent('可更新至 1.12.2');

    // Update requires confirm modal
    await fireEvent.click(screen.getByRole('button', { name: /更新二进制/ }));
    expect(screen.getByRole('heading', { name: /更新 sing-box 二进制/ })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '确认更新' }));
    await waitFor(() => expect(calls).toContain('POST /api/gateway/singbox/update'));

    // Rollback requires confirm modal
    await fireEvent.click(screen.getByRole('button', { name: /回滚/ }));
    expect(screen.getByRole('heading', { name: /回滚 sing-box 二进制/ })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '确认回滚' }));
    await waitFor(() => expect(calls).toContain('POST /api/gateway/singbox/rollback'));

    // 409 Conflict surfaced clearly
    nextSourceStatus = 409;
    const refreshButtons = screen.getAllByRole('button', { name: '立即刷新' });
    await fireEvent.click(refreshButtons[0]);
    expect(await screen.findByText(/源配置刷新已在执行中/)).toBeInTheDocument();
  });

  test('treats HTTP 200 failed/rolled_back ops results as errors, disables CN IP refresh when disabled, and displays singBox lastReason', async () => {
    let updateOutcome = 'rolled_back';
    await mountOverview(
      vi.fn(async (url) => {
        if (url === '/api/gateway/status') {
          return jsonResponse(
            makeGatewayStatus({
              cnIp: {
                enabled: false,
                cidrCount: 0,
                configuredSources: [],
                activeSourceUrl: null,
                refreshIntervalSecs: 0,
                inFlight: false,
                lastOutcome: null,
                lastReason: 'network.bypass_cn is false',
                consecutiveFailures: 0,
                scheduleMode: 'disabled',
              },
              singBox: {
                binaryPath: '/opt/canto/bin/sing-box',
                managed: true,
                installedVersion: '1.14.1',
                versionSpec: '1.14',
                assetTarget: 'linux-amd64-musl',
                keepBackup: true,
                hasBackup: true,
                backupVersion: '1.14.0',
                inFlight: false,
                lastOperation: 'update',
                lastTargetVersion: '1.14.2',
                lastOutcome: 'rolled_back',
                lastReason: 'health window failed: exit code 1',
              },
            }),
          );
        }
        if (url === '/api/gateway/refresh/source') {
          return jsonResponse({
            status: 'failed',
            message: 'upstream 503',
            restartedSingBox: false,
            source: 'https://example.com/sub',
          });
        }
        if (url === '/api/gateway/singbox/update') {
          return jsonResponse({
            status: updateOutcome,
            message: 'new binary crashed, rolled back to 1.14.1',
            restartedSingBox: true,
          });
        }
        return jsonResponse({}, 404);
      }),
    );

    // Displays Chinese-translated CN IP reason and singBox lastReason
    expect(await screen.findByText(/未启用大陆 IP 绕过/)).toBeInTheDocument();
    expect(screen.getByText(/health window failed: exit code 1/)).toBeInTheDocument();

    // CN IP refresh buttons are disabled when !cnIp.enabled even in running state
    const refreshButtons = screen.getAllByRole('button', { name: '立即刷新' });
    const forceButtons = screen.getAllByRole('button', { name: '强制刷新' });
    expect(refreshButtons[1]).toBeDisabled();
    expect(forceButtons[1]).toBeDisabled();

    // HTTP 200 status="failed" sets actionError instead of false success
    await fireEvent.click(refreshButtons[0]);
    expect(await screen.findByText('upstream 503')).toBeInTheDocument();
    expect(gatewayStore.actionError).toBe('upstream 503');

    // HTTP 200 status="rolled_back" on singbox/update preserves targetVersionInput and records error
    const versionInput = screen.getByLabelText('目标 sing-box 版本');
    await fireEvent.input(versionInput, { target: { value: '1.14.2' } });
    await fireEvent.click(screen.getByRole('button', { name: /更新二进制/ }));
    await fireEvent.click(screen.getByRole('button', { name: '确认更新' }));
    expect(
      await screen.findByText(/new binary crashed, rolled back to 1\.14\.1/),
    ).toBeInTheDocument();
    expect(versionInput).toHaveValue('1.14.2');
    expect(gatewayStore.actionError).toContain('rolled back');
  });

  test('renders startup_delay banner, countdown, immediate start and stop confirmation', async () => {
    const calls = [];
    const nextAttemptAt = new Date(Date.now() + 25000).toISOString();
    mountOverview(
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        calls.push(`${method} ${url}`);
        if (url === '/api/gateway/start') {
          return jsonResponse({
            lifecycle: 'running',
            message: 'Gateway started',
            singBoxPid: 2345,
            networkCaptureActive: true,
            restartedSingBox: true,
          });
        }
        if (url === '/api/gateway/stop') {
          return jsonResponse({
            lifecycle: 'stopped',
            message: 'Gateway stopped (cancelled automatic recovery)',
            networkCaptureActive: false,
            restartedSingBox: false,
          });
        }
        return jsonResponse(
          makeGatewayStatus({
            lifecycle: 'stopped',
            singBoxPid: undefined,
            networkCaptureActive: false,
            recovery: {
              mode: 'startup_delay',
              startupDelaySecs: 30,
              inFlight: false,
              consecutiveFailures: 0,
              nextAttemptAt,
              lastTrigger: 'startup_delay',
            },
          }),
        );
      }),
    );

    expect(await screen.findByText(/冷启动延迟等待中（30s）/)).toBeInTheDocument();
    expect(screen.getByText(/剩余/)).toBeInTheDocument();
    const startBtn = screen.getByRole('button', { name: /立即启动/ });
    const stopBtn = screen.getByRole('button', { name: /停止网关/ });
    expect(startBtn).toHaveClass('btn-primary');
    expect(stopBtn).toHaveClass('btn-danger');

    await fireEvent.click(startBtn);
    await waitFor(() => expect(calls).toContain('POST /api/gateway/start'));

    await fireEvent.click(screen.getByRole('button', { name: /停止网关/ }));
    expect(
      await screen.findByRole('heading', { name: '取消冷启动延迟并停止网关' }),
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '确认停止' }));
    await waitFor(() => expect(calls).toContain('POST /api/gateway/stop'));
  });

  test('renders backoff_retry failure banner, inFlight state, retry and stop confirmation', async () => {
    const calls = [];
    let inFlight = false;
    mountOverview(
      vi.fn(async (url, init) => {
        const method = init?.method || 'GET';
        calls.push(`${method} ${url}`);
        if (url === '/api/gateway/stop') {
          return jsonResponse({
            lifecycle: 'stopped',
            message: 'Gateway stopped (cancelled automatic recovery)',
            networkCaptureActive: false,
            restartedSingBox: false,
          });
        }
        return jsonResponse(
          makeGatewayStatus({
            lifecycle: 'error',
            lastError: 'dial tcp timeout',
            singBoxPid: undefined,
            networkCaptureActive: false,
            recovery: {
              mode: 'backoff_retry',
              startupDelaySecs: 10,
              inFlight,
              consecutiveFailures: 3,
              lastAttemptAt: new Date(Date.now() - 10000).toISOString(),
              nextAttemptAt: new Date(Date.now() + 20000).toISOString(),
              lastTrigger: 'boot_failure',
            },
          }),
        );
      }),
    );

    expect(await screen.findByText(/自动退避恢复中/)).toBeInTheDocument();
    expect(screen.getByText(/冷启动失败/)).toBeInTheDocument();
    expect(screen.getByText(/倒计时/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重试启动/ })).toHaveClass('btn-primary');
    expect(screen.getByRole('button', { name: /停止网关/ })).toHaveClass('btn-danger');

    // inFlight message renders when an automatic retry attempt is active
    inFlight = true;
    await fireEvent.click(screen.getByRole('button', { name: /刷新状态/ }));
    expect(await screen.findByText(/正在自动重试拉起 sing-box/)).toBeInTheDocument();

    // Stop cancels unattended retries through Confirm Modal
    await fireEvent.click(screen.getByRole('button', { name: /停止网关/ }));
    expect(
      await screen.findByRole('heading', { name: '停止自动恢复并停止网关' }),
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: '确认停止' }));
    await waitFor(() => expect(calls).toContain('POST /api/gateway/stop'));
  });

  test('tightens polling to 3s and countdown clock to 1s while recovery is active and restores 10s when idle', async () => {
    vi.useFakeTimers();
    try {
      const baseMs = Date.parse('2026-12-29T12:00:00Z');
      vi.setSystemTime(baseMs);
      Object.defineProperty(document, 'visibilityState', { value: 'visible', configurable: true });

      let statusCalls = 0;
      let mode = 'backoff_retry';
      mountOverview(
        vi.fn(async (url) => {
          if (url === '/api/gateway/status') {
            statusCalls += 1;
            return jsonResponse(
              mode === 'backoff_retry'
                ? makeGatewayStatus({
                    lifecycle: 'error',
                    lastError: 'boot fail',
                    singBoxPid: undefined,
                    networkCaptureActive: false,
                    recovery: {
                      mode: 'backoff_retry',
                      startupDelaySecs: 0,
                      inFlight: false,
                      consecutiveFailures: 2,
                      lastAttemptAt: '2026-12-29T11:59:55Z',
                      nextAttemptAt: '2026-12-29T12:00:15Z',
                      lastTrigger: 'boot_failure',
                    },
                  })
                : makeGatewayStatus({
                    lifecycle: 'running',
                    recovery: {
                      mode: 'idle',
                      startupDelaySecs: 0,
                      inFlight: false,
                      consecutiveFailures: 0,
                    },
                  }),
            );
          }
          return jsonResponse({}, 404);
        }),
      );

      await vi.waitFor(() => expect(screen.getByText('15s')).toBeInTheDocument());
      const baselineCalls = statusCalls;

      // 1s tick refreshes countdown immediately without waiting 15s
      await vi.advanceTimersByTimeAsync(1000);
      expect(screen.getByText('14s')).toBeInTheDocument();

      // 3s poll cadence fires while recovery is active
      await vi.advanceTimersByTimeAsync(2100);
      await vi.waitFor(() => expect(statusCalls).toBe(baselineCalls + 1));

      // Transition back to idle restores 10s poll interval
      mode = 'idle';
      await vi.advanceTimersByTimeAsync(3100);
      await vi.waitFor(() => expect(screen.getByText('运行中')).toBeInTheDocument());
      const idleStartCalls = statusCalls;

      await vi.advanceTimersByTimeAsync(4000);
      expect(statusCalls).toBe(idleStartCalls);

      await vi.advanceTimersByTimeAsync(6500);
      await vi.waitFor(() => expect(statusCalls).toBe(idleStartCalls + 1));
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('GatewayLogsView SSE streaming', () => {
  test('connects SSE, filters by source/level, pauses auto-scroll, copies, clears, and closes on unmount', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(window, 'isSecureContext', { value: true, configurable: true });
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });

    store.authPhase = AUTH_ENTERED;
    store.isAuthenticated = true;
    const { unmount } = render(GatewayLogsView);
    render(ToastContainer);

    expect(FakeEventSource.instances).toHaveLength(1);
    const es = FakeEventSource.instances[0];
    expect(es.url).toBe('/api/gateway/logs/stream');

    es.emitOpen();
    expect(await screen.findByText('已连接')).toBeInTheDocument();

    es.emitMessage({
      seq: 1,
      timestamp: '2026-12-29T01:00:00Z',
      source: 'canto',
      level: 'info',
      message: 'gateway ready',
    });
    es.emitMessage({
      seq: 2,
      timestamp: '2026-12-29T01:00:01Z',
      source: 'sing_box',
      level: 'error',
      message: 'dial timeout',
    });

    expect(await screen.findByText('gateway ready')).toBeInTheDocument();
    expect(screen.getByText('dial timeout')).toBeInTheDocument();

    // Reconnecting indicator
    es.emitError(false);
    expect(await screen.findByText('重连中…')).toBeInTheDocument();

    // Filter by source clears stale buffer and reconnects SSE for fresh replay
    await fireEvent.click(screen.getByRole('button', { name: 'sing_box' }));
    await waitFor(() => {
      expect(es.closed).toBe(true);
      expect(FakeEventSource.instances.at(-1).url).toBe('/api/gateway/logs/stream?source=sing_box');
      expect(screen.queryByText('gateway ready')).not.toBeInTheDocument();
    });
    const filteredEs = FakeEventSource.instances.at(-1);
    filteredEs.emitOpen();
    filteredEs.emitMessage({
      seq: 2,
      timestamp: '2026-12-29T01:00:01Z',
      source: 'sing_box',
      level: 'error',
      message: 'dial timeout',
    });
    expect(await screen.findByText('dial timeout')).toBeInTheDocument();

    // Filter by level
    await fireEvent.change(screen.getByLabelText('日志级别'), { target: { value: 'error' } });
    await waitFor(() => {
      expect(FakeEventSource.instances.at(-1).url).toBe(
        '/api/gateway/logs/stream?source=sing_box&level=error',
      );
    });
    const levelEs = FakeEventSource.instances.at(-1);
    levelEs.emitOpen();
    levelEs.emitMessage({
      seq: 2,
      timestamp: '2026-12-29T01:00:01Z',
      source: 'sing_box',
      level: 'error',
      message: 'dial timeout',
    });
    expect(await screen.findByText('dial timeout')).toBeInTheDocument();

    // Pause / resume auto-scroll
    const pauseBtn = screen.getByRole('button', { name: /暂停滚动/ });
    await fireEvent.click(pauseBtn);
    expect(screen.getByRole('button', { name: /恢复滚动/ })).toBeInTheDocument();

    // Copy visible logs
    await fireEvent.click(screen.getByRole('button', { name: /复制日志/ }));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(
        '[2026-12-29 01:00:01] [sing_box] [ERROR] dial timeout',
      );
    });

    // Clear current view
    await fireEvent.click(screen.getByRole('button', { name: /清空/ }));
    await waitFor(() => {
      expect(screen.queryByText('dial timeout')).not.toBeInTheDocument();
    });

    // Close on unmount
    const activeEs = FakeEventSource.instances.at(-1);
    expect(activeEs.closed).toBe(false);
    unmount();
    expect(activeEs.closed).toBe(true);
  });
});

describe('GatewayDiagnosticsPanel network refresh', () => {
  test('renders Netlink watcher status, topology drift warning, and refreshes network rules', async () => {
    const statusPayload = {
      lifecycle: 'running',
      gatewayPid: 100,
      singBoxPid: 200,
      startedAt: '2026-12-30T00:00:00Z',
      networkCaptureActive: true,
      recovery: { mode: 'idle', startupDelaySecs: 0, inFlight: false, consecutiveFailures: 0 },
      network: {
        enabled: true,
        watcherActive: true,
        appliedLanIpv4Cidrs: ['192.168.1.0/24'],
        appliedLanIpv6Cidrs: ['fe80::/10', 'fc00::/7', '2408:1111::/64'],
        inFlight: false,
        lastAttemptAt: '2026-12-30T01:00:00Z',
        lastTrigger: 'netlink',
        lastAppliedAt: '2026-12-30T01:00:00Z',
        lastOutcome: 'applied',
        lastReason: 'LAN IPv6 CIDRs changed',
        lastNftUpdated: true,
        lastPolicyRouteRepaired: false,
      },
      source: {
        locator: '/etc/canto/source.json',
        kind: 'file',
        startupSource: 'file',
        refreshIntervalSecs: 0,
        inFlight: false,
        consecutiveFailures: 0,
        scheduleMode: 'disabled',
      },
      cnIp: {
        enabled: true,
        cidrCount: 5000,
        configuredSources: [],
        refreshIntervalSecs: 86400,
        inFlight: false,
        consecutiveFailures: 0,
        scheduleMode: 'periodic',
      },
      singBox: {
        binaryPath: '/usr/bin/sing-box',
        managed: false,
        installedVersion: '1.14.9',
        versionSpec: '1.14',
        assetTarget: 'linux-amd64',
        keepBackup: true,
        hasBackup: false,
        inFlight: false,
      },
      diagnostics: {
        nftAvailable: true,
        ipAvailable: true,
        lanIpv4Cidrs: ['192.168.1.0/24'],
        lanIpv6Cidrs: ['fe80::/10', 'fc00::/7', '2408:2222::/64'],
        dnsBypassGids: [],
        fakeipIpv4: [],
        clashApiProtected: false,
        webPortProtected: true,
        captureIntent: {
          enabled: true,
          lan: true,
          local: true,
          docker: false,
          tcp: true,
          udp: false,
          ports: 'common',
          bypassCn: true,
        },
      },
    };

    const calls = [];
    globalThis.fetch = vi.fn(async (url, init) => {
      calls.push({ url, method: init?.method || 'GET', body: init?.body });
      if (url === '/api/gateway/refresh/network') {
        return new Response(
          JSON.stringify({
            status: 'applied',
            message: 'Network rules refreshed',
            updatedNft: true,
            policyRouteRepaired: false,
            lanIpv4Cidrs: ['192.168.1.0/24'],
            lanIpv6Cidrs: ['fe80::/10', 'fc00::/7', '2408:2222::/64'],
          }),
          { status: 200, headers: { 'Content-Type': 'application/json' } },
        );
      }
      return new Response(JSON.stringify(statusPayload), {
        status: 200,
        headers: { 'Content-Type': 'application/json' },
      });
    });

    render(GatewayDiagnosticsPanel, {
      props: {
        diagnostics: statusPayload.diagnostics,
        network: statusPayload.network,
        lifecycle: statusPayload.lifecycle,
        clashApiUiUrl: '',
      },
    });
    expect(await screen.findByText('Netlink: 监听中')).toBeInTheDocument();
    const driftNotice = screen.getByRole('status');
    expect(
      within(driftNotice).getByText('检测到宿主机网络拓扑与当前生效规则存在漂移'),
    ).toBeInTheDocument();
    expect(within(driftNotice).getByText(/2408:2222::\/64/)).toBeInTheDocument();
    expect(screen.getByText(/触发：Netlink/)).toBeInTheDocument();

    const btn = screen.getByRole('button', { name: '刷新网络规则' });
    await fireEvent.click(btn);
    await waitFor(() => {
      expect(
        calls.some((c) => c.url === '/api/gateway/refresh/network' && c.method === 'POST'),
      ).toBe(true);
    });
  });

  test('renders IPv6 policy chip, FakeIP IPv6, IPv6 forwarding warning, and CN IPv6 observability', async () => {
    const status = makeGatewayStatus({
      cnIp: {
        enabled: true,
        cidrCount: 5120,
        configuredSources: ['https://example.com/cn.txt'],
        activeSourceUrl: 'https://example.com/cn.txt',
        refreshIntervalSecs: 86400,
        inFlight: false,
        lastOutcome: 'applied',
        consecutiveFailures: 0,
        scheduleMode: 'periodic',
        ipv6: {
          enabled: true,
          cidrCount: 1800,
          configuredSources: ['https://example.com/cn_ipv6.txt'],
          activeSourceUrl: 'https://example.com/cn_ipv6.txt',
          lastOutcome: 'applied',
          lastAppliedAt: '2026-12-29T00:10:00Z',
        },
      },
      diagnostics: {
        nftAvailable: true,
        ipAvailable: true,
        ipv6ForwardingWarning: {
          message: 'net.ipv6.conf.all.forwarding is 0 while IPv6 policy is active',
          fixCommand: 'sysctl -w net.ipv6.conf.all.forwarding=1',
        },
        lanIpv4Cidrs: ['192.168.10.0/24'],
        lanIpv6Cidrs: ['fe80::/10', 'fc00::/7'],
        dnsBypassGids: [453],
        fakeipIpv4: ['198.18.0.0/15'],
        fakeipIpv6: ['fc00::/18'],
        clashApiPort: 9090,
        clashApiProtected: true,
        webPortProtected: true,
        captureIntent: {
          enabled: true,
          ipv6: 'block',
          lan: true,
          local: true,
          docker: false,
          tcp: true,
          udp: false,
          ports: 'common',
          bypassCn: true,
        },
      },
    });

    render(GatewayDiagnosticsPanel, {
      props: {
        diagnostics: status.diagnostics,
        network: status.network,
        lifecycle: status.lifecycle,
        clashApiUiUrl: '',
      },
    });
    expect(await screen.findByText('IPv6: 防泄漏拦截')).toBeInTheDocument();
    expect(screen.getByText('fc00::/18')).toBeInTheDocument();
    expect(screen.getByText('IPv6 转发未开启')).toBeInTheDocument();
    expect(screen.getByText('sysctl -w net.ipv6.conf.all.forwarding=1')).toBeInTheDocument();

    cleanup();
    globalThis.fetch = vi.fn(async (url) => {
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
        return jsonResponse(status);
      }
      return jsonResponse({}, 404);
    });
    store.authPhase = AUTH_ENTERED;
    store.isAuthenticated = true;
    gatewayStore.capabilities = {
      studioEnabled: false,
      gatewayEnabled: true,
      setupRequired: false,
      passwordEnvLocked: false,
      wanAccess: false,
    };
    window.location.hash = '#/gateway';
    store.currentTab = 'gateway';
    gatewayStore.section = 'overview';
    render(App);
    expect(await screen.findByText('大陆 IPv6 列表')).toBeInTheDocument();
    expect(screen.getByText('1,800')).toBeInTheDocument();
    expect(screen.getByText('https://example.com/cn_ipv6.txt')).toBeInTheDocument();
  });
});
