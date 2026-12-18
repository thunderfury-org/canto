<script>
  let {
    icon = null,
    title = '',
    description = '',
    actionLabel = '',
    actionVariant = 'primary',
    actionDisabled = false,
    onAction = null,
    compact = false,
  } = $props();
</script>

<div
  class="bg-white border border-dashed border-slate-200 rounded-lg text-center flex flex-col items-center justify-center {compact
    ? 'px-6 py-8 gap-2'
    : 'px-6 py-12 gap-2.5'}"
>
  {#if icon}
    {@const Icon = icon}
    <div
      class="w-10 h-10 rounded-lg bg-slate-50 border border-slate-200 flex items-center justify-center text-slate-400"
      aria-hidden="true"
    >
      <Icon size={20} />
    </div>
  {/if}
  {#if title}
    <h2 class="text-sm font-semibold text-slate-900 mt-0.5">{title}</h2>
  {/if}
  {#if description}
    <p class="text-xs text-slate-500 max-w-md leading-relaxed">{description}</p>
  {/if}
  {#if actionLabel && onAction}
    <button
      type="button"
      onclick={onAction}
      disabled={actionDisabled}
      class="btn {actionVariant === 'primary' ? 'btn-primary' : 'btn-secondary'} mt-1.5"
    >
      {actionLabel}
    </button>
  {/if}
</div>
