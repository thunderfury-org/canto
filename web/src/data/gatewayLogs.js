import { formatDateTime } from './listUtils.js';

export const MAX_GATEWAY_LOG_ENTRIES = 500;

export function appendGatewayLog(entries, entry, maxEntries = MAX_GATEWAY_LOG_ENTRIES) {
  const list = Array.isArray(entries) ? entries : [];
  if (!entry || typeof entry !== 'object' || typeof entry.seq !== 'number') {
    return list;
  }
  if (list.some((item) => item.seq === entry.seq)) {
    return list;
  }
  const cap = Math.max(1, Number(maxEntries) || MAX_GATEWAY_LOG_ENTRIES);
  const next = [...list, entry];
  if (list.length > 0 && entry.seq < list[list.length - 1].seq) {
    next.sort((a, b) => a.seq - b.seq);
  }
  return next.length > cap ? next.slice(next.length - cap) : next;
}

export function filterGatewayLogs(entries, { source = 'all', level = 'all' } = {}) {
  const list = Array.isArray(entries) ? entries : [];
  const normalizedSource = source && source !== 'all' ? String(source).trim().toLowerCase() : '';
  const normalizedLevel = level && level !== 'all' ? String(level).trim().toLowerCase() : '';
  return list.filter((entry) => {
    if (!entry) return false;
    if (normalizedSource && String(entry.source || '').toLowerCase() !== normalizedSource) {
      return false;
    }
    if (normalizedLevel && String(entry.level || '').toLowerCase() !== normalizedLevel) {
      return false;
    }
    return true;
  });
}

export function parseSseLogEvent(raw) {
  if (!raw || typeof raw !== 'string') return null;
  try {
    const parsed = JSON.parse(raw);
    if (
      !parsed ||
      typeof parsed !== 'object' ||
      typeof parsed.seq !== 'number' ||
      typeof parsed.source !== 'string' ||
      typeof parsed.message !== 'string'
    ) {
      return null;
    }
    return {
      seq: parsed.seq,
      timestamp: typeof parsed.timestamp === 'string' ? parsed.timestamp : '',
      source: parsed.source,
      level: typeof parsed.level === 'string' ? parsed.level.toLowerCase() : 'info',
      message: parsed.message,
    };
  } catch {
    return null;
  }
}

export function formatLogsForCopy(entries) {
  const list = Array.isArray(entries) ? entries : [];
  if (list.length === 0) return '';
  return list
    .map((entry) => {
      const ts = entry.timestamp ? formatDateTime(entry.timestamp) : '--';
      const src = entry.source || 'canto';
      const level = String(entry.level || 'info').toUpperCase();
      return `[${ts}] [${src}] [${level}] ${entry.message || ''}`;
    })
    .join('\n');
}

export function buildLogStreamUrl({ source = 'all', level = 'all' } = {}) {
  const params = new URLSearchParams();
  if (source && source !== 'all') {
    params.set('source', String(source).trim());
  }
  if (level && level !== 'all') {
    params.set('level', String(level).trim().toLowerCase());
  }
  const qs = params.toString();
  return `/api/gateway/logs/stream${qs ? `?${qs}` : ''}`;
}

export function getLogLevelBadgeClass(level) {
  const normalized = String(level || '').toLowerCase();
  if (normalized === 'error' || normalized === 'fatal' || normalized === 'panic') {
    return 'bg-rose-50 text-rose-700 border-rose-200';
  }
  if (normalized === 'warn' || normalized === 'warning') {
    return 'bg-amber-50 text-amber-800 border-amber-200';
  }
  if (normalized === 'debug' || normalized === 'trace') {
    return 'bg-slate-100 text-slate-600 border-slate-200';
  }
  return 'bg-brand-50 text-brand-700 border-brand-200';
}

export function getLogStreamBadge(status) {
  switch (status) {
    case 'connected':
      return {
        label: '已连接',
        badgeClass: 'bg-emerald-50 text-emerald-700 border-emerald-200',
        dotClass: 'bg-emerald-500',
      };
    case 'connecting':
      return {
        label: '连接中…',
        badgeClass: 'bg-brand-50 text-brand-700 border-brand-200',
        dotClass: 'bg-brand-500',
      };
    case 'reconnecting':
      return {
        label: '重连中…',
        badgeClass: 'bg-amber-50 text-amber-800 border-amber-200',
        dotClass: 'bg-amber-500',
      };
    case 'error':
      return {
        label: '连接异常',
        badgeClass: 'bg-rose-50 text-rose-700 border-rose-200',
        dotClass: 'bg-rose-500',
      };
    default:
      return {
        label: '已断开',
        badgeClass: 'bg-slate-100 text-slate-600 border-slate-200',
        dotClass: 'bg-slate-400',
      };
  }
}
