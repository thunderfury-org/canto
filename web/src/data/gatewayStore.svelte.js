import { getInitialRoute, resolveNavMode, coerceRouteForCapabilities } from './router.js';
import {
  buildGatewayConfigConfirmOptions,
  classifyGatewayConfigChange,
  configToDraft,
  draftToApiConfig,
  isGatewayDraftDirty,
  validateGatewayDraft,
} from './gatewayConfigDraft.js';
import {
  appendGatewayLog,
  buildLogStreamUrl,
  filterGatewayLogs,
  parseSseLogEvent,
} from './gatewayLogs.js';

const DEFAULT_CAPABILITIES = {
  studioEnabled: true,
  gatewayEnabled: false,
  setupRequired: false,
  passwordEnvLocked: false,
  wanAccess: false,
};

const initialRoute = getInitialRoute();

function mergeCapabilities(current, payload) {
  if (!payload || typeof payload !== 'object') return current;
  const next = { ...current };
  for (const key of [
    'studioEnabled',
    'gatewayEnabled',
    'setupRequired',
    'passwordEnvLocked',
    'wanAccess',
  ]) {
    if (typeof payload[key] === 'boolean') {
      next[key] = payload[key];
    }
  }
  return next;
}

class GatewayStore {
  capabilities = $state({ ...DEFAULT_CAPABILITIES });
  capabilitiesLoaded = $state(false);
  bootstrapInfo = $state(null);
  section = $state(initialRoute.tab === 'gateway' ? initialRoute.gatewaySection : 'overview');
  gatewayStatus = $state(null);
  gatewayStatusLoading = $state(false);
  gatewayStatusError = $state('');
  singBoxCheckResult = $state(null);
  singBoxChecking = $state(false);
  actionBusy = $state(null);
  actionError = $state('');
  setupError = $state('');
  gatewayConfigDraft = $state(null);
  gatewayConfigSaved = $state(null);
  gatewayConfigInitialized = $state(false);
  gatewayConfigLoading = $state(false);
  gatewayConfigSaving = $state(false);
  gatewayConfigError = $state('');
  gatewayConfigLoadError = $state('');
  gatewayConfigWarnings = $state([]);
  wizardActive = $state(false);
  wizardDismissed = $state(false);
  logs = $state([]);
  logStreamStatus = $state('disconnected');
  logSourceFilter = $state('all');
  logLevelFilter = $state('all');
  logPaused = $state(false);
  _eventSource = null;
  _onUnauthorized = null;
  _statusSeq = 0;
  _appliedStatusSeq = 0;

  navMode = $derived(resolveNavMode(this.capabilities));
  hasDirtyConfig = $derived(isGatewayDraftDirty(this.gatewayConfigDraft, this.gatewayConfigSaved));
  filteredLogs = $derived(
    filterGatewayLogs(this.logs, {
      source: this.logSourceFilter,
      level: this.logLevelFilter,
    }),
  );

  bindUnauthorizedHandler(handler) {
    this._onUnauthorized = typeof handler === 'function' ? handler : null;
  }

  setSection(nextSection) {
    this.section = ['overview', 'config', 'logs'].includes(nextSection) ? nextSection : 'overview';
  }

  openWizard() {
    this.wizardActive = true;
    this.wizardDismissed = false;
  }

  closeWizard() {
    this.wizardActive = false;
    this.wizardDismissed = true;
  }

  syncFromStatus(statusPayload) {
    if (!statusPayload || typeof statusPayload !== 'object') return;
    this.capabilities = mergeCapabilities(this.capabilities, statusPayload);
    if (
      typeof statusPayload.studioEnabled === 'boolean' ||
      typeof statusPayload.gatewayEnabled === 'boolean'
    ) {
      this.capabilitiesLoaded = true;
    }
    if (statusPayload.bootstrap && typeof statusPayload.bootstrap === 'object') {
      this.bootstrapInfo = statusPayload.bootstrap;
    }
  }

  async readError(res) {
    const rawText = await res.text().catch(() => '');
    let data = null;
    if (rawText) {
      try {
        data = JSON.parse(rawText);
      } catch {
        data = null;
      }
    }
    const message = data?.error || data?.message || rawText.trim();
    if (res.status === 401) {
      this._onUnauthorized?.();
    }
    if (res.status === 409) {
      return message || '操作冲突：另一个网关任务正在执行，请稍后再试';
    }
    return message || `HTTP ${res.status}`;
  }

