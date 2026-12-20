import { cloneJson } from './jsonUtils.js';
import { TAG_NAMESPACES } from './templateTagRefs.js';
import {
  findDerivedTemplates,
  normalizeOverlay,
  synthesizeTemplateContent,
} from './templateOverlay.js';
import { findProfilesUsingTemplate } from './templateDocument.js';

function asObject(value) {
  return value && typeof value === 'object' && !Array.isArray(value) ? value : null;
}

function trimTag(value) {
  return typeof value === 'string' ? value.trim() : '';
}

function walkRules(rules, visitor) {
  if (!Array.isArray(rules)) return;
  rules.forEach((rule, idx) => {
    const ruleObj = asObject(rule);
    if (!ruleObj) return;
    visitor(ruleObj, idx, true);
    if (ruleObj.type === 'logical' && Array.isArray(ruleObj.rules)) {
      walkSubRules(ruleObj.rules, idx, visitor);
    }
  });
}

function walkSubRules(rules, topIdx, visitor) {
  if (!Array.isArray(rules)) return;
  for (const rule of rules) {
    const ruleObj = asObject(rule);
    if (!ruleObj) continue;
    visitor(ruleObj, topIdx, false);
    if (ruleObj.type === 'logical' && Array.isArray(ruleObj.rules)) {
      walkSubRules(ruleObj.rules, topIdx, visitor);
    }
  }
}

function readDomainResolverTag(val) {
  if (typeof val === 'string') return val.trim();
  const obj = asObject(val);
  if (obj && typeof obj.server === 'string') return obj.server.trim();
  return '';
}

function replaceDomainResolverTag(container, key, oldTag, nextTag) {
  if (!container || !Object.hasOwn(container, key)) return false;
  const val = container[key];
  if (typeof val === 'string') {
    if (val.trim() === oldTag) {
      container[key] = nextTag;
      return true;
    }
    return false;
  }
  const obj = asObject(val);
  if (obj && typeof obj.server === 'string' && obj.server.trim() === oldTag) {
    obj.server = nextTag;
    return true;
  }
  return false;
}

function hasStringOrArrayTag(raw, targetTag) {
  if (typeof raw === 'string') return raw.trim() === targetTag;
  if (Array.isArray(raw)) {
    return raw.some((item) => typeof item === 'string' && item.trim() === targetTag);
  }
  return false;
}

function replaceStringOrArrayTag(container, key, oldTag, nextTag) {
  if (!container || !Object.hasOwn(container, key)) return false;
  const raw = container[key];
  if (typeof raw === 'string') {
    if (raw.trim() === oldTag) {
      container[key] = nextTag;
      return true;
    }
    return false;
  }
  if (Array.isArray(raw)) {
    let changed = false;
    container[key] = raw.map((item) => {
      if (typeof item === 'string' && item.trim() === oldTag) {
        changed = true;
        return nextTag;
      }
      return item;
    });
    return changed;
  }
  return false;
}

function visitRuleBucket(
  rules,
  labelPrefix,
  visit,
  { field = '', resolveOnly = false, topServer = false },
) {
  if (!Array.isArray(rules)) return;
  rules.forEach((topRule, idx) => {
    if (!asObject(topRule)) return;
    if (topServer) {
      visit({
        label: `${labelPrefix}第 ${idx + 1} 条规则`,
        matches: (tag) => (!resolveOnly || topRule.action === 'resolve') && topRule.server === tag,
        replace: (oldTag, nextTag) => {
          if ((!resolveOnly || topRule.action === 'resolve') && topRule.server === oldTag) {
            topRule.server = nextTag;
            return true;
          }
          return false;
        },
      });
      return;
    }
    const nodes = [];
    walkRules([topRule], (node) => nodes.push(node));
    visit({
      label: `${labelPrefix}第 ${idx + 1} 条规则`,
      matches: (tag) =>
        (field === 'outbound' && topRule.outbound === tag) ||
        nodes.some((node) =>
          hasStringOrArrayTag(node[field === 'outbound' ? 'preferred_by' : field], tag),
        ),
      replace: (oldTag, nextTag) => {
        let changed = false;
        if (
          field === 'outbound' &&
          typeof topRule.outbound === 'string' &&
          topRule.outbound === oldTag
        ) {
          topRule.outbound = nextTag;
          changed = true;
        }
        const subKey = field === 'outbound' ? 'preferred_by' : field;
        for (const node of nodes) {
          if (replaceStringOrArrayTag(node, subKey, oldTag, nextTag)) changed = true;
        }
        return changed;
      },
    });
  });
}

