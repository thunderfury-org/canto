export const VALID_TABS = ['dashboard', 'sources', 'templates', 'profiles', 'gateway'];
export const VALID_GATEWAY_SECTIONS = ['overview', 'config', 'logs'];
export const VALID_SUBTABS = [
  'node_groups',
  'policy_groups',
  'rule_sets',
  'dns',
  'route',
  'inbounds',
  'experimental',
];

function normalizeGatewaySection(raw) {
  return VALID_GATEWAY_SECTIONS.includes(raw) ? raw : 'overview';
}

export function resolveNavMode(capabilities) {
  const studio = Boolean(capabilities?.studioEnabled);
  const gateway = Boolean(capabilities?.gatewayEnabled);
  if (!studio && gateway) return 'gateway';
  if (studio && gateway) return 'hybrid';
  return 'studio';
}

export function defaultTabForMode(mode) {
  if (mode === 'gateway' || mode === 'hybrid') return 'gateway';
  return 'dashboard';
}

export function coerceRouteForCapabilities(route, capabilities) {
  const mode = resolveNavMode(capabilities);
  const base = route || {
    tab: defaultTabForMode(mode),
    id: null,
    subtab: null,
    creating: false,
    gatewaySection: 'overview',
  };
  if (mode === 'studio') {
    if (base.tab === 'gateway' || !VALID_TABS.includes(base.tab)) {
      return {
        tab: 'dashboard',
        id: null,
        subtab: null,
        creating: false,
        gatewaySection: 'overview',
      };
    }
    return { ...base, gatewaySection: 'overview' };
  }
  if (mode === 'gateway') {
    if (base.tab !== 'gateway') {
      return {
        tab: 'gateway',
        id: null,
        subtab: null,
        creating: false,
        gatewaySection: 'overview',
      };
    }
    return {
      tab: 'gateway',
      id: null,
      subtab: null,
      creating: false,
      gatewaySection: normalizeGatewaySection(base.gatewaySection),
    };
  }
  // Hybrid allows both gateway and studio tabs.
  if (!VALID_TABS.includes(base.tab)) {
    return {
      tab: 'gateway',
      id: null,
      subtab: null,
      creating: false,
      gatewaySection: 'overview',
    };
  }
  return {
    ...base,
    gatewaySection:
      base.tab === 'gateway' ? normalizeGatewaySection(base.gatewaySection) : 'overview',
  };
}

export function snapshotRouteFromStore(store) {
  const tab = store.currentTab;
  if (tab === 'gateway') {
    return {
      tab: 'gateway',
      id: null,
      subtab: null,
      creating: false,
      gatewaySection: store.gatewaySection ?? 'overview',
    };
  }
  if (tab === 'templates') {
    return {
      tab: 'templates',
      id: store.selectedTemplateId ?? null,
      subtab: store.templateSubTab ?? null,
      creating: false,
      gatewaySection: 'overview',
    };
  }
  if (tab === 'profiles') {
    const creating = Boolean(store.creatingProfile);
    return {
      tab: 'profiles',
      id: creating ? null : (store.selectedProfileId ?? null),
      subtab: creating ? 'new' : null,
      creating,
      gatewaySection: 'overview',
    };
  }
  if (tab === 'sources') {
    return {
      tab: 'sources',
      id: store.selectedSourceId ?? null,
      subtab: null,
      creating: false,
      gatewaySection: 'overview',
    };
  }
  return { tab, id: null, subtab: null, creating: false, gatewaySection: 'overview' };
}

export function isRouteDestinationChanged(current, tab, params = {}) {
  if (tab !== current.tab) return true;
  if (tab === 'gateway')
    return (params.gatewaySection || params.subtab || 'overview') !== current.gatewaySection;
  if (tab === 'templates') return (params.id || null) !== current.id;
  if (tab === 'profiles') {
    const creating = params.subtab === 'new' && !params.id;
    return creating !== current.creating || (params.id || null) !== current.id;
  }
  if (tab === 'sources') return (params.id || null) !== current.id;
  return false;
}

export function coerceNavigationTarget(tab, params = {}, capabilities = null) {
  if (!capabilities) return { tab, params };
  const raw = {
    tab,
    id: params.id ?? null,
    subtab: params.subtab ?? null,
    creating: tab === 'profiles' && params.subtab === 'new' && !params.id,
    gatewaySection: params.gatewaySection || params.subtab || 'overview',
  };
  const coerced = coerceRouteForCapabilities(raw, capabilities);
  if (
    coerced.tab === raw.tab &&
    (coerced.tab !== 'gateway' || coerced.gatewaySection === raw.gatewaySection)
  ) {
    return { tab, params };
  }
  return {
    tab: coerced.tab,
    params: {
      id: coerced.id ?? null,
      subtab: coerced.subtab ?? null,
      gatewaySection: coerced.gatewaySection ?? 'overview',
    },
  };
}