  async loadCapabilities() {
    try {
      const res = await fetch('/api/auth/capabilities', {
        credentials: 'same-origin',
      });
      if (res.ok) {
        const data = await res.json();
        this.capabilities = mergeCapabilities(this.capabilities, data);
        this.capabilitiesLoaded = true;
      }
    } catch {
      // Keep default Pure Studio capabilities when endpoint is unreachable.
    }
    return this.capabilities;
  }

  coerceRoute(studioStore) {
    const current =
      typeof studioStore.currentRoute === 'function'
        ? studioStore.currentRoute()
        : {
            tab: studioStore.currentTab,
            id: null,
            subtab: null,
            creating: false,
            gatewaySection: this.section,
          };
    const next = coerceRouteForCapabilities(current, this.capabilities);
    const changed =
      next.tab !== current.tab ||
      (next.tab === 'gateway' && next.gatewaySection !== current.gatewaySection);
    if (changed) {
      studioStore.navigate(
        next.tab,
        {
          id: next.id ?? null,
          subtab: next.subtab ?? null,
          gatewaySection: next.gatewaySection ?? 'overview',
        },
        { force: true, replace: true },
      );
    }
  }

  async loadPostAuth(studioStore) {
    await studioStore.loadStatus();
    this.coerceRoute(studioStore);
    const tasks = [];
    if (this.capabilities.studioEnabled) {
      tasks.push(
        studioStore.loadSources(),
        studioStore.loadTemplates(),
        studioStore.loadProfiles(),
      );
    }
    if (this.capabilities.gatewayEnabled) {
      tasks.push(this.loadGatewayStatus());
    }
    await Promise.all(tasks);
  }

  async loadGatewayStatus() {
    const seq = ++this._statusSeq;
    this.gatewayStatusLoading = true;
    try {
      const res = await fetch('/api/gateway/status', {
        credentials: 'same-origin',
      });
      if (!res.ok) {
        const error = await this.readError(res);
        if (seq >= this._appliedStatusSeq) {
          this.gatewayStatusError = error;
        }
        return false;
      }
      const data = await res.json();
      if (seq >= this._appliedStatusSeq) {
        this._appliedStatusSeq = seq;
        this.gatewayStatus = data;
        this.gatewayStatusError = '';
      }
      return true;
    } catch (err) {
      if (seq >= this._appliedStatusSeq) {
        this.gatewayStatusError = '无法获取网关状态: ' + (err?.message || err);
      }
      return false;
    } finally {
      if (seq === this._statusSeq) {
        this.gatewayStatusLoading = false;
      }
    }
  }

  async runAction(busyKey, url, body = undefined, { failureStatuses = [] } = {}) {
    this.actionBusy = busyKey;
    this.actionError = '';
    try {
      /** @type {RequestInit} */
      const init = {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
      };
      if (body !== undefined) {
        init.body = JSON.stringify(body);
      }
      const res = await fetch(url, init);
      if (!res.ok) {
        const error = await this.readError(res);
        this.actionError = error;
        return { ok: false, status: res.status, error, data: null };
      }
      const data = await res.json().catch(() => null);
      if (data && failureStatuses.includes(data.status)) {
        const error = data.message || `操作未成功（${data.status}）`;
        this.actionError = error;
        return { ok: false, status: res.status, error, data };
      }
      return { ok: true, status: res.status, error: '', data };
    } catch (err) {
      const error = '请求失败: ' + (err?.message || err);
      this.actionError = error;
      return { ok: false, status: 0, error, data: null };
    } finally {
      await this.loadGatewayStatus();
      this.actionBusy = null;
    }
  }

  startGateway() {
    return this.runAction('start', '/api/gateway/start');
  }

  stopGateway() {
    return this.runAction('stop', '/api/gateway/stop');
  }

  restartSingBox() {
    return this.runAction('restart', '/api/gateway/restart');
  }

  refreshGatewaySource(force = false) {
    return this.runAction(
      'source',
      '/api/gateway/refresh/source',
      { force: Boolean(force) },
      { failureStatuses: ['failed'] },
    );
  }

  refreshGatewayCnIp(force = false) {
    return this.runAction(
      'cn-ip',
      '/api/gateway/refresh/cn-ip',
      { force: Boolean(force) },
      { failureStatuses: ['failed'] },
    );
  }

  refreshGatewayNetwork(force = false) {
    return this.runAction(
      'network',
      '/api/gateway/refresh/network',
      { force: Boolean(force) },
      { failureStatuses: ['failed'] },
    );
  }

