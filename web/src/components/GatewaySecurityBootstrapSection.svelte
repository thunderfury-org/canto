<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { validatePasswordPair } from '../data/gatewayConfigDraft.js';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';
  import Info from 'lucide-svelte/icons/info';
  import KeyRound from 'lucide-svelte/icons/key-round';
  import Lock from 'lucide-svelte/icons/lock';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';

  let currentPassword = $state('');
  let newPassword = $state('');
  let confirmPassword = $state('');
  let passwordError = $state('');
  let passwordSuccess = $state('');
  let changing = $state(false);

  let passwordEnvLocked = $derived(Boolean(gatewayStore.capabilities.passwordEnvLocked));
  let bootstrap = $derived(gatewayStore.bootstrapInfo);

  async function handlePasswordSubmit(event) {
    event?.preventDefault();
    if (passwordEnvLocked || changing) return;
    passwordSuccess = '';
    if (!currentPassword.trim()) {
      passwordError = '请输入当前密码';
      return;
    }
    const pairErr = validatePasswordPair(newPassword, confirmPassword);
    if (pairErr) {
      passwordError = pairErr;
      return;
    }
    passwordError = '';
    changing = true;
    const res = await gatewayStore.changeAdminPassword(currentPassword.trim(), newPassword.trim());
    changing = false;
    if (!res.ok) {
      passwordError = res.error || '修改密码失败';
      return;
    }
    currentPassword = '';
    newPassword = '';
    confirmPassword = '';
    passwordSuccess = '管理员密码已更新，旧会话 Cookie 已失效。';
    store.notify('管理员密码已更新');
  }
</script>

<section
  aria-label="安全与引导信息"
  class="bg-white border border-slate-200 rounded-lg overflow-hidden"
>
  <div class="px-5 py-4 border-b border-slate-200 flex items-center gap-2">
    <ShieldCheck size={16} class="text-slate-500" aria-hidden="true" />
    <h2 class="text-sm font-semibold text-slate-900">安全与引导信息</h2>
  </div>

  <div class="p-5 grid grid-cols-1 lg:grid-cols-2 gap-6">
    <!-- Change Admin Password -->
    <form onsubmit={handlePasswordSubmit} novalidate class="space-y-3.5">
      <div class="flex items-center gap-2">
        <KeyRound size={14} class="text-slate-500" aria-hidden="true" />
        <h3 class="text-xs font-semibold text-slate-900">管理员密码</h3>
      </div>

      {#if passwordEnvLocked}
        <div
          class="rounded-md border border-amber-200 bg-amber-50 px-3 py-2.5 text-xs text-amber-900 flex items-start gap-2"
        >
          <Lock size={14} class="text-amber-600 shrink-0 mt-0.5" aria-hidden="true" />
          <span class="leading-relaxed">
            由环境变量 <span class="font-mono font-semibold">CANTO_ADMIN_TOKEN</span> 锁定（只读）。如需修改，请调整环境变量并重启进程。
          </span>
        </div>
      {/if}

      <label for="gw-current-password" class="block space-y-1">
        <span class="text-xs text-slate-700">当前密码</span>
        <input
          id="gw-current-password"
          type="password"
          autocomplete="current-password"
          bind:value={currentPassword}
          disabled={passwordEnvLocked || changing}
          class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
        />
      </label>

      <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
        <label for="gw-new-password" class="block space-y-1">
          <span class="text-xs text-slate-700">新密码</span>
          <input
            id="gw-new-password"
            type="password"
            autocomplete="new-password"
            bind:value={newPassword}
            disabled={passwordEnvLocked || changing}
            placeholder="至少 8 位"
            class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
          />
        </label>

        <label for="gw-confirm-password" class="block space-y-1">
          <span class="text-xs text-slate-700">确认新密码</span>
          <input
            id="gw-confirm-password"
            type="password"
            autocomplete="new-password"
            bind:value={confirmPassword}
            disabled={passwordEnvLocked || changing}
            placeholder="再次输入新密码"
            class="field w-full rounded px-3 py-2 text-xs font-mono text-slate-900"
          />
        </label>
      </div>

      {#if passwordError}
        <div
          role="alert"
          class="rounded-md border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700 flex items-start gap-2"
        >
          <AlertCircle size={14} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
          <span>{passwordError}</span>
        </div>
      {/if}

      {#if passwordSuccess}
        <p aria-live="polite" class="text-xs text-emerald-700">{passwordSuccess}</p>
      {/if}

      <button type="submit" class="btn btn-secondary" disabled={passwordEnvLocked || changing}>
        {changing ? '更新中…' : '更新管理员密码'}
      </button>
    </form>

    <!-- Read-only Bootstrap Config -->
    <div class="space-y-3.5">
      <div class="flex items-center gap-2">
        <Info size={14} class="text-slate-500" aria-hidden="true" />
        <h3 class="text-xs font-semibold text-slate-900">引导配置（只读）</h3>
      </div>

      <dl
        class="rounded-md border border-slate-200 bg-slate-50/70 divide-y divide-slate-200 text-xs"
      >
        <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
          <dt class="text-slate-500 shrink-0">work_dir</dt>
          <dd class="font-mono text-slate-900 break-all text-right">
            {bootstrap?.workDir || '未知'}
          </dd>
        </div>
        <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
          <dt class="text-slate-500 shrink-0">listen</dt>
          <dd class="font-mono text-slate-900 break-all text-right">
            {bootstrap?.listen || '未知'}
          </dd>
        </div>
        <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
          <dt class="text-slate-500 shrink-0">能力开关</dt>
          <dd class="flex flex-wrap justify-end gap-1.5">
            <span
              class="rounded border px-1.5 py-0.5 text-[11px] font-mono {gatewayStore.capabilities
                .studioEnabled
                ? 'bg-brand-50 text-brand-700 border-brand-200'
                : 'bg-white text-slate-500 border-slate-200'}"
            >
              studio={gatewayStore.capabilities.studioEnabled ? 'true' : 'false'}
            </span>
            <span
              class="rounded border px-1.5 py-0.5 text-[11px] font-mono {gatewayStore.capabilities
                .gatewayEnabled
                ? 'bg-emerald-50 text-emerald-700 border-emerald-200'
                : 'bg-white text-slate-500 border-slate-200'}"
            >
              gateway={gatewayStore.capabilities.gatewayEnabled ? 'true' : 'false'}
            </span>
          </dd>
        </div>
        <div class="flex items-center justify-between gap-3 px-3.5 py-2.5">
          <dt class="text-slate-500 shrink-0">wan_access</dt>
          <dd class="font-mono text-slate-900">
            {gatewayStore.capabilities.wanAccess ? 'true（允许公网访问）' : 'false（仅保护内网）'}
          </dd>
        </div>
      </dl>

      <p class="text-[11px] text-slate-500 leading-relaxed">
        以上引导配置来自启动参数与静态 <span class="font-mono">canto.toml</span>。如需修改
        <span class="font-mono">work_dir</span>、<span class="font-mono">listen</span>、<span
          class="font-mono">studio</span
        >/<span class="font-mono">gateway</span> 或
        <span class="font-mono">wan_access</span>，请编辑
        <span class="font-mono">canto.toml</span> 后重启 <span class="font-mono">canto</span> 进程。
      </p>
    </div>
  </div>
</section>
