import { encode } from 'uqr';

function isWildcardHost(rawUrl) {
  try {
    const parsed = new URL(rawUrl);
    return ['0.0.0.0', '::', '[::]'].includes(parsed.hostname);
  } catch {
    return false;
  }
}

/**
 * Resolve the reachable subscription URL for a profile.
 * Falls back to the browser origin when backend publicUrl uses a wildcard host.
 *
 * @param {{ token?: string, publicUrl?: string } | null | undefined} profile
 * @param {string} [origin]
 * @returns {string}
 */
export function resolveStudioSubscriptionUrl(profile, origin = '') {
  const base = String(origin ?? '').replace(/\/+$/, '');
  const token = String(profile?.token ?? '').trim();
  const publicUrl = String(profile?.publicUrl ?? '').trim();
  if (publicUrl && !(token && base && isWildcardHost(publicUrl) && !isWildcardHost(base))) {
    return publicUrl;
  }
  if (!token) return publicUrl;
  return base ? `${base}/sub/${token}` : `/sub/${token}`;
}

/**
 * Build an official sing-box remote profile import URI.
 *
 * @param {string} subscriptionUrl
 * @param {string} [profileName]
 * @returns {string}
 */
export function buildSingBoxImportUrl(subscriptionUrl, profileName = '') {
  const url = String(subscriptionUrl ?? '').trim();
  if (!url) return '';
  const base = `sing-box://import-remote-profile?url=${encodeURIComponent(url)}`;
  const name = String(profileName ?? '').trim();
  return name ? `${base}#${encodeURIComponent(name)}` : base;
}

/**
 * Classify whether a subscription URL is likely reachable by external sing-box clients.
 *
 * @param {string} rawUrl
 * @returns {{ status: 'ok' | 'http' | 'unreachable' | 'invalid', level: 'none' | 'info' | 'warning', message: string }}
 */
export function classifySubscriptionUrlReachability(rawUrl) {
  let parsed;
  try {
    parsed = new URL(String(rawUrl ?? '').trim());
  } catch {
    return {
      status: 'invalid',
      level: 'warning',
      message: '当前订阅地址格式无效，请检查服务访问地址或 [web].public_url 配置。',
    };
  }

  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    return {
      status: 'invalid',
      level: 'warning',
      message: '当前订阅地址格式无效，请检查服务访问地址或 [web].public_url 配置。',
    };
  }

  const host = parsed.hostname.toLowerCase().replace(/^\[|\]$/g, '');
  const isUnreachableHost =
    host === 'localhost' ||
    host.endsWith('.localhost') ||
    host === '127.0.0.1' ||
    /^127\./.test(host) ||
    host === '::1' ||
    host === '0.0.0.0' ||
    host === '::';

  if (isUnreachableHost) {
    return {
      status: 'unreachable',
      level: 'warning',
      message:
        '当前地址指向本机回环或通配地址，其他设备扫码将无法访问。请通过局域网或公网地址访问控制台，或在配置中设置 [web].public_url。',
    };
  }

  if (parsed.protocol === 'http:') {
    return {
      status: 'http',
      level: 'info',
      message:
        '当前使用明文 HTTP 地址，请确保 sing-box 客户端与该地址网络互通；若客户端限制非加密拉取，建议配置 HTTPS 与 [web].public_url。',
    };
  }

  return {
    status: 'ok',
    level: 'none',
    message: '',
  };
}

/**
 * Encode text into a compact single-path SVG model for declarative rendering.
 *
 * @param {string} text
 * @param {{ ecc?: 'L' | 'M' | 'Q' | 'H', border?: number }} [options]
 * @returns {{ size: number, path: string } | null}
 */
export function buildQrSvgModel(text, { ecc = 'M', border = 4 } = {}) {
  if (typeof text !== 'string' || !text) return null;
  const result = encode(text, { ecc, border });
  const segments = [];

  for (let y = 0; y < result.size; y++) {
    const row = result.data[y];
    let x = 0;
    while (x < result.size) {
      if (!row[x]) {
        x += 1;
        continue;
      }
      let runEnd = x + 1;
      while (runEnd < result.size && row[runEnd]) {
        runEnd += 1;
      }
      segments.push(`M${x} ${y}h${runEnd - x}v1h-${runEnd - x}z`);
      x = runEnd;
    }
  }

  return {
    size: result.size,
    path: segments.join(''),
  };
}