  /** @param {string | { version?: string, binary?: string, apiBaseUrl?: string, target?: string }} [input] */
  async checkSingBoxUpdate(input = '') {
    this.singBoxChecking = true;
    this.actionError = '';
    try {
      /** @type {Record<string, any>} */
      const payload = {};
      if (typeof input === 'string') {
        const trimmed = input.trim();
        if (trimmed) payload.version = trimmed;
      } else if (input && typeof input === 'object') {
        const version = String(input.version ?? '').trim();
        const binary = String(input.binary ?? '').trim();
        const apiBaseUrl = String(input.apiBaseUrl ?? '').trim();
        const target = String(input.target ?? '').trim();
        if (version) payload.version = version;
        if (binary) payload.binary = binary;
        if (apiBaseUrl) payload.apiBaseUrl = apiBaseUrl;
        if (target) payload.target = target;
      }
      const res = await fetch('/api/gateway/singbox/check', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      if (!res.ok) {
        const error = await this.readError(res);
        this.actionError = error;
        return { ok: false, status: res.status, error, data: null };
      }
      const data = await res.json();
      this.singBoxCheckResult = data;
      return { ok: true, status: res.status, error: '', data };
    } catch (err) {
      const error = '检查版本失败: ' + (err?.message || err);
      this.actionError = error;
      return { ok: false, status: 0, error, data: null };
    } finally {
      this.singBoxChecking = false;
    }
  }

  installOrUpdateSingBox({
    version = '',
    force = false,
    standby = false,
    binary = '',
    downloadMirrors = null,
    apiBaseUrl = '',
    target = '',
  } = {}) {
    const trimmed = typeof version === 'string' ? version.trim() : '';
    /** @type {Record<string, any>} */
    const payload = { force: Boolean(force) };
    if (trimmed) payload.version = trimmed;
    if (standby) {
      const binTrim = String(binary ?? '').trim();
      const apiTrim = String(apiBaseUrl ?? '').trim();
      const targetTrim = String(target ?? '').trim();
      if (binTrim) payload.binary = binTrim;
      if (Array.isArray(downloadMirrors)) payload.downloadMirrors = downloadMirrors;
      if (apiTrim) payload.apiBaseUrl = apiTrim;
      if (targetTrim) payload.target = targetTrim;
    }
    const url = standby ? '/api/gateway/singbox/install' : '/api/gateway/singbox/update';
    const failureStatuses = standby ? [] : ['failed', 'rolled_back'];
    return this.runAction('singbox-update', url, payload, { failureStatuses });
  }

  rollbackSingBox() {
    return this.runAction('singbox-rollback', '/api/gateway/singbox/rollback', undefined, {
      failureStatuses: ['failed'],
    });
  }

  async setupInitialPassword(password) {
    this.setupError = '';
    try {
      const res = await fetch('/api/auth/setup', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ password }),
      });
      if (res.ok) {
        this.capabilities = { ...this.capabilities, setupRequired: false };
        const data = await res.json().catch(() => null);
        return { ok: true, status: res.status, error: '', data };
      }
      const data = await res.json().catch(() => null);
      const detail = data?.error || data?.message || '';
      if (res.status === 403) {
        const error =
          '当前访问来源不在私网范围内，无法完成首次设密。请通过本机（loopback）或局域网（RFC1918 IPv4 / ULA / 链路本地 IPv6）地址访问后重试。';
        this.setupError = error;
        return { ok: false, status: 403, error, detail, data: null };
      }
      if (res.status === 409) {
        await this.loadCapabilities();
        const error = detail || '管理员密码已设置，请直接进入';
        this.setupError = error;
        return { ok: false, status: 409, error, data: null };
      }
      const error =
        detail || (res.status === 400 ? '密码格式不符合要求（至少 8 位）' : `HTTP ${res.status}`);
      this.setupError = error;
      return { ok: false, status: res.status, error, data: null };
    } catch (err) {
      const error = '连不上 canto: ' + (err?.message || err);
      this.setupError = error;
      return { ok: false, status: 0, error, data: null };
    }
  }

  async changeAdminPassword(currentPassword, newPassword) {
    try {
      const res = await fetch('/api/auth/password', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ currentPassword, newPassword }),
      });
      if (res.ok) {
        const data = await res.json().catch(() => null);
        return { ok: true, status: res.status, error: '', data };
      }
      const error = await this.readError(res);
      return { ok: false, status: res.status, error, data: null };
    } catch (err) {
      return { ok: false, status: 0, error: '修改密码失败: ' + (err?.message || err), data: null };
    }
  }

  async loadGatewayConfig({ preserveDirty = true } = {}) {
    this.gatewayConfigLoading = true;
    try {
      const res = await fetch('/api/gateway/config', {
        credentials: 'same-origin',
      });
      if (!res.ok) {
        const error = await this.readError(res);
        this.gatewayConfigError = error;
        return { ok: false, status: res.status, error, data: null };
      }
      const data = await res.json();
      const savedDraft = configToDraft(data?.config);
      const wasDirty = this.hasDirtyConfig;
      this.gatewayConfigInitialized = Boolean(data?.initialized);
      this.gatewayConfigSaved = savedDraft;
      if (!preserveDirty || !this.gatewayConfigDraft || !wasDirty) {
        this.gatewayConfigDraft = configToDraft(data?.config);
      }
      const loadError = String(data?.loadError ?? '').trim();
      this.gatewayConfigLoadError = loadError;
      this.gatewayConfigError = loadError;
      return { ok: true, status: res.status, error: loadError, data };
    } catch (err) {
      const error = '无法加载网关配置: ' + (err?.message || err);
      this.gatewayConfigError = error;
      return { ok: false, status: 0, error, data: null };
    } finally {
      this.gatewayConfigLoading = false;
    }
  }

  discardGatewayConfig() {
    if (this.gatewayConfigSaved) {
      this.gatewayConfigDraft = configToDraft(draftToApiConfig(this.gatewayConfigSaved));
    }
    this.gatewayConfigError = this.gatewayConfigLoadError || '';
    this.gatewayConfigWarnings = [];
  }

  /**
   * @param {(opts: Record<string, any>) => Promise<boolean>} confirmFn
   * @param {any} [draftOverride]
   * @param {{ requireSource?: boolean }} [opts]
   */
  async saveGatewayConfigWithConfirm(confirmFn, draftOverride = null, opts = {}) {
    const targetDraft = draftOverride ?? this.gatewayConfigDraft;
    const isRunning = this.gatewayStatus?.lifecycle === 'running';
    const needSource = opts.requireSource ?? isRunning;
    const validationErrors = validateGatewayDraft(targetDraft, { requireSource: needSource });
    const firstError = Object.values(validationErrors)[0];
    if (firstError) {
      this.gatewayConfigError = firstError;
      return {
        ok: false,
        cancelled: false,
        status: 400,
        error: firstError,
        validationErrors,
        data: null,
        rolledBack: false,
      };
    }
    if (isRunning && typeof confirmFn === 'function') {
      const impact = classifyGatewayConfigChange(this.gatewayConfigSaved, targetDraft);
      if (impact.requiresConfirm) {
        const confirmed = await confirmFn(buildGatewayConfigConfirmOptions(impact));
        if (!confirmed) {
          return {
            ok: false,
            cancelled: true,
            status: 0,
            error: '',
            validationErrors: {},
            data: null,
            rolledBack: false,
          };
        }
      }
    }
    return this.saveGatewayConfig(targetDraft, { requireSource: needSource });
  }

  async saveGatewayConfig(draftOverride = null, { requireSource = false } = {}) {
    const targetDraft = draftOverride ?? this.gatewayConfigDraft;
    if (!targetDraft) {
      const error = '网关配置草稿尚未加载';
      this.gatewayConfigError = error;
      return { ok: false, status: 0, error, data: null, rolledBack: false };
    }
    const validationErrors = validateGatewayDraft(targetDraft, { requireSource });
    const firstError = Object.values(validationErrors)[0];
    if (firstError) {
      this.gatewayConfigError = firstError;
      return {
        ok: false,
        status: 400,
        error: firstError,
        validationErrors,
        data: null,
        rolledBack: false,
      };
    }

    this.gatewayConfigSaving = true;
    this.gatewayConfigError = '';
    try {
      const res = await fetch('/api/gateway/config', {
        method: 'PUT',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(draftToApiConfig(targetDraft)),
      });
      const rawText = await res.text().catch(() => '');
      let data = null;
      if (rawText) {
        try {
          data = JSON.parse(rawText);
        } catch {
          data = null;
        }
      }
      if (!res.ok) {
        if (res.status === 401) {
          this._onUnauthorized?.();
        }
        const error =
          data?.error ||
          data?.message ||
          rawText.trim() ||
          (res.status === 409 ? '网关正忙，请稍后重试' : `HTTP ${res.status}`);
        if (data?.rolledBack && data?.config) {
          this.gatewayConfigSaved = configToDraft(data.config);
        }
        this.gatewayConfigError = error;
        return {
          ok: false,
          status: res.status,
          error,
          data,
          rolledBack: Boolean(data?.rolledBack),
        };
      }
      const nextConfig = data?.config ?? draftToApiConfig(targetDraft);
      this.gatewayConfigSaved = configToDraft(nextConfig);
      this.gatewayConfigDraft = configToDraft(nextConfig);
      this.gatewayConfigInitialized = true;
      this.gatewayConfigLoadError = '';
      this.gatewayConfigWarnings = Array.isArray(data?.warnings) ? data.warnings : [];
      this.gatewayConfigError = '';
      return { ok: true, status: res.status, error: '', data, rolledBack: false };
    } catch (err) {
      const error = '保存网关配置失败: ' + (err?.message || err);
      this.gatewayConfigError = error;
      return { ok: false, status: 0, error, data: null, rolledBack: false };
    } finally {
      await this.loadGatewayStatus();
      this.gatewayConfigSaving = false;
    }
  }

  async testGatewaySource(payload) {
    try {
      const res = await fetch('/api/gateway/config/test-source', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      if (!res.ok) {
        const error = await this.readError(res);
        return { ok: false, status: res.status, error, data: null };
      }
      const data = await res.json().catch(() => null);
      return { ok: Boolean(data?.ok ?? true), status: res.status, error: '', data };
    } catch (err) {
      return {
        ok: false,
        status: 0,
        error: '测试源地址失败: ' + (err?.message || err),
        data: null,
      };
    }
  }

  async previewGatewayNft(payload) {
    try {
      const res = await fetch('/api/gateway/config/preview-nft', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      if (!res.ok) {
        const error = await this.readError(res);
        return { ok: false, status: res.status, error, data: null };
      }
      const data = await res.json().catch(() => null);
      return { ok: true, status: res.status, error: '', data };
    } catch (err) {
      return {
        ok: false,
        status: 0,
        error: '预览 nftables 规则失败: ' + (err?.message || err),
        data: null,
      };
    }
  }

  /** @param {{ source?: string, level?: string }} [filters] */
  setLogFilters({ source, level } = {}) {
    const changed =
      (source !== undefined && source !== this.logSourceFilter) ||
      (level !== undefined && level !== this.logLevelFilter);
    if (source !== undefined) this.logSourceFilter = source;
    if (level !== undefined) this.logLevelFilter = level;
    if (changed) {
      this.logs = [];
    }
    if (this._eventSource) {
      this.connectLogStream();
    }
  }

  connectLogStream() {
    this.disconnectLogStream();
    if (typeof EventSource === 'undefined') {
      this.logStreamStatus = 'error';
      return;
    }
    this.logStreamStatus = 'connecting';
    const url = buildLogStreamUrl({
      source: this.logSourceFilter,
      level: this.logLevelFilter,
    });
    const es = new EventSource(url, { withCredentials: true });
    this._eventSource = es;

    es.onopen = () => {
      if (this._eventSource !== es) return;
      this.logStreamStatus = 'connected';
    };

    es.onmessage = (event) => {
      if (this._eventSource !== es) return;
      const entry = parseSseLogEvent(event?.data);
      if (!entry) return;
      this.logs = appendGatewayLog(this.logs, entry);
    };

    es.onerror = () => {
      if (this._eventSource !== es) return;
      this.logStreamStatus = es.readyState === 2 ? 'error' : 'reconnecting';
    };
  }

  disconnectLogStream() {
    if (this._eventSource) {
      this._eventSource.close();
      this._eventSource = null;
    }
    this.logStreamStatus = 'disconnected';
  }

  clearLogs() {
    this.logs = [];
  }

  reset() {
    this.disconnectLogStream();
    this.bootstrapInfo = null;
    this.gatewayStatus = null;
    this.gatewayStatusLoading = false;
    this.gatewayStatusError = '';
    this.singBoxCheckResult = null;
    this.singBoxChecking = false;
    this.actionBusy = null;
    this.actionError = '';
    this.setupError = '';
    this.gatewayConfigDraft = null;
    this.gatewayConfigSaved = null;
    this.gatewayConfigInitialized = false;
    this.gatewayConfigLoading = false;
    this.gatewayConfigSaving = false;
    this.gatewayConfigError = '';
    this.gatewayConfigLoadError = '';
    this.gatewayConfigWarnings = [];
    this.wizardActive = false;
    this.wizardDismissed = false;
    this.logs = [];
    this.logSourceFilter = 'all';
    this.logLevelFilter = 'all';
    this.logPaused = false;
    this._appliedStatusSeq = this._statusSeq;
  }
}

export const gatewayStore = new GatewayStore();
