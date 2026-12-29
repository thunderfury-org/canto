<script>
  import { store } from '../data/store.svelte.js';
  import { gatewayStore } from '../data/gatewayStore.svelte.js';
  import { validatePasswordPair } from '../data/gatewayConfigDraft.js';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import AlertCircle from 'lucide-svelte/icons/alert-circle';

  let password = $state('');
  let confirmPassword = $state('');
  let localError = $state('');
  let submitting = $state(false);

  async function handleSubmit(event) {
    event?.preventDefault();
    if (submitting) return;
    localError = validatePasswordPair(password, confirmPassword);
    if (localError) {
      gatewayStore.setupError = '';
      return;
    }

    submitting = true;
    const res = await gatewayStore.setupInitialPassword(password.trim());
    if (res.ok) {
      password = '';
      confirmPassword = '';
      await store.verifyAuth();
    } else if (res.status === 409 && res.error) {
      store.authStatusMessage = res.error;
    }
    submitting = false;
  }

  let errorMessage = $derived(localError || gatewayStore.setupError);
</script>

<form
  onsubmit={handleSubmit}
  novalidate
  class="w-full max-w-sm rounded-lg border border-slate-200 bg-white px-5 py-6 space-y-4"
>
  <div class="space-y-1.5">
    <div class="flex items-center gap-2 text-brand-700">
      <ShieldCheck size={16} aria-hidden="true" />
      <span class="text-xs font-medium" translate="no">Canto</span>
    </div>
    <h1 class="text-base font-semibold tracking-tight text-slate-900">初始化管理员密码</h1>
    <p class="text-xs text-slate-500 leading-relaxed">
      首次启用网关控制台需在私网环境（loopback、RFC1918 IPv4 或 ULA / 链路本地
      IPv6）设置管理员密码。密码至少 8 位，以加盐哈希持久化于
      <span class="font-mono text-slate-700">work_dir/auth.json</span>。
    </p>
  </div>

  <label for="setup-password" class="block space-y-1.5">
    <span class="text-xs text-slate-700">新密码</span>
    <input
      id="setup-password"
      name="new-password"
      type="password"
      autocomplete="new-password"
      bind:value={password}
      oninput={() => (localError = '')}
      placeholder="至少 8 位字符"
      class="field w-full rounded px-3 py-2 text-sm font-mono text-slate-900"
    />
  </label>

  <label for="setup-password-confirm" class="block space-y-1.5">
    <span class="text-xs text-slate-700">确认密码</span>
    <input
      id="setup-password-confirm"
      name="confirm-password"
      type="password"
      autocomplete="new-password"
      bind:value={confirmPassword}
      oninput={() => (localError = '')}
      placeholder="再次输入新密码"
      class="field w-full rounded px-3 py-2 text-sm font-mono text-slate-900"
    />
  </label>

  {#if errorMessage}
    <div
      role="alert"
      aria-live="polite"
      class="rounded-md border border-rose-200 bg-rose-50 px-3 py-2 text-xs text-rose-700 flex items-start gap-2"
    >
      <AlertCircle size={14} class="text-rose-600 shrink-0 mt-0.5" aria-hidden="true" />
      <span class="leading-relaxed break-words">{errorMessage}</span>
    </div>
  {/if}

  <button type="submit" class="btn btn-primary w-full" disabled={submitting}>
    {submitting ? '正在保存…' : '设置密码并进入'}
  </button>
</form>
