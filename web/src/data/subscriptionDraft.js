// Local draft for one subscription. The published link stays unchanged until save.

export function viewOf(subscription) {
  return {
    name: subscription?.name ?? '',
    description: subscription?.description ?? '',
    templateId: subscription?.templateId ?? '',
    sourceIds: [...(subscription?.sourceIds ?? [])],
  };
}

export function sameView(left, right) {
  return JSON.stringify(viewOf(left)) === JSON.stringify(viewOf(right));
}

export function emptyDraft() {
  return viewOf({});
}

export function isDirty(draft, published) {
  if (!draft) return false;
  if (!published) return true;
  return !sameView(draft, published);
}

export function preselect(templates, sources) {
  return {
    templateId: templates?.length === 1 ? templates[0].id : '',
    sourceIds: sources?.length === 1 ? [sources[0].id] : [],
  };
}

export function createDraft(templates, sources) {
  const picked = preselect(templates, sources);
  return {
    name: '新订阅',
    description: '',
    templateId: picked.templateId,
    sourceIds: picked.sourceIds,
  };
}

export function saveBlocker(draft) {
  if (!String(draft?.name ?? '').trim()) return '填写名称后才能保存';
  if (!draft?.templateId) return '选择一份配置模板后才能保存';
  if (!draft?.sourceIds?.length) return '至少选择一个节点源后才能保存';
  return '';
}

export function canSave(draft, published) {
  return isDirty(draft, published) && !saveBlocker(draft);
}

export function unsavedKind({
  subscription = false,
  template = false,
  source = false,
  gateway = false,
} = {}) {
  if (gateway) {
    const parts = [];
    if (subscription) parts.push('subscription');
    if (template) parts.push('template');
    if (source) parts.push('source');
    parts.push('gateway');
    return parts.join('+');
  }
  if (subscription && template && source) return 'all';
  if (subscription && template) return 'both';
  if (subscription && source) return 'subscription+source';
  if (template && source) return 'template+source';
  if (subscription) return 'subscription';
  if (template) return 'template';
  if (source) return 'source';
  return 'none';
}

/**
 * @param {string} scope
 * @param {Record<string, any>} [flags]
 */
export function resolvePendingKind(scope, flags = {}) {
  if (scope === 'navigation') {
    return resolveNavigationPendingKind({
      destinationChanged: true,
      onProfiles: flags.onProfiles,
      onGatewayConfig: flags.onGatewayConfig,
      subscription: flags.subscription,
      gateway: flags.gateway,
    });
  }
  return unsavedKind(flags);
}

/**
 * @param {{ destinationChanged?: boolean, onProfiles?: boolean, onGatewayConfig?: boolean, subscription?: boolean, gateway?: boolean }} [params]
 */
export function resolveNavigationPendingKind({
  destinationChanged = false,
  onProfiles = false,
  onGatewayConfig = false,
  subscription = false,
  gateway = false,
} = {}) {
  if (!destinationChanged) return 'none';
  return unsavedKind({
    subscription: Boolean(onProfiles && subscription),
    gateway: Boolean(onGatewayConfig && gateway),
  });
}

const UNSAVED_LABELS = {
  subscription: '订阅',
  template: '配置模板',
  source: '节点源',
  gateway: '网关配置',
};

function joinLabels(labels) {
  if (labels.length <= 1) return labels[0] || '';
  return `${labels.slice(0, -1).join('、')}和${labels[labels.length - 1]}`;
}

export function leavePrompt(kind) {
  if (kind === 'subscription') {
    return {
      title: '还有未保存的订阅',
      body: '保存后才会改变这条链接。放弃会丢掉这些修改。',
    };
  }
  if (kind === 'template') {
    return {
      title: '还有未保存的配置模板',
      body: '保存会尝试保存每一份草稿。某一份失败时不会离开。基准已旧的草稿不会被强行保存。',
    };
  }
  if (kind === 'source') {
    return {
      title: '还有未保存的节点源',
      body: '保存会尝试保存每一份节点源草稿。某一份校验或保存失败时不会离开。放弃会丢掉这些修改。',
    };
  }
  if (kind === 'gateway') {
    return {
      title: '还有未保存的网关配置',
      body: '保存后才会将网关配置写入 work_dir/gateway.json；若网关正在运行，将按变更级别更新网络规则或重启 sing-box。放弃会丢掉这些修改。',
    };
  }
  if (kind === 'both') {
    return {
      title: '还有未保存的修改',
      body: '包括订阅和配置模板。保存会一起保存，某一份失败时不会离开。',
    };
  }
  if (kind === 'subscription+source') {
    return {
      title: '还有未保存的修改',
      body: '包括订阅和节点源。保存会一起保存，某一份失败时不会离开。',
    };
  }
  if (kind === 'template+source') {
    return {
      title: '还有未保存的修改',
      body: '包括配置模板和节点源。保存会一起保存，某一份失败时不会离开。',
    };
  }
  if (kind === 'all') {
    return {
      title: '还有未保存的修改',
      body: '包括订阅、配置模板和节点源。保存会一起保存，某一份失败时不会离开。',
    };
  }
  if (typeof kind === 'string' && kind.includes('+')) {
    const labels = kind
      .split('+')
      .map((part) => UNSAVED_LABELS[part])
      .filter(Boolean);
    if (labels.length > 0) {
      return {
        title: '还有未保存的修改',
        body: `包括${joinLabels(labels)}。保存会一起保存，某一份失败时不会离开。`,
      };
    }
  }
  return { title: '', body: '' };
}