function isOutboundShadowed(overlay, section, targetTag) {
  const modules = asObject(overlay?.modules);
  if (!modules) return false;
  if (section === 'endpoints' && Object.hasOwn(modules, 'endpoints')) {
    return true;
  }
  return (
    Array.isArray(modules.endpoints) &&
    modules.endpoints.some((ep) => trimTag(ep?.tag) === targetTag)
  );
}

function isDnsServerShadowedByAdd(overlay, targetTag) {
  const add = overlay?.dns?.servers?.add;
  return Array.isArray(add) && add.some((srv) => trimTag(srv?.tag) === targetTag);
}

function isInboundShadowed(overlay) {
  const modules = asObject(overlay?.modules);
  return Boolean(modules && Object.hasOwn(modules, 'inbounds'));
}

function visitOverlayTagReferences(overlay, namespace, targetTag, visit, { section = '' } = {}) {
  const ov = asObject(overlay);
  if (!ov) return;
  const modules = asObject(ov.modules);
  const route = asObject(ov.route);
  const dns = asObject(ov.dns);

  if (namespace === TAG_NAMESPACES.OUTBOUND) {
    visitRuleBucket(route?.rules?.suppress, '路由屏蔽规则', visit, { field: 'outbound' });
    if (isOutboundShadowed(ov, section, targetTag)) return;

    for (const ep of Array.isArray(modules?.endpoints) ? modules.endpoints : []) {
      if (!asObject(ep)) continue;
      visit({
        label: `端点覆写「${ep.tag || '未命名'}」出站链路`,
        matches: (tag) => ep.detour === tag,
        replace: (oldTag, nextTag) => {
          if (ep.detour === oldTag) {
            ep.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    if (asObject(modules?.experimental?.clash_api)) {
      visit({
        label: 'Clash API 下载出站覆写',
        matches: (tag) => modules.experimental.clash_api.external_ui_download_detour === tag,
        replace: (oldTag, nextTag) => {
          if (modules.experimental.clash_api.external_ui_download_detour === oldTag) {
            modules.experimental.clash_api.external_ui_download_detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    if (asObject(modules?.ntp)) {
      visit({
        label: 'NTP 出站链路覆写',
        matches: (tag) => modules.ntp.detour === tag,
        replace: (oldTag, nextTag) => {
          if (modules.ntp.detour === oldTag) {
            modules.ntp.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    for (const svc of Array.isArray(modules?.services) ? modules.services : []) {
      if (!asObject(svc)) continue;
      visit({
        label: `服务覆写「${svc.tag || '未命名'}」出站链路`,
        matches: (tag) => svc.detour === tag,
        replace: (oldTag, nextTag) => {
          if (svc.detour === oldTag) {
            svc.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    if (asObject(route?.scalars)) {
      visit({
        label: '路由兜底出站覆写 (route.scalars.final)',
        matches: (tag) => route.scalars.final === tag,
        replace: (oldTag, nextTag) => {
          if (route.scalars.final === oldTag) {
            route.scalars.final = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    visitRuleBucket(route?.rules?.prepend, '路由前置规则', visit, { field: 'outbound' });
    visitRuleBucket(route?.rules?.append, '路由追加规则', visit, { field: 'outbound' });

    if (asObject(dns?.servers?.patch)) {
      for (const [srvTag, patchObj] of Object.entries(dns.servers.patch)) {
        if (!asObject(patchObj)) continue;
        visit({
          label: `DNS 局部变体「${srvTag}」出站链路`,
          matches: (tag) => patchObj.detour === tag,
          replace: (oldTag, nextTag) => {
            if (patchObj.detour === oldTag) {
              patchObj.detour = nextTag;
              return true;
            }
            return false;
          },
        });
      }
    }

    for (const srv of Array.isArray(dns?.servers?.add) ? dns.servers.add : []) {
      if (!asObject(srv)) continue;
      visit({
        label: `新增 DNS「${srv.tag || '未命名'}」出站链路`,
        matches: (tag) => srv.detour === tag,
        replace: (oldTag, nextTag) => {
          if (srv.detour === oldTag) {
            srv.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }
    return;
  }

  if (namespace === TAG_NAMESPACES.DNS_SERVER) {
    const dnsServers = asObject(dns?.servers);
    if (Array.isArray(dnsServers?.suppress)) {
      visit({
        label: 'DNS 服务器屏蔽列表 (suppress)',
        matches: (tag) => dnsServers.suppress.includes(tag),
        replace: (oldTag, nextTag) => {
          let changed = false;
          const seen = new Set();
          const next = [];
          for (const item of dnsServers.suppress) {
            const mapped = item === oldTag ? nextTag : item;
            if (item === oldTag) changed = true;
            if (!seen.has(mapped)) {
              seen.add(mapped);
              next.push(mapped);
            }
          }
          if (changed) dnsServers.suppress = next;
          return changed;
        },
      });
    }

    if (asObject(dnsServers?.patch)) {
      const patchMap = dnsServers.patch;
      visit({
        label: 'DNS 服务器局部覆写键名 (patch)',
        matches: (tag) => Object.hasOwn(patchMap, tag),
        replace: (oldTag, nextTag) => {
          if (!Object.hasOwn(patchMap, oldTag)) return false;
          if (!Object.hasOwn(patchMap, nextTag)) {
            patchMap[nextTag] = patchMap[oldTag];
          }
          delete patchMap[oldTag];
          return true;
        },
      });
    }

    visitRuleBucket(route?.rules?.suppress, '路由 resolve 屏蔽规则', visit, {
      resolveOnly: true,
      topServer: true,
    });
    visitRuleBucket(dns?.rules?.suppress, 'DNS 屏蔽规则', visit, { topServer: true });

    if (isDnsServerShadowedByAdd(ov, targetTag)) return;

    if (asObject(dnsServers?.patch)) {
      for (const [srvTag, patchObj] of Object.entries(dnsServers.patch)) {
        if (!asObject(patchObj)) continue;
        visit({
          label: `DNS 局部变体「${srvTag}」解析器`,
          matches: (tag) =>
            srvTag !== tag && readDomainResolverTag(patchObj.domain_resolver) === tag,
          replace: (oldTag, nextTag) => {
            if (srvTag === oldTag) return false;
            return replaceDomainResolverTag(patchObj, 'domain_resolver', oldTag, nextTag);
          },
        });
      }
    }

    for (const srv of Array.isArray(dnsServers?.add) ? dnsServers.add : []) {
      if (!asObject(srv)) continue;
      visit({
        label: `新增 DNS「${srv.tag || '未命名'}」解析器`,
        matches: (tag) => srv.tag !== tag && readDomainResolverTag(srv.domain_resolver) === tag,
        replace: (oldTag, nextTag) => {
          if (srv.tag === oldTag) return false;
          return replaceDomainResolverTag(srv, 'domain_resolver', oldTag, nextTag);
        },
      });
    }

    if (asObject(dns?.scalars)) {
      visit({
        label: '默认 DNS 覆写 (dns.scalars.final)',
        matches: (tag) => dns.scalars.final === tag,
        replace: (oldTag, nextTag) => {
          if (dns.scalars.final === oldTag) {
            dns.scalars.final = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    if (asObject(route?.scalars)) {
      visit({
        label: '路由默认域名解析器覆写',
        matches: (tag) => readDomainResolverTag(route.scalars.default_domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(route.scalars, 'default_domain_resolver', oldTag, nextTag),
      });
    }

    for (const ep of Array.isArray(modules?.endpoints) ? modules.endpoints : []) {
      if (!asObject(ep)) continue;
      visit({
        label: `端点覆写「${ep.tag || '未命名'}」域名解析器`,
        matches: (tag) => readDomainResolverTag(ep.domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(ep, 'domain_resolver', oldTag, nextTag),
      });
    }

    if (asObject(modules?.ntp)) {
      visit({
        label: 'NTP 域名解析器覆写',
        matches: (tag) => readDomainResolverTag(modules.ntp.domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(modules.ntp, 'domain_resolver', oldTag, nextTag),
      });
    }

    for (const svc of Array.isArray(modules?.services) ? modules.services : []) {
      if (!asObject(svc)) continue;
      visit({
        label: `服务覆写「${svc.tag || '未命名'}」域名解析器`,
        matches: (tag) => readDomainResolverTag(svc.domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(svc, 'domain_resolver', oldTag, nextTag),
      });
    }

    visitRuleBucket(route?.rules?.prepend, '路由 resolve 前置规则', visit, {
      resolveOnly: true,
      topServer: true,
    });
    visitRuleBucket(route?.rules?.append, '路由 resolve 追加规则', visit, {
      resolveOnly: true,
      topServer: true,
    });
    visitRuleBucket(dns?.rules?.prepend, 'DNS 前置规则', visit, { topServer: true });
    visitRuleBucket(dns?.rules?.append, 'DNS 追加规则', visit, { topServer: true });
    return;
  }

  if (namespace === TAG_NAMESPACES.INBOUND) {
    visitRuleBucket(route?.rules?.suppress, '路由屏蔽规则', visit, { field: 'inbound' });
    visitRuleBucket(dns?.rules?.suppress, 'DNS 屏蔽规则', visit, { field: 'inbound' });
    if (isInboundShadowed(ov)) return;
    visitRuleBucket(route?.rules?.prepend, '路由前置规则', visit, { field: 'inbound' });
    visitRuleBucket(route?.rules?.append, '路由追加规则', visit, { field: 'inbound' });
    visitRuleBucket(dns?.rules?.prepend, 'DNS 前置规则', visit, { field: 'inbound' });
    visitRuleBucket(dns?.rules?.append, 'DNS 追加规则', visit, { field: 'inbound' });
    return;
  }

  if (namespace === TAG_NAMESPACES.RULE_SET) {
    visitRuleBucket(route?.rules?.prepend, '路由前置规则', visit, { field: 'rule_set' });
    visitRuleBucket(route?.rules?.append, '路由追加规则', visit, { field: 'rule_set' });
    visitRuleBucket(route?.rules?.suppress, '路由屏蔽规则', visit, { field: 'rule_set' });
    visitRuleBucket(dns?.rules?.prepend, 'DNS 前置规则', visit, { field: 'rule_set' });
    visitRuleBucket(dns?.rules?.append, 'DNS 追加规则', visit, { field: 'rule_set' });
    visitRuleBucket(dns?.rules?.suppress, 'DNS 屏蔽规则', visit, { field: 'rule_set' });
  }
}

export function findOverlayTagReferences(overlay, namespace, targetTag, options = {}) {
  const tag = trimTag(targetTag);
  if (!tag || !asObject(overlay)) return [];
  const refs = [];
  visitOverlayTagReferences(
    overlay,
    namespace,
    tag,
    (slot) => {
      if (slot.matches(tag)) refs.push(slot.label);
    },
    options,
  );
  return refs;
}

export function rewriteOverlayTagReferences(overlay, namespace, oldTag, nextTag, options = {}) {
  const from = trimTag(oldTag);
  const to = trimTag(nextTag);
  const normalized = normalizeOverlay(overlay);
  if (!from || !to || from === to) {
    return { overlay: normalized, updatedCount: 0, updatedLabels: [] };
  }
  const next = cloneJson(normalized);
  const updatedLabels = [];
  visitOverlayTagReferences(
    next,
    namespace,
    from,
    (slot) => {
      if (slot.replace(from, to)) {
        updatedLabels.push(slot.label);
      }
    },
    options,
  );
  return {
    overlay: normalizeOverlay(next),
    updatedCount: updatedLabels.length,
    updatedLabels,
  };
}

export function planDerivedOverlayCascade({
  nextBaseContent,
  derivedTemplates = [],
  namespace,
  section = '',
  oldTag,
  nextTag,
}) {
  const affectedChildren = [];
  const resynthesizedById = new Map();
  for (const child of Array.isArray(derivedTemplates) ? derivedTemplates : []) {
    if (!child?.id) continue;
    const rewritten = rewriteOverlayTagReferences(child.overlay, namespace, oldTag, nextTag, {
      section,
    });
    const content = synthesizeTemplateContent(nextBaseContent, rewritten.overlay);
    resynthesizedById.set(child.id, {
      overlayChanged: rewritten.updatedCount > 0,
      overlay: rewritten.overlay,
      content,
    });
    if (rewritten.updatedCount > 0) {
      affectedChildren.push({
        id: child.id,
        name: child.name || child.id,
        updatedCount: rewritten.updatedCount,
        updatedLabels: rewritten.updatedLabels,
        overlay: rewritten.overlay,
        content,
      });
    }
  }
  return { affectedChildren, resynthesizedById };
}

export function formatRenameNotice({ oldTag, nextTag, baseUpdatedCount = 0, derivedUpdates = [] }) {
  const children = Array.isArray(derivedUpdates) ? derivedUpdates : [];
  const totalDerivedRefs = children.reduce((sum, item) => sum + (item.updatedCount || 0), 0);
  if (baseUpdatedCount <= 0 && totalDerivedRefs <= 0) return '';
  if (children.length === 0) {
    return `已将「${oldTag}」重命名为「${nextTag}」，同步更新 ${baseUpdatedCount} 处引用`;
  }
  const names = children.map((item) => `「${item.name || item.id}」`).join('、');
  const basePart = baseUpdatedCount > 0 ? `同步更新 ${baseUpdatedCount} 处引用，并` : '';
  return `已将「${oldTag}」重命名为「${nextTag}」，${basePart}联动更新 ${children.length} 个派生模板（${names}）共 ${totalDerivedRefs} 处引用`;
}

export function buildTemplateDeleteConfirmOptions({ id, name, templates = [], profiles = [] }) {
  const derivedTemplates = findDerivedTemplates(id, templates);
  const boundProfiles = findProfilesUsingTemplate(id, profiles);
  let impacts = null;
  if (derivedTemplates.length > 0 && boundProfiles.length > 0) {
    impacts = {
      title: `存在 ${derivedTemplates.length} 个派生模板继承与 ${boundProfiles.length} 个订阅引用`,
      items: [
        ...derivedTemplates.map((tpl) => `派生模板：${tpl.name || tpl.id}`),
        ...boundProfiles.map((prof) => `订阅：${prof.name || prof.id}`),
      ],
      warning: '请先将派生模板脱离继承或删除，并解除订阅引用后再删除此模板。',
    };
  } else if (derivedTemplates.length > 0) {
    impacts = {
      title: `正被以下 ${derivedTemplates.length} 个派生模板继承`,
      items: derivedTemplates.map((tpl) => `派生模板：${tpl.name || tpl.id}`),
      warning: '该基础模板正被派生模板继承，服务器将阻止删除。请先脱离继承或删除派生模板。',
    };
  } else if (boundProfiles.length > 0) {
    impacts = {
      title: `被以下 ${boundProfiles.length} 个订阅引用`,
      items: boundProfiles.map((prof) => prof.name),
      warning: '删除后这些订阅将失去模板配置！',
    };
  }
  return {
    title: '删除配置模板',
    message: `确定删除配置模板「${name || '此模板'}」吗？此操作不可撤销。`,
    impacts,
    tone: 'danger',
    confirmText: '删除',
  };
}
