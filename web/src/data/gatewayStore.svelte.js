import { getInitialRoute, resolveNavMode, coerceRouteForCapabilities } from './router.js';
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
  logs = $state([]);
  logStreamStatus = $state('disconnected');
  logSourceFilter = $state('all');
  logLevelFilter = $state('all');
  logPaused = $state(false);
  _eventSource = null;
  _onUnauthorized = null;

  navMode = $derived(resolveNavMode(this.capabilities));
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

  syncFromStatus(statusPayload) {
    if (!statusPayload || typeof statusPayload !== 'object') return;
    this.capabilities = mergeCapabilities(this.capabilities, statusPayload);
    if (statusPayload.bootstrap && typeof statusPayload.bootstrap === 'object') {
      this.bootstrapInfo = statusPayload.bootstrap;
    }
  }

  async readError(res) {
    let data = null;
    try {
      data = await res.json();
    } catch {
      data = null;
    }
    const message = data?.error || data?.message;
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
    const current = {
      tab: studioStore.currentTab,
      id:
        studioStore.currentTab === 'templates'
          ? studioStore.selectedTemplateId
          : studioStore.currentTab === 'sources'
            ? studioStore.selectedSourceId
            : studioStore.currentTab === 'profiles'
              ? studioStore.selectedProfileId
              : null,
      subtab:
        studioStore.currentTab === 'templates'
          ? studioStore.templateSubTab
          : studioStore.creatingProfile
            ? 'new'
            : null,
      creating: Boolean(studioStore.creatingProfile),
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
    this.gatewayStatusLoading = true;
    try {
      const res = await fetch('/api/gateway/status', {
        credentials: 'same-origin',
      });
      if (!res.ok) {
        this.gatewayStatusError = await this.readError(res);
        return false;
      }
      this.gatewayStatus = await res.json();
      this.gatewayStatusError = '';
      return true;
    } catch (err) {
      this.gatewayStatusError = '无法获取网关状态: ' + (err?.message || err);
      return false;
    } finally {
      this.gatewayStatusLoading = false;
    }
  }

  async runAction(busyKey, url, body = undefined) {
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
      return { ok: true, status: res.status, error: '', data };
    } catch (err) {
      const error = '请求失败: ' + (err?.message || err);
      this.actionError = error;
      return { ok: false, status: 0, error, data: null };
    } finally {
      this.actionBusy = null;
      await this.loadGatewayStatus();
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
    return this.runAction('source', '/api/gateway/refresh/source', { force: Boolean(force) });
  }

  refreshGatewayCnIp(force = false) {
    return this.runAction('cn-ip', '/api/gateway/refresh/cn-ip', { force: Boolean(force) });
  }

  async checkSingBoxUpdate(version = '') {
    this.singBoxChecking = true;
    this.actionError = '';
    try {
      const trimmed = typeof version === 'string' ? version.trim() : '';
      const res = await fetch('/api/gateway/singbox/check', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(trimmed ? { version: trimmed } : {}),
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

  installOrUpdateSingBox({ version = '', force = false, standby = false } = {}) {
    const trimmed = typeof version === 'string' ? version.trim() : '';
    const payload = { force: Boolean(force) };
    if (trimmed) payload.version = trimmed;
    const url = standby ? '/api/gateway/singbox/install' : '/api/gateway/singbox/update';
    return this.runAction('singbox-update', url, payload);
  }

  rollbackSingBox() {
    return this.runAction('singbox-rollback', '/api/gateway/singbox/rollback');
  }

  /** @param {{ source?: string, level?: string }} [filters] */
  setLogFilters({ source, level } = {}) {
    if (source !== undefined) this.logSourceFilter = source;
    if (level !== undefined) this.logLevelFilter = level;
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
    this.logs = [];
    this.logSourceFilter = 'all';
    this.logLevelFilter = 'all';
    this.logPaused = false;
  }
}

export const gatewayStore = new GatewayStore();
