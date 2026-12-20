import { cloneJson } from './jsonUtils.js';

export const TAG_NAMESPACES = {
  OUTBOUND: 'outbound',
  DNS_SERVER: 'dns_server',
  INBOUND: 'inbound',
  RULE_SET: 'rule_set',
};

function asObject(value) {
  return value && typeof value === 'object' && !Array.isArray(value) ? value : null;
}

function trimTag(value) {
  return typeof value === 'string' ? value.trim() : '';
}

function readTagTokens(raw) {
  const items = Array.isArray(raw) ? raw : typeof raw === 'string' ? [raw] : [];
  const tags = [];
  for (const item of items) {
    const tag = trimTag(item);
    if (tag) tags.push(tag);
  }
  return tags;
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

function getSectionArray(content, section) {
  if (!asObject(content)) return null;
  if (section === 'dns.servers') {
    return Array.isArray(content.dns?.servers) ? content.dns.servers : null;
  }
  return Array.isArray(content[section]) ? content[section] : null;
}

function namespaceEntries(content, namespace) {
  const entries = [];
  if (!asObject(content)) return entries;

  const pushList = (section, list) => {
    if (!Array.isArray(list)) return;
    list.forEach((item, index) => {
      const tag = trimTag(item?.tag);
      if (tag) entries.push({ section, index, tag });
    });
  };

  if (namespace === TAG_NAMESPACES.OUTBOUND) {
    pushList('node_groups', content.node_groups);
    pushList('policy_groups', content.policy_groups);
    pushList('endpoints', content.endpoints);
  } else if (namespace === TAG_NAMESPACES.DNS_SERVER) {
    pushList('dns.servers', content.dns?.servers);
  } else if (namespace === TAG_NAMESPACES.INBOUND) {
    pushList('inbounds', content.inbounds);
  } else if (namespace === TAG_NAMESPACES.RULE_SET) {
    const sets = Array.isArray(content.rule_sets) ? content.rule_sets : [];
    sets.forEach((item, index) => {
      for (const tag of readTagTokens(item?.tag)) {
        entries.push({ section: 'rule_sets', index, tag });
      }
    });
  }

  return entries;
}

export function collectNamespaceTags(content, namespace, exclude = null) {
  const tags = new Set();
  for (const entry of namespaceEntries(content, namespace)) {
    if (exclude && entry.section === exclude.section && entry.index === exclude.index) {
      continue;
    }
    tags.add(entry.tag);
  }
  return tags;
}

export function countNamespaceTag(content, namespace, targetTag) {
  const needle = trimTag(targetTag);
  if (!needle) return 0;
  let count = 0;
  for (const entry of namespaceEntries(content, namespace)) {
    if (entry.tag === needle) count += 1;
  }
  return count;
}

export function nextUniqueNamespaceTag(content, namespace, prefix, start = 1) {
  const occupied = collectNamespaceTags(content, namespace);
  let seq = Math.max(1, start);
  while (occupied.has(`${prefix}${seq}`)) {
    seq += 1;
  }
  return `${prefix}${seq}`;
}

export function validateTagValue(content, { namespace, section = '', index = -1, nextTag }) {
  const trimmed = trimTag(nextTag);
  if (!trimmed) {
    return { ok: false, reason: 'empty', error: '标签不能为空', nextTag: '' };
  }
  const exclude = section && index >= 0 ? { section, index } : null;
  const occupied = collectNamespaceTags(content, namespace, exclude);
  if (occupied.has(trimmed)) {
    return {
      ok: false,
      reason: 'conflict',
      error: `标签「${trimmed}」已存在`,
      nextTag: trimmed,
    };
  }
  return { ok: true, reason: '', error: '', nextTag: trimmed };
}

function currentEntityTag(content, section, index) {
  const list = getSectionArray(content, section);
  if (!list || index < 0 || index >= list.length) return '';
  const item = asObject(list[index]);
  if (!item) return '';
  if (section === 'rule_sets') {
    if (typeof item.tag === 'string') return item.tag.trim();
    const listTags = readTagTokens(item.tag);
    return listTags[0] || '';
  }
  return trimTag(item.tag);
}

export function validateTagRename(content, { namespace, section, index, nextTag }) {
  const oldTag = currentEntityTag(content, section, index);
  const trimmed = trimTag(nextTag);
  if (!trimmed) {
    return {
      ok: false,
      unchanged: false,
      reason: 'empty',
      oldTag,
      nextTag: '',
      error: '标签不能为空',
    };
  }
  if (trimmed === oldTag) {
    return {
      ok: true,
      unchanged: true,
      reason: '',
      oldTag,
      nextTag: trimmed,
      error: '',
    };
  }
  const check = validateTagValue(content, { namespace, section, index, nextTag: trimmed });
  return {
    ...check,
    unchanged: false,
    oldTag,
  };
}

/**
 * Single semantic reference graph for all four tag namespaces.
 * Each visited slot exposes `{ label, matches(tag), replace(oldTag, nextTag) }`.
 */
function visitTagReferences(content, namespace, visit) {
  if (!asObject(content)) return;

  if (namespace === TAG_NAMESPACES.OUTBOUND) {
    const policyGroups = Array.isArray(content.policy_groups) ? content.policy_groups : [];
    for (const pg of policyGroups) {
      if (!asObject(pg)) continue;
      visit({
        label: `出站策略组「${pg.tag || '未命名策略组'}」`,
        matches: (tag) =>
          (Array.isArray(pg.outbounds) && pg.outbounds.includes(tag)) || pg.default === tag,
        replace: (oldTag, nextTag) => {
          let changed = false;
          if (Array.isArray(pg.outbounds)) {
            pg.outbounds = pg.outbounds.map((item) => {
              if (item === oldTag) {
                changed = true;
                return nextTag;
              }
              return item;
            });
          }
          if (typeof pg.default === 'string' && pg.default === oldTag) {
            pg.default = nextTag;
            changed = true;
          }
          return changed;
        },
      });
    }

    const routeRules = Array.isArray(content.route?.rules) ? content.route.rules : [];
    routeRules.forEach((topRule, idx) => {
      if (!asObject(topRule)) return;
      const nodes = [];
      walkRules([topRule], (node) => nodes.push(node));
      visit({
        label: `第 ${idx + 1} 条分流规则`,
        matches: (tag) =>
          topRule.outbound === tag ||
          nodes.some((node) => hasStringOrArrayTag(node.preferred_by, tag)),
        replace: (oldTag, nextTag) => {
          let changed = false;
          if (typeof topRule.outbound === 'string' && topRule.outbound === oldTag) {
            topRule.outbound = nextTag;
            changed = true;
          }
          for (const node of nodes) {
            if (replaceStringOrArrayTag(node, 'preferred_by', oldTag, nextTag)) {
              changed = true;
            }
          }
          return changed;
        },
      });
    });

    if (asObject(content.route)) {
      visit({
        label: '路由兜底默认出站 (route.final)',
        matches: (tag) => content.route.final === tag,
        replace: (oldTag, nextTag) => {
          if (content.route.final === oldTag) {
            content.route.final = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    const dnsServers = Array.isArray(content.dns?.servers) ? content.dns.servers : [];
    for (const server of dnsServers) {
      if (!asObject(server)) continue;
      visit({
        label: `DNS 服务器「${server.tag || '未命名'}」的出站链路`,
        matches: (tag) => server.detour === tag,
        replace: (oldTag, nextTag) => {
          if (server.detour === oldTag) {
            server.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    const ruleSourcesList = Array.isArray(content.rule_sets) ? content.rule_sets : [];
    ruleSourcesList.forEach((rs, idx) => {
      if (!asObject(rs)) return;
      const firstTag = readTagTokens(rs.tag)[0] || `第 ${idx + 1} 个规则源`;
      visit({
        label: `规则源「${rs.name || firstTag}」下载出站`,
        matches: (tag) => rs.http_client?.detour === tag,
        replace: (oldTag, nextTag) => {
          if (asObject(rs.http_client) && rs.http_client.detour === oldTag) {
            rs.http_client.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    });

    const endpoints = Array.isArray(content.endpoints) ? content.endpoints : [];
    for (const ep of endpoints) {
      if (!asObject(ep)) continue;
      visit({
        label: `端点「${ep.tag || '未命名'}」的出站链路`,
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

    if (asObject(content.experimental?.clash_api)) {
      visit({
        label: 'Clash API 面板下载出站 (external_ui_download_detour)',
        matches: (tag) => content.experimental.clash_api.external_ui_download_detour === tag,
        replace: (oldTag, nextTag) => {
          if (content.experimental.clash_api.external_ui_download_detour === oldTag) {
            content.experimental.clash_api.external_ui_download_detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    if (asObject(content.ntp)) {
      visit({
        label: 'NTP 出站链路 (ntp.detour)',
        matches: (tag) => content.ntp.detour === tag,
        replace: (oldTag, nextTag) => {
          if (content.ntp.detour === oldTag) {
            content.ntp.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    const services = Array.isArray(content.services) ? content.services : [];
    services.forEach((svc, idx) => {
      if (!asObject(svc)) return;
      visit({
        label: `服务「${svc.tag || `第 ${idx + 1} 项`}」的出站链路`,
        matches: (tag) => svc.detour === tag,
        replace: (oldTag, nextTag) => {
          if (svc.detour === oldTag) {
            svc.detour = nextTag;
            return true;
          }
          return false;
        },
      });
    });
    return;
  }

  if (namespace === TAG_NAMESPACES.DNS_SERVER) {
    if (asObject(content.dns)) {
      visit({
        label: '默认 DNS (dns.final)',
        matches: (tag) => content.dns.final === tag,
        replace: (oldTag, nextTag) => {
          if (content.dns.final === oldTag) {
            content.dns.final = nextTag;
            return true;
          }
          return false;
        },
      });
    }

    const dnsRules = Array.isArray(content.dns?.rules) ? content.dns.rules : [];
    dnsRules.forEach((rule, idx) => {
      if (!asObject(rule)) return;
      visit({
        label: `第 ${idx + 1} 条 DNS 规则`,
        matches: (tag) => rule.server === tag,
        replace: (oldTag, nextTag) => {
          if (rule.server === oldTag) {
            rule.server = nextTag;
            return true;
          }
          return false;
        },
      });
    });

    const dnsServers = Array.isArray(content.dns?.servers) ? content.dns.servers : [];
    for (const server of dnsServers) {
      if (!asObject(server)) continue;
      visit({
        label: `DNS 服务器「${server.tag || '未命名'}」的上游解析器`,
        matches: (tag) =>
          server.tag !== tag && readDomainResolverTag(server.domain_resolver) === tag,
        replace: (oldTag, nextTag) => {
          if (server.tag === oldTag) return false;
          return replaceDomainResolverTag(server, 'domain_resolver', oldTag, nextTag);
        },
      });
    }

    if (asObject(content.route)) {
      visit({
        label: '路由默认域名解析器 (default_domain_resolver)',
        matches: (tag) => readDomainResolverTag(content.route.default_domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(content.route, 'default_domain_resolver', oldTag, nextTag),
      });
    }

    const routeRules = Array.isArray(content.route?.rules) ? content.route.rules : [];
    routeRules.forEach((rule, idx) => {
      if (!asObject(rule)) return;
      visit({
        label: `第 ${idx + 1} 条路由分流规则 (resolve)`,
        matches: (tag) => rule.action === 'resolve' && rule.server === tag,
        replace: (oldTag, nextTag) => {
          if (rule.action === 'resolve' && rule.server === oldTag) {
            rule.server = nextTag;
            return true;
          }
          return false;
        },
      });
    });

    if (asObject(content.ntp)) {
      visit({
        label: 'NTP 域名解析器 (ntp.domain_resolver)',
        matches: (tag) => readDomainResolverTag(content.ntp.domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(content.ntp, 'domain_resolver', oldTag, nextTag),
      });
    }

    const endpoints = Array.isArray(content.endpoints) ? content.endpoints : [];
    for (const ep of endpoints) {
      if (!asObject(ep)) continue;
      visit({
        label: `端点「${ep.tag || '未命名'}」的域名解析器`,
        matches: (tag) => readDomainResolverTag(ep.domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(ep, 'domain_resolver', oldTag, nextTag),
      });
    }

    const services = Array.isArray(content.services) ? content.services : [];
    services.forEach((svc, idx) => {
      if (!asObject(svc)) return;
      visit({
        label: `服务「${svc.tag || `第 ${idx + 1} 项`}」的域名解析器`,
        matches: (tag) => readDomainResolverTag(svc.domain_resolver) === tag,
        replace: (oldTag, nextTag) =>
          replaceDomainResolverTag(svc, 'domain_resolver', oldTag, nextTag),
      });
    });
    return;
  }

  if (namespace === TAG_NAMESPACES.INBOUND) {
    const routeRules = Array.isArray(content.route?.rules) ? content.route.rules : [];
    routeRules.forEach((topRule, idx) => {
      if (!asObject(topRule)) return;
      const nodes = [];
      walkRules([topRule], (node) => nodes.push(node));
      visit({
        label: `第 ${idx + 1} 条分流规则`,
        matches: (tag) => nodes.some((node) => hasStringOrArrayTag(node.inbound, tag)),
        replace: (oldTag, nextTag) => {
          let changed = false;
          for (const node of nodes) {
            if (replaceStringOrArrayTag(node, 'inbound', oldTag, nextTag)) changed = true;
          }
          return changed;
        },
      });
    });

    const dnsRules = Array.isArray(content.dns?.rules) ? content.dns.rules : [];
    dnsRules.forEach((topRule, idx) => {
      if (!asObject(topRule)) return;
      const nodes = [];
      walkRules([topRule], (node) => nodes.push(node));
      visit({
        label: `第 ${idx + 1} 条 DNS 规则`,
        matches: (tag) => nodes.some((node) => hasStringOrArrayTag(node.inbound, tag)),
        replace: (oldTag, nextTag) => {
          let changed = false;
          for (const node of nodes) {
            if (replaceStringOrArrayTag(node, 'inbound', oldTag, nextTag)) changed = true;
          }
          return changed;
        },
      });
    });
    return;
  }

  if (namespace === TAG_NAMESPACES.RULE_SET) {
    const routeRules = Array.isArray(content.route?.rules) ? content.route.rules : [];
    routeRules.forEach((topRule, idx) => {
      if (!asObject(topRule)) return;
      const nodes = [];
      walkRules([topRule], (node) => nodes.push(node));
      visit({
        label: `第 ${idx + 1} 条路由规则`,
        matches: (tag) => nodes.some((node) => hasStringOrArrayTag(node.rule_set, tag)),
        replace: (oldTag, nextTag) => {
          let changed = false;
          for (const node of nodes) {
            if (replaceStringOrArrayTag(node, 'rule_set', oldTag, nextTag)) changed = true;
          }
          return changed;
        },
      });
    });

    const dnsRules = Array.isArray(content.dns?.rules) ? content.dns.rules : [];
    dnsRules.forEach((topRule, idx) => {
      if (!asObject(topRule)) return;
      const nodes = [];
      walkRules([topRule], (node) => nodes.push(node));
      visit({
        label: `第 ${idx + 1} 条 DNS 规则`,
        matches: (tag) => nodes.some((node) => hasStringOrArrayTag(node.rule_set, tag)),
        replace: (oldTag, nextTag) => {
          let changed = false;
          for (const node of nodes) {
            if (replaceStringOrArrayTag(node, 'rule_set', oldTag, nextTag)) changed = true;
          }
          return changed;
        },
      });
    });
  }
}

export function findTagReferences(content, namespace, targetTag) {
  const tag = trimTag(targetTag);
  if (!tag || !asObject(content)) return [];
  const refs = [];
  visitTagReferences(content, namespace, (slot) => {
    if (slot.matches(tag)) {
      refs.push(slot.label);
    }
  });
  return refs;
}

export function rewriteTagReferences(content, namespace, oldTag, nextTag) {
  const from = trimTag(oldTag);
  const to = trimTag(nextTag);
  if (!asObject(content) || !from || !to || from === to) {
    return { content, updatedCount: 0, updatedLabels: [] };
  }
  const next = cloneJson(content);
  const updatedLabels = [];
  visitTagReferences(next, namespace, (slot) => {
    if (slot.replace(from, to)) {
      updatedLabels.push(slot.label);
    }
  });
  return {
    content: next,
    updatedCount: updatedLabels.length,
    updatedLabels,
  };
}

export function renameTemplateTag(content, { namespace, section, index, nextTag }) {
  if (!asObject(content)) {
    return {
      ok: false,
      changed: false,
      content,
      oldTag: '',
      nextTag: '',
      updatedCount: 0,
      updatedLabels: [],
      error: '模板内容无效',
    };
  }
  const list = getSectionArray(content, section);
  if (!list || index < 0 || index >= list.length || !asObject(list[index])) {
    return {
      ok: false,
      changed: false,
      content,
      oldTag: '',
      nextTag: '',
      updatedCount: 0,
      updatedLabels: [],
      error: '目标项不存在',
    };
  }
  if (section === 'rule_sets') {
    const type = list[index].type || 'remote';
    if (type !== 'local' && type !== 'inline') {
      return {
        ok: false,
        changed: false,
        content,
        oldTag: '',
        nextTag: '',
        updatedCount: 0,
        updatedLabels: [],
        error: '仅支持 local 或 inline 规则集的单 Tag 联动重命名',
      };
    }
  }

  const check = validateTagRename(content, { namespace, section, index, nextTag });
  if (!check.ok) {
    return {
      ok: false,
      changed: false,
      content,
      oldTag: check.oldTag,
      nextTag: check.nextTag,
      updatedCount: 0,
      updatedLabels: [],
      error: check.error,
    };
  }
  if (check.unchanged) {
    return {
      ok: true,
      changed: false,
      content,
      oldTag: check.oldTag,
      nextTag: check.nextTag,
      updatedCount: 0,
      updatedLabels: [],
      error: '',
    };
  }

  const oldTagOccurrences = countNamespaceTag(content, namespace, check.oldTag);
  const next = cloneJson(content);
  const nextList = getSectionArray(next, section);
  nextList[index].tag = check.nextTag;

  const updatedLabels = [];
  if (check.oldTag && oldTagOccurrences === 1) {
    visitTagReferences(next, namespace, (slot) => {
      if (slot.replace(check.oldTag, check.nextTag)) {
        updatedLabels.push(slot.label);
      }
    });
  }

  return {
    ok: true,
    changed: true,
    content: next,
    oldTag: check.oldTag,
    nextTag: check.nextTag,
    oldTagOccurrences,
    updatedCount: updatedLabels.length,
    updatedLabels,
    error: '',
  };
}
