<script>
  import { store } from '../data/store.svelte.js';
  import { canSave, isDirty, saveBlocker, viewOf } from '../data/subscriptionDraft.js';
  import { copyTextToClipboard } from '../data/clipboard.js';
  import { formatNodeCount, getEffectiveNodes } from '../data/sourceDraft.js';
  import Plus from 'lucide-svelte/icons/plus';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Pencil from 'lucide-svelte/icons/pencil';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Copy from 'lucide-svelte/icons/copy';
  import Check from 'lucide-svelte/icons/check';
  import Boxes from 'lucide-svelte/icons/boxes';
  import Eye from 'lucide-svelte/icons/eye';
  import X from 'lucide-svelte/icons/x';
  import Drawer from '../components/Drawer.svelte';

  let saving = $state(false);
  let copiedId = $state('');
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
      await store.saveProfileDraft();
    } catch (err) {
      store.profileSaveError = err.message || String(err);
    } finally {
      saving = false;
    }
  }

  function discard() {
    store.discardProfileDraft();
  }

  async function copyPublished(item) {
    if (!item?.publicUrl) return;
    const ok = await copyTextToClipboard(item.publicUrl);
    if (ok) {
      copiedId = item.id;
      setTimeout(() => {
        if (copiedId === item.id) copiedId = '';
      }, 2000);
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
    } catch (err) {
      store.profileSaveError = err.message || String(err);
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
      if (store.selectedProfileId === p.id) {
        store.navigate('profiles', {}, { force: true });
      }
    } catch (err) {
      store.profileSaveError = err.message || String(err);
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

<div class="space-y-5">
  <div
    class="flex flex-col sm:flex-row sm:items-center justify-between gap-3 pb-3 border-b border-[#2e3033]"
  >
    <div class="min-w-0">
      <h1 class="text-lg font-semibold tracking-tight text-slate-50">订阅</h1>
      <p class="text-xs text-slate-400 mt-0.5">
        绑定一份配置模板与节点源，生成可直接供网关拉取的订阅链接
      </p>
    </div>
    <button
      type="button"
      onclick={openCreate}
      disabled={!ready}
      class="btn btn-secondary btn-cta shrink-0"
    >
      <Plus size={14} aria-hidden="true" />
      <span>新建订阅</span>
    </button>
  </div>

  {#if !ready}
    <div
      class="surface-card flex flex-wrap items-center justify-between gap-2 px-4 py-3 text-xs text-slate-300"
    >
      <span>先准备至少一份配置模板和一个节点源，才能创建订阅。</span>
      <div class="flex items-center gap-2">
        {#if store.templates.length === 0}
          <button
            type="button"
            onclick={() => store.navigate('templates')}
            class="btn btn-secondary btn-row"
          >
            前往配置模板
          </button>
        {/if}
        {#if store.sources.length === 0}
          <button
            type="button"
            onclick={() => store.navigate('sources')}
            class="btn btn-secondary btn-row"
          >
            前往节点源
          </button>
        {/if}
      </div>
    </div>
  {/if}

  {#if store.profiles.length === 0}
    <div class="surface-card border-dashed p-10 text-center space-y-2">
      <Boxes size={28} class="mx-auto text-slate-500" aria-hidden="true" />
      <h2 class="text-sm font-semibold text-slate-100">还没有订阅</h2>
      <p class="text-xs text-slate-400">将配置模板与节点源绑定并保存后，系统才会签发订阅链接。</p>
      {#if ready}
        <div class="pt-1">
          <button type="button" onclick={openCreate} class="btn btn-secondary btn-cta">
            <Plus size={14} aria-hidden="true" />
            <span>新建订阅</span>
          </button>
        </div>
      {/if}
    </div>
  {:else}
    <div class="surface-card divide-y divide-[#2e3033] overflow-hidden">
      {#each store.profiles as item (item.id)}
        <div
          class="flex flex-col gap-3 p-4 sm:flex-row sm:items-center sm:justify-between hover:bg-[#2a2c2f] transition-colors"
        >
          <div class="min-w-0 space-y-1.5 flex-1">
            <h2 class="truncate text-sm font-semibold text-slate-50">
              {item.name || '未命名订阅'}
            </h2>

            {#if item.description}
              <p class="truncate text-xs text-slate-400">{item.description}</p>
            {/if}

            <div class="flex flex-wrap items-center gap-2 pt-0.5 text-xs">
              <div class="flex items-center gap-1.5 text-slate-400">
                <span>模板:</span>
                <span class="surface-chip px-2 py-0.5 text-slate-200 font-medium text-[11px]">
                  {templateName(item.templateId)}
                </span>
              </div>
              <div class="flex items-center gap-1.5 text-slate-400">
                <span>节点源:</span>
                {#if item.sourceIds && item.sourceIds.length > 0}
                  <div class="flex flex-wrap items-center gap-1">
                    {#each item.sourceIds as sId}
                      <span class="surface-chip px-2 py-0.5 text-slate-300 text-[11px]">
                        {sourceName(sId)}
                      </span>
                    {/each}
                  </div>
                {:else}
                  <span class="text-slate-500 text-[11px]">未选择节点源</span>
                {/if}
              </div>
            </div>

            {#if item.publicUrl}
              <p class="truncate font-mono text-xs text-slate-400 pt-0.5">{item.publicUrl}</p>
            {/if}
          </div>
          <div class="flex flex-wrap shrink-0 gap-1.5 items-center">
            <button
              type="button"
              onclick={() => copyPublished(item)}
              class="btn btn-secondary btn-row"
            >
              {#if copiedId === item.id}
                <Check size={12} class="text-emerald-400" aria-hidden="true" />
                <span aria-live="polite" class="text-emerald-300">已复制链接</span>
              {:else}
                <Copy size={12} aria-hidden="true" />
                <span>复制链接</span>
              {/if}
            </button>
            <button
              type="button"
              onclick={() => openCompiledView(item)}
              class="btn btn-secondary btn-row"
            >
              <Eye size={12} aria-hidden="true" />
              <span>查看编译</span>
            </button>
            <button
              type="button"
              onclick={() => openEditor(item.id)}
              class="btn btn-secondary btn-row"
            >
              <Pencil size={12} aria-hidden="true" />
              <span>编辑</span>
            </button>
            <button
              type="button"
              onclick={() => handleDeleteProfile(item)}
              class="btn btn-secondary btn-danger btn-row"
              title="删除订阅"
              aria-label="删除订阅 {item.name}"
            >
              <Trash2 size={12} aria-hidden="true" />
              <span>删除</span>
            </button>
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
      <p class="text-sm text-slate-200">未找到这条订阅</p>
    {:else if draft}
      <section class="space-y-3">
        <h3 class="text-sm font-semibold text-slate-200">订阅</h3>
        <label class="block space-y-1">
          <span class="text-xs text-slate-400">名称</span>
          <input
            type="text"
            name="profileName"
            autocomplete="off"
            value={draft.name}
            oninput={(event) => patch({ name: event.currentTarget.value })}
            aria-label="订阅名称"
            class="field w-full px-2.5 py-1.5 text-sm"
          />
        </label>
        <label class="block space-y-1">
          <span class="text-xs text-slate-400">说明</span>
          <input
            type="text"
            name="profileDescription"
            autocomplete="off"
            value={draft.description}
            oninput={(event) => patch({ description: event.currentTarget.value })}
            aria-label="用途说明"
            class="field w-full px-2.5 py-1.5 text-sm"
          />
        </label>
        {#if published}
          <div class="flex items-center gap-2">
            <p class="min-w-0 flex-1 truncate font-mono text-xs text-slate-400">
              {published.publicUrl}
            </p>
            <button
              type="button"
              onclick={() => copyPublished(published)}
              class="btn btn-secondary shrink-0"
            >
              {#if copiedId === published.id}
                <Check size={13} aria-hidden="true" />
                <span aria-live="polite">已复制</span>
              {:else}
                <Copy size={13} aria-hidden="true" />
                <span>复制链接</span>
              {/if}
            </button>
          </div>
        {:else}
          <p class="text-xs text-slate-500">保存后才会生成链接。</p>
        {/if}
      </section>

      <section class="space-y-3">
        <h3 class="text-sm font-semibold text-slate-200">绑定</h3>
        <div class="space-y-2">
          <p class="text-xs text-slate-400">配置模板</p>
          {#each store.templates as item (item.id)}
            <label
              class="flex items-center gap-2.5 rounded border p-3 cursor-pointer transition-colors {draft.templateId ===
              item.id
                ? 'border-slate-600 bg-slate-800'
                : 'border-slate-800 hover:border-slate-700/80 hover:bg-slate-900/40'}"
            >
              <input
                type="radio"
                name="subscription-template"
                checked={draft.templateId === item.id}
                onchange={() => setTemplate(item.id)}
                class="cursor-pointer shrink-0"
              />
              <span class="min-w-0 flex-1">
                <span class="block text-sm text-slate-100">{item.name}</span>
                {#if item.description}
                  <span class="block text-xs text-slate-400 mt-0.5">{item.description}</span>
                {/if}
              </span>
            </label>
          {/each}
        </div>
        <div class="space-y-2">
          <p class="text-xs text-slate-400">节点源</p>
          {#each store.sources as item (item.id)}
            <label
              class="flex items-center justify-between gap-3 rounded border p-3 cursor-pointer transition-colors {draft.sourceIds.includes(
                item.id,
              )
                ? 'border-slate-600 bg-slate-800'
                : 'border-slate-800 hover:border-slate-700/80 hover:bg-slate-900/40'}"
            >
              <span class="flex items-center gap-2.5 min-w-0">
                <input
                  type="checkbox"
                  checked={draft.sourceIds.includes(item.id)}
                  onchange={() => toggleSource(item.id)}
                  class="cursor-pointer shrink-0"
                />
                <span class="min-w-0">
                  <span class="block text-sm text-slate-100">{item.name}</span>
                  <span class="block text-xs text-slate-400 mt-0.5"
                    >{formatNodeCount(
                      getEffectiveNodes(item).length,
                      item.nodes?.length || 0,
                    )}</span
                  >
                </span>
              </span>
              <span class="text-xs text-slate-400 shrink-0">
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
          class="flex shrink-0 items-center justify-between gap-3 border-t border-slate-800 px-4 py-3"
        >
          <div class="flex items-center gap-2">
            {#if published}
              <button
                type="button"
                onclick={resetLink}
                disabled={dirty}
                class="btn btn-secondary text-xs px-2.5 py-1 flex items-center gap-1.5"
                title={dirty ? '先保存或放弃修改' : '重新生成 Token，旧链接立刻失效'}
              >
                <RefreshCw size={13} aria-hidden="true" />
                <span>重置链接</span>
              </button>
              <button
                type="button"
                onclick={() => openCompiledView(published)}
                class="btn btn-secondary text-xs px-2.5 py-1 flex items-center gap-1.5"
              >
                <Eye size={13} aria-hidden="true" />
                <span>查看编译</span>
              </button>
              <button
                type="button"
                onclick={() => handleDeleteProfile(published)}
                class="btn btn-secondary btn-danger text-xs px-2.5 py-1 flex items-center gap-1.5"
              >
                <Trash2 size={13} aria-hidden="true" />
                <span>删除</span>
              </button>
            {/if}
          </div>
          <div class="flex items-center gap-2">
            {#if blocker && dirty}
              <p aria-live="polite" class="text-xs text-slate-400">{blocker}</p>
            {/if}
            {#if store.profileSaveError}
              <p aria-live="polite" class="text-xs text-rose-300">{store.profileSaveError}</p>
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
  class="fixed inset-0 m-0 h-dvh w-screen max-h-none max-w-none overscroll-contain border-0 bg-transparent p-4 text-slate-100 backdrop:bg-black/75 open:flex open:items-center open:justify-center"
>
  {#if compiledModal.open}
    <div
      class="bg-slate-900 border border-slate-700 rounded-lg w-full max-w-4xl max-h-[88vh] flex flex-col overflow-hidden"
    >
      <div class="flex items-center justify-between px-4 py-3 border-b border-slate-800">
        <div>
          <h3 class="text-sm font-semibold text-slate-100">
            编译配置 — {compiledModal.profile?.name || '订阅'}
          </h3>
          <p class="text-[11px] text-slate-400">
            实时展开模板规则、节点分组与绑定节点源后的 sing-box 1.14 JSON 配置
          </p>
        </div>
        <button
          type="button"
          onclick={closeCompiledView}
          class="btn btn-secondary text-xs px-2 py-1"
          aria-label="关闭"
        >
          <X size={13} aria-hidden="true" />
          <span>关闭</span>
        </button>
      </div>
      <div class="p-4 space-y-3 overflow-y-auto flex-1 text-xs">
        {#if compiledModal.loading}
          <div class="py-12 text-center text-slate-400 font-mono">正在获取编译结果…</div>
        {:else if compiledModal.error}
          <div class="rounded border border-rose-800/70 bg-rose-950/40 p-3 text-rose-200">
            获取编译结果失败：{compiledModal.error}
          </div>
        {:else if compiledModal.result}
          {@const compiled = compiledModal.result}
          {#if compiled.singBoxCheck}
            {@const check = compiled.singBoxCheck}
            <div
              class="rounded border p-2.5 {check.available === false
                ? 'border-slate-700 bg-slate-950/70 text-slate-300'
                : check.ok
                  ? 'border-emerald-800/60 bg-emerald-950/40 text-emerald-200'
                  : 'border-rose-800/70 bg-rose-950/50 text-rose-200'}"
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
            <div class="rounded border border-slate-800 bg-slate-950/60 p-3 space-y-1.5">
              <div class="font-medium text-slate-300">节点分组命中映射：</div>
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-1.5 font-mono text-[11px]">
                {#each Object.entries(compiled.matchedMap) as [groupTag, matched]}
                  <div class="rounded border border-slate-800 bg-slate-900/70 px-2.5 py-1.5">
                    <span class="text-slate-200 font-semibold">{groupTag}</span>
                    <span class="text-slate-400"> → {matched.length} 个节点</span>
                  </div>
                {/each}
              </div>
            </div>
          {/if}

          <div class="space-y-1">
            <div class="font-medium text-slate-300">编译输出 JSON：</div>
            <pre
              class="rounded border border-slate-800 bg-slate-950 p-3 font-mono text-[11px] text-slate-200 overflow-x-auto">{JSON.stringify(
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
