<script>
  import { store } from '../data/store.svelte.js';
  import { canSave, isDirty, saveBlocker, viewOf } from '../data/subscriptionDraft.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import { resolveStudioSubscriptionUrl } from '../data/profileShare.js';
  import { formatNodeCount, getEffectiveNodes } from '../data/sourceDraft.js';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Copy from 'lucide-svelte/icons/copy';
  import Check from 'lucide-svelte/icons/check';
  import Boxes from 'lucide-svelte/icons/boxes';
  import Eye from 'lucide-svelte/icons/eye';
  import QrCode from 'lucide-svelte/icons/qr-code';
  import X from 'lucide-svelte/icons/x';
  import Drawer from '../components/Drawer.svelte';
  import ActionMenu from '../components/ActionMenu.svelte';
  import EmptyState from '../components/EmptyState.svelte';
  import ProfileQrModal from '../components/ProfileQrModal.svelte';
  import SkeletonBlock from '../components/SkeletonBlock.svelte';
  import TruncatedText from '../components/TruncatedText.svelte';

  let saving = $state(false);
  let copiedId = $state('');
  let qrProfileId = $state(null);
  let compiledDialogEl = $state(null);
  let prevCompiledFocus = null;
  let compiledModal = $state({
    open: false,
    profile: null,
    loading: false,
    error: '',
    result: null,
  });

  $effect(() => {
    if (compiledModal.open) {
      prevCompiledFocus = document.activeElement;
      if (
        compiledDialogEl &&
        typeof compiledDialogEl.showModal === 'function' &&
        !compiledDialogEl.open
      ) {
        compiledDialogEl.showModal();
      }
    } else {
      if (
        compiledDialogEl &&
        typeof compiledDialogEl.close === 'function' &&
        compiledDialogEl.open
      ) {
        compiledDialogEl.close();
      }
      if (
        prevCompiledFocus &&
        'focus' in prevCompiledFocus &&
        typeof prevCompiledFocus.focus === 'function'
      ) {
        try {
          prevCompiledFocus.focus();
        } catch {}
        prevCompiledFocus = null;
      }
    }
  });

  let drawerOpen = $derived(store.creatingProfile || !!store.selectedProfileId);
  let published = $derived(store.selectedProfile);
  let draft = $derived(store.profileDraft);
  let dirty = $derived(isDirty(draft, store.creatingProfile ? null : published));
  let blocker = $derived(draft ? saveBlocker(draft) : '');
  let savable = $derived(canSave(draft, store.creatingProfile ? null : published));
  let ready = $derived(store.templates.length > 0 && store.sources.length > 0);
  let missing = $derived(!!store.selectedProfileId && !published && !store.creatingProfile);
  let qrProfile = $derived(
    qrProfileId ? store.profiles.find((item) => item.id === qrProfileId) || null : null,
  );
  let qrIsDirty = $derived(
    Boolean(qrProfile && published && published.id === qrProfile.id && dirty),
  );

  function subscriptionUrlOf(item) {
    const origin = typeof window !== 'undefined' ? window.location.origin : '';
    return resolveStudioSubscriptionUrl(item, origin);
  }

  function templateName(id) {
    return store.templates.find((item) => item.id === id)?.name || '未找到配置模板';
  }

  function sourceName(id) {
    return store.sources.find((item) => item.id === id)?.name || '未找到节点源';
  }

  function openCreate() {
    store.navigate('profiles', { subtab: 'new' });
  }

  function openEditor(id) {
    store.navigate('profiles', { id });
  }

  function closeDrawer() {
    store.navigate('profiles', {});
  }

  function patch(next) {
    store.editProfileDraft(next);
  }

  function setTemplate(templateId) {
    patch({ templateId });
  }

  function toggleSource(sourceId) {
    const current = [...(draft?.sourceIds || [])];
    const index = current.indexOf(sourceId);
    if (index >= 0) current.splice(index, 1);
    else current.push(sourceId);
    patch({ sourceIds: current });
  }

  async function save() {
    if (!savable || saving) return;
    saving = true;
    store.profileSaveError = '';
    try {
      const isCreate = store.creatingProfile;
      await store.saveProfileDraft();
      store.notify(isCreate ? '已创建订阅' : '订阅修改已保存');
    } catch (err) {
      store.profileSaveError = err.message || String(err);
      store.notify('保存订阅失败', 'error');
    } finally {
      saving = false;
    }
  }

  function discard() {
    store.discardProfileDraft();
  }

  async function copyPublished(item) {
    const url = subscriptionUrlOf(item);
    if (!url) return;
    const ok = await copyTextToClipboard(url);
    if (ok) {
      copiedId = item.id;
      store.notify('已复制订阅地址');
      setTimeout(() => {
        if (copiedId === item.id) copiedId = '';
      }, 2000);
    } else {
      store.notify('复制失败，请手动复制', 'error');
    }
  }

  async function resetLink() {
    if (!published || dirty) return;
    const name = published.name || '这条订阅';
    const ok = await store.confirm({
      title: '重置订阅',
      message: `重置「${name}」的链接？旧链接立刻失效。`,
      tone: 'warning',
      confirmText: '重置',
      cancelText: '取消',
    });
    if (!ok) return;
    store.profileSaveError = '';
    try {
      const updated = await store.rotateProfileToken(published.id);
      if (updated) store.profileDraft = viewOf(updated);
      store.notify('订阅地址已重置');
    } catch (err) {
      store.profileSaveError = err.message || String(err);
      store.notify('重置链接失败', 'error');
    }
  }

  async function openCompiledView(item) {
    if (!item?.id) return;
    compiledModal = { open: true, profile: item, loading: true, error: '', result: null };
    try {
      const payload = await store.fetchCompiledProfile(item.id);
      compiledModal = { open: true, profile: item, loading: false, error: '', result: payload };
    } catch (err) {
      compiledModal = {
        open: true,
        profile: item,
        loading: false,
        error: err.message || String(err),
        result: null,
      };
    }
  }

  function closeCompiledView() {
    compiledModal = { open: false, profile: null, loading: false, error: '', result: null };
  }

  async function handleDeleteProfile(target) {
    const p = target || published;
    if (!p) return;
    const name = p.name || '这条订阅';
    const ok = await store.confirm({
      title: '删除订阅',
      message: `确定删除订阅「${name}」吗？这条链接会立刻失效，此操作不可撤销。`,
      tone: 'danger',
      confirmText: '删除',
    });
    if (!ok) return;
    store.profileSaveError = '';
    try {
      await store.removeProfile(p.id);
      store.notify(`已删除订阅「${name}」`);
      if (store.selectedProfileId === p.id) {
        store.navigate('profiles', {}, { force: true });
      }
    } catch (err) {
      store.profileSaveError = err.message || String(err);
      store.notify('删除订阅失败', 'error');
    }
  }

  $effect(() => {
    store.selectedProfileId;
    store.creatingProfile;
    store.templates;
    store.sources;
    store.beginProfileDraft();
  });