export function parseRoute(
  rawHash = typeof window !== 'undefined' ? window.location.hash : '',
  pathname = typeof window !== 'undefined' ? window.location.pathname : '',
) {
  let hash = (rawHash || '').trim();
  let pathPart = '';
  let queryPart = '';

  if (hash.startsWith('#')) {
    hash = hash.slice(1).trim();
    if (hash.startsWith('/')) {
      hash = hash.slice(1).trim();
    }
    const qIndex = hash.indexOf('?');
    if (qIndex !== -1) {
      pathPart = hash.slice(0, qIndex).trim();
      queryPart = hash.slice(qIndex + 1).trim();
    } else {
      pathPart = hash;
    }
  } else if (!hash && pathname) {
    const cleanPath = pathname.replace(/^\/+|\/+$/g, '');
    const firstSegment = cleanPath.split('/')[0];
    if (VALID_TABS.includes(firstSegment)) {
      pathPart = cleanPath;
    }
  }

  const segments = pathPart ? pathPart.split('/').filter(Boolean) : [];
  const firstSegment = segments[0] || '';
  const secondSegment = segments[1] || '';

  let tab = 'dashboard';
  let gatewaySection = 'overview';
  if (firstSegment === 'gateway') {
    tab = 'gateway';
    gatewaySection = normalizeGatewaySection(secondSegment);
  } else if (VALID_TABS.includes(pathPart)) {
    tab = pathPart;
  } else if (VALID_TABS.includes(firstSegment)) {
    tab = firstSegment;
  }

  const searchParams = new URLSearchParams(queryPart);
  const id = searchParams.get('id') || null;
  const creating = tab === 'profiles' && searchParams.get('new') === '1';
  const rawSubtab = searchParams.get('subtab') || null;
  let subtab = null;
  if (tab === 'templates' && id) {
    subtab = rawSubtab && VALID_SUBTABS.includes(rawSubtab) ? rawSubtab : 'node_groups';
  }

  return { tab, id, subtab, creating, gatewaySection };
}

/** @param {{ tab: string, id?: string | null, subtab?: string | null, gatewaySection?: string | null }} route */
export function buildHash({ tab, id = null, subtab = null, gatewaySection = null }) {
  const targetTab = VALID_TABS.includes(tab) ? tab : 'dashboard';
  if (targetTab === 'gateway') {
    const section = normalizeGatewaySection(gatewaySection || subtab);
    return section === 'overview' ? '#/gateway' : `#/gateway/${section}`;
  }
  const params = new URLSearchParams();

  if (targetTab === 'templates') {
    if (id) {
      params.set('id', id);
      if (subtab && subtab !== 'node_groups' && VALID_SUBTABS.includes(subtab)) {
        params.set('subtab', subtab);
      }
    }
  } else if (targetTab === 'profiles') {
    if (id) params.set('id', id);
    else if (subtab === 'new') params.set('new', '1');
  } else if (targetTab === 'sources') {
    if (id) {
      params.set('id', id);
    }
  }

  const qs = params.toString();
  return `#/${targetTab}${qs ? `?${qs}` : ''}`;
}

export function getInitialRoute() {
  if (typeof window === 'undefined') {
    return {
      tab: 'dashboard',
      id: null,
      subtab: null,
      creating: false,
      gatewaySection: 'overview',
    };
  }
  return parseRoute(window.location.hash, window.location.pathname);
}

/** @param {{ tab: string, id?: string | null, subtab?: string | null, gatewaySection?: string | null }} route */
export function syncHash({ tab, id = null, subtab = null, gatewaySection = null }) {
  if (typeof window === 'undefined') return;
  const targetHash = buildHash({ tab, id, subtab, gatewaySection });
  if (window.location.hash !== targetHash) {
    window.history.replaceState(null, '', targetHash);
  }
}

export function navigate(tab, params = {}, { replace = false } = {}) {
  if (typeof window === 'undefined') return;
  const targetHash = buildHash({
    tab,
    id: params.id ?? null,
    subtab: params.subtab ?? null,
    gatewaySection: params.gatewaySection ?? null,
  });
  if (replace) {
    if (window.location.hash !== targetHash) {
      window.history.replaceState(null, '', targetHash);
    }
  } else {
    if (window.location.hash !== targetHash) {
      window.location.hash = targetHash;
    }
  }
}

export function initRouter(store) {
  if (typeof window === 'undefined') return () => {};

  function handleHashChange() {
    const rawRoute = parseRoute();
    const caps = typeof store.getCapabilities === 'function' ? store.getCapabilities() : null;
    const route = caps ? coerceRouteForCapabilities(rawRoute, caps) : rawRoute;
    const coercedChanged =
      route.tab !== rawRoute.tab ||
      (route.tab === 'gateway' && route.gatewaySection !== rawRoute.gatewaySection);
    const next = buildHash({ tab: route.tab, ...routeParams(route) });
    if (buildHash(hashFromStore()) === next) {
      if (coercedChanged) syncHash(hashFromStore());
      return;
    }
    const blockingKind =
      typeof store.navigationPendingKind === 'function'
        ? store.navigationPendingKind(route.tab, routeParams(route))
        : store.pendingKind();
    if (blockingKind !== 'none') {
      syncHash(hashFromStore());
      store.askLeave(
        () =>
          store.navigate(route.tab, routeParams(route), { force: true, replace: coercedChanged }),
        { scope: 'navigation' },
      );
      return;
    }
    store.navigate(route.tab, routeParams(route), { force: true, replace: coercedChanged });
  }

  function routeParams(route) {
    if (route.tab === 'gateway') {
      return { id: null, subtab: null, gatewaySection: route.gatewaySection ?? 'overview' };
    }
    if (route.tab === 'templates') return { id: route.id ?? null, subtab: route.subtab ?? null };
    if (route.tab === 'profiles' && route.creating) return { id: null, subtab: 'new' };
    if (route.tab === 'profiles') return { id: route.id ?? null, subtab: null };
    if (route.tab === 'sources') return { id: route.id ?? null, subtab: null };
    return { id: null, subtab: null };
  }

  function hashFromStore() {
    return snapshotRouteFromStore(store);
  }

  const initial = parseRoute();
  syncHash(initial.creating ? { tab: 'profiles', subtab: 'new' } : initial);

  window.addEventListener('hashchange', handleHashChange);
  return () => {
    window.removeEventListener('hashchange', handleHashChange);
  };
}