</script>

<div class="space-y-6">
  <div
    class="bg-white border border-slate-200 rounded-lg p-5 sm:p-6 flex flex-col sm:flex-row sm:items-center justify-between gap-4"
  >
    <div class="min-w-0">
      <h1 class="text-lg font-semibold text-slate-900 flex items-center gap-2 tracking-tight">
        <Boxes size={18} class="text-slate-500" aria-hidden="true" />
        <span>订阅</span>
      </h1>
      <p class="text-xs text-slate-500 mt-1">
        选一份配置模板和节点源，得到一条供网关拉取或 sing-box 客户端导入的订阅地址。
      </p>
    </div>
    <button type="button" onclick={openCreate} disabled={!ready} class="btn btn-primary shrink-0">
      <Plus size={14} aria-hidden="true" />
      <span>新建订阅</span>
    </button>
  </div>

  {#if !ready && store.templatesLoaded && store.sourcesLoaded}
    <div
      class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-amber-200 bg-amber-50 px-5 py-3.5 text-xs text-amber-800"
    >
      <span>先准备至少一份配置模板和一个节点源，才能创建订阅。</span>
      <div class="flex items-center gap-2">
        {#if store.templates.length === 0}
          <button
            type="button"
            onclick={() => store.navigate('templates')}
            class="btn btn-secondary"
          >
            前往配置模板
          </button>
        {/if}
        {#if store.sources.length === 0}
          <button type="button" onclick={() => store.navigate('sources')} class="btn btn-secondary">
            前往节点源
          </button>
        {/if}
      </div>
    </div>
  {/if}

  {#if store.isAuthenticated && !store.profilesLoaded}
    <SkeletonBlock variant="list" rows={3} />
  {:else if store.profiles.length === 0}
    <EmptyState
      icon={Boxes}
      title="还没有订阅"
      description="将配置模板与节点源绑定后，保存即可生成一条可供网关拉取或 sing-box 客户端导入的订阅地址。"
      actionLabel="新建订阅"
      actionDisabled={!ready}
      onAction={openCreate}
    />
  {:else}
    <div
      class="divide-y divide-slate-200 overflow-hidden rounded-lg border border-slate-200 bg-white"
    >
      {#each store.profiles as item (item.id)}
        {@const itemUrl = subscriptionUrlOf(item)}
        <div
          class="group flex flex-col gap-4 p-5 sm:flex-row sm:items-center sm:justify-between hover:bg-slate-50/70 transition-colors duration-150"
        >
          <button
            type="button"
            onclick={() => openEditor(item.id)}
            class="min-w-0 space-y-2 flex-1 text-left cursor-pointer bg-transparent border-0 p-0"
          >
            <div
              class="text-sm font-semibold text-slate-900 group-hover:text-brand-600 transition-colors truncate"
              title={item.name || '未命名订阅'}
            >
              {item.name || '未命名订阅'}
            </div>

            {#if item.description}
              <p class="text-xs text-slate-500 truncate" title={item.description}>
                {item.description}
              </p>
            {/if}

            <div class="flex flex-wrap items-center gap-2 pt-0.5 text-xs">
              <div class="flex items-center gap-1.5 text-slate-500">
                <span>模板:</span>
                <span
                  class="px-2 py-0.5 rounded bg-slate-50 text-slate-700 border border-slate-200 font-medium text-[11px]"
                >
                  {templateName(item.templateId)}
                </span>
              </div>
              <div class="flex items-center gap-1.5 text-slate-500">
                <span>节点源:</span>
                {#if item.sourceIds && item.sourceIds.length > 0}
                  <div class="flex flex-wrap items-center gap-1">
                    {#each item.sourceIds as sId}
                      <span
                        class="px-2 py-0.5 rounded bg-slate-50 text-slate-600 border border-slate-200 text-[11px]"
                      >
                        {sourceName(sId)}
                      </span>
                    {/each}
                  </div>
                {:else}
                  <span class="text-slate-400 text-[11px]">未选择节点源</span>
                {/if}
              </div>
            </div>

            {#if itemUrl}
              <p class="max-w-2xl pt-0.5 font-mono text-xs text-slate-500 truncate" title={itemUrl}>
                {itemUrl}
              </p>
            {/if}
          </button>
          <div class="flex shrink-0 flex-wrap gap-2 items-center self-end sm:self-center">
            <button
              type="button"
              onclick={() => (qrProfileId = item.id)}
              disabled={!itemUrl}
              class="btn btn-secondary"
            >
              <QrCode size={13} aria-hidden="true" />
              <span>二维码</span>
            </button>
            <button
              type="button"
              onclick={() => copyPublished(item)}
              disabled={!itemUrl}
              class="btn btn-secondary"
            >
              {#if copiedId === item.id}
                <Check size={13} class="text-emerald-600" aria-hidden="true" />
                <span class="text-emerald-700" aria-live="polite">已复制链接</span>
              {:else}
                <Copy size={13} aria-hidden="true" />
                <span>复制链接</span>
              {/if}
            </button>
            <ActionMenu
              ariaLabel="更多操作：{item.name || '未命名订阅'}"
              items={[
                {
                  label: '编辑订阅',
                  icon: Pencil,
                  onclick: () => openEditor(item.id),
                },
                {
                  label: '查看编译配置',
                  icon: Eye,
                  onclick: () => openCompiledView(item),
                },
                {
                  label: '删除订阅',
                  icon: Trash2,
                  danger: true,
                  dividerBefore: true,
                  onclick: () => handleDeleteProfile(item),
                },
              ]}
            />
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

{#if drawerOpen}
  <Drawer
    title={published ? '编辑订阅' : '新建订阅'}
    bodyClass="space-y-6"
    {dirty}
    onclose={closeDrawer}
  >
    {#if missing}
      <p class="text-sm text-slate-700">未找到这条订阅</p>
    {:else if draft}
      <section class="space-y-3.5">
        <h3 class="text-sm font-semibold text-slate-900">订阅信息</h3>
        <label class="block space-y-1.5">
          <span class="text-xs font-medium text-slate-600">名称</span>
          <input
            type="text"
            name="profileName"
            autocomplete="off"
            value={draft.name}
            oninput={(event) => patch({ name: event.currentTarget.value })}
            aria-label="订阅名称"
            class="field w-full px-3 py-2 text-sm"
          />
        </label>
        <label class="block space-y-1.5">
          <span class="text-xs font-medium text-slate-600">说明</span>
          <input
            type="text"
            name="profileDescription"
            autocomplete="off"
            value={draft.description}
            oninput={(event) => patch({ description: event.currentTarget.value })}
            aria-label="用途说明"
            class="field w-full px-3 py-2 text-sm"
          />
        </label>
        {#if published}
          {@const publishedUrl = subscriptionUrlOf(published)}
          <div class="flex flex-wrap items-center gap-2 pt-1">
            <div class="min-w-0 flex-1 basis-40">
              <TruncatedText
                text={publishedUrl}
                as="p"
                className="font-mono text-xs text-slate-500"
              />
            </div>
            <div class="flex shrink-0 items-center gap-2">
              <button
                type="button"
                onclick={() => (qrProfileId = published.id)}
                disabled={!publishedUrl}
                class="btn btn-secondary shrink-0"
              >
                <QrCode size={13} aria-hidden="true" />
                <span>二维码</span>
              </button>
              <button
                type="button"
                onclick={() => copyPublished(published)}
                disabled={!publishedUrl}
                class="btn btn-secondary shrink-0"
              >
                {#if copiedId === published.id}
                  <Check size={13} class="text-emerald-600" aria-hidden="true" />
                  <span class="text-emerald-700" aria-live="polite">已复制</span>
                {:else}
                  <Copy size={13} aria-hidden="true" />
                  <span>复制链接</span>
                {/if}
              </button>
            </div>
          </div>
        {:else}
          <p class="text-xs text-slate-500">保存后才会生成链接。</p>
        {/if}
      </section>

      <section class="space-y-4">
        <h3 class="text-sm font-semibold text-slate-900">绑定关系</h3>
        <div class="space-y-2">
          <p class="text-xs font-medium text-slate-600">配置模板</p>
          {#each store.templates as item (item.id)}
            <label
              class="flex items-center gap-2.5 rounded-md border p-3 cursor-pointer transition-all duration-150 {draft.templateId ===
              item.id
                ? 'border-brand-200 bg-brand-50/70'
                : 'border-slate-200 bg-white hover:border-slate-300 hover:bg-slate-50'}"
            >
              <input
                type="radio"
                name="subscription-template"
                checked={draft.templateId === item.id}
                onchange={() => setTemplate(item.id)}
                class="cursor-pointer shrink-0 accent-brand-600"
              />
              <span class="min-w-0 flex-1">
                <span class="block text-sm font-medium text-slate-900">{item.name}</span>
                {#if item.description}
                  <span class="block text-xs text-slate-500 mt-0.5">{item.description}</span>
                {/if}
              </span>
            </label>
          {/each}
        </div>
        <div class="space-y-2">
          <p class="text-xs font-medium text-slate-600">节点源</p>
          {#each store.sources as item (item.id)}
            <label
              class="flex items-center justify-between gap-3 rounded-md border p-3 cursor-pointer transition-all duration-150 {draft.sourceIds.includes(
                item.id,
              )
                ? 'border-brand-200 bg-brand-50/70'
                : 'border-slate-200 bg-white hover:border-slate-300 hover:bg-slate-50'}"
            >
              <span class="flex items-center gap-2.5 min-w-0">
                <input
                  type="checkbox"
                  checked={draft.sourceIds.includes(item.id)}
                  onchange={() => toggleSource(item.id)}
                  class="cursor-pointer shrink-0 accent-brand-600"
                />
                <span class="min-w-0">
                  <span class="block text-sm font-medium text-slate-900">{item.name}</span>
                  <span class="block text-xs text-slate-500 mt-0.5 font-mono tabular-nums"
                    >{formatNodeCount(
                      getEffectiveNodes(item).length,
                      item.nodes?.length || 0,
                    )}</span
                  >
                </span>
              </span>
              <span class="text-xs text-slate-500 shrink-0">
                {item.type === 'subscription' ? '外部节点源' : '自建节点'}
              </span>
            </label>
          {/each}
        </div>
      </section>
    {/if}

    {#snippet footer()}
      {#if draft && !missing}
        <div
          class="flex shrink-0 items-center justify-between gap-3 border-t border-slate-200 bg-slate-50/70 px-6 py-4"
        >
          <div class="flex items-center gap-2">
            {#if published}
              <ActionMenu
                ariaLabel="订阅更多操作"
                align="start"
                items={[
                  {
                    label: '重置链接',
                    icon: RefreshCw,
                    disabled: dirty,
                    onclick: resetLink,
                  },
                  {
                    label: '查看编译配置',
                    icon: Eye,
                    onclick: () => openCompiledView(published),
                  },
                  {
                    label: '删除订阅',
                    icon: Trash2,
                    danger: true,
                    dividerBefore: true,
                    onclick: () => handleDeleteProfile(published),
                  },
                ]}
              />
            {/if}
          </div>
          <div class="flex items-center gap-2">
            {#if blocker && dirty}
              <p aria-live="polite" class="text-xs text-slate-500">{blocker}</p>
            {/if}
            {#if store.profileSaveError}
              <p aria-live="polite" class="text-xs text-rose-700">{store.profileSaveError}</p>
            {/if}
            {#if dirty}
              <button type="button" onclick={discard} class="btn btn-secondary">放弃</button>
            {/if}
            {#if savable}
              <button type="button" onclick={save} disabled={saving} class="btn btn-primary">
                {saving ? '保存中…' : '保存'}
              </button>
            {/if}
          </div>
        </div>
      {/if}
    {/snippet}
  </Drawer>
{/if}

<ProfileQrModal
  open={Boolean(qrProfile)}
  profile={qrProfile}
  isDirty={qrIsDirty}
  onclose={() => (qrProfileId = null)}
/>

<dialog
  bind:this={compiledDialogEl}
  oncancel={(e) => {
    e.preventDefault();
    closeCompiledView();
  }}
  onclick={(e) => {
    if (e.target === compiledDialogEl) closeCompiledView();
  }}
  aria-label="查看编译配置"
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-4 text-slate-900 backdrop:bg-slate-900/35 open:flex open:items-center open:justify-center"
>
  {#if compiledModal.open}
    <div
      class="bg-white border border-slate-200 rounded-lg w-full max-w-4xl max-h-[88vh] flex flex-col overflow-hidden"
    >
      <div class="flex items-center justify-between px-6 py-4 border-b border-slate-200">
        <div>
          <h3 class="text-sm font-semibold text-slate-900">
            编译配置 — {compiledModal.profile?.name || '订阅'}
          </h3>
          <p class="text-[11px] text-slate-500 mt-0.5">
            实时展开模板规则、节点分组与绑定节点源后的 sing-box 1.14 JSON 配置
          </p>
        </div>
        <button
          type="button"
          onclick={closeCompiledView}
          class="btn btn-secondary"
          aria-label="关闭"
        >
          <X size={13} aria-hidden="true" />
          <span>关闭</span>
        </button>
      </div>
      <div class="p-6 space-y-4 overflow-y-auto flex-1 text-xs">
        {#if compiledModal.loading}
          <SkeletonBlock variant="list" rows={3} />
        {:else if compiledModal.error}
          <div
            class="rounded-lg border border-rose-200 bg-rose-50 p-4 text-rose-700 flex items-center justify-between gap-3"
          >
            <span>获取编译结果失败：{compiledModal.error}</span>
            <button
              type="button"
              onclick={() => openCompiledView(compiledModal.profile)}
              class="btn btn-secondary shrink-0"
            >
              <RefreshCw size={12} aria-hidden="true" />
              <span>重试</span>
            </button>
          </div>
        {:else if compiledModal.result}
          {@const compiled = compiledModal.result}
          {#if compiled.singBoxCheck}
            {@const check = compiled.singBoxCheck}
            <div
              class="rounded-lg border p-3 {check.available === false
                ? 'border-slate-200 bg-slate-50 text-slate-700'
                : check.ok
                  ? 'border-emerald-200 bg-emerald-50 text-emerald-700'
                  : 'border-rose-200 bg-rose-50 text-rose-700'}"
            >
              {#if check.available === false}
                <span>环境未安装 sing-box，已跳过 CLI `sing-box check` 校验。</span>
              {:else if check.ok}
                <span>`sing-box check` 校验通过。</span>
              {:else}
                <div class="space-y-1">
                  <div class="font-semibold">`sing-box check` 校验失败：</div>
                  {#if check.stderr}
                    <pre
                      class="text-[11px] font-mono whitespace-pre-wrap break-all">{check.stderr}</pre>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}

          {#if compiled.matchedMap && Object.keys(compiled.matchedMap).length > 0}
            <div class="rounded-lg border border-slate-200 bg-slate-50 p-4 space-y-2">
              <div class="font-medium text-slate-700">节点分组命中映射：</div>
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-2 font-mono text-[11px]">
                {#each Object.entries(compiled.matchedMap) as [groupTag, matched]}
                  <div
                    class="rounded border border-slate-200 bg-white px-3 py-2 flex items-center justify-between gap-2"
                  >
                    <span class="text-slate-900 font-semibold truncate">{groupTag}</span>
                    <span class="text-slate-500 tabular-nums shrink-0">{matched.length} 个节点</span
                    >
                  </div>
                {/each}
              </div>
            </div>
          {/if}

          <div class="space-y-1.5">
            <div class="font-medium text-slate-700">编译输出 JSON：</div>
            <pre
              class="rounded-lg border border-slate-200 bg-slate-50 p-4 font-mono text-[11px] text-slate-800 overflow-x-auto">{JSON.stringify(
                compiled.config ?? compiled,
                null,
                2,
              )}</pre>
          </div>
        {/if}
      </div>
    </div>
  {/if}
</dialog>
