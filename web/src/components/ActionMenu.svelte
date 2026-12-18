<script>
  import { DropdownMenu } from 'bits-ui';
  import MoreHorizontal from 'lucide-svelte/icons/more-horizontal';

  /** @type {{ items?: Array<{ label: string, icon?: any, danger?: boolean, disabled?: boolean, dividerBefore?: boolean, onclick?: () => void }>, ariaLabel?: string, align?: 'start' | 'center' | 'end' }} */
  let { items = [], ariaLabel = '更多操作', align = 'end' } = $props();
</script>

<DropdownMenu.Root>
  <DropdownMenu.Trigger
    type="button"
    aria-label={ariaLabel}
    title={ariaLabel}
    class="btn btn-secondary btn-icon"
  >
    <MoreHorizontal size={14} aria-hidden="true" />
  </DropdownMenu.Trigger>

  <DropdownMenu.Portal>
    <DropdownMenu.Content
      {align}
      sideOffset={6}
      collisionPadding={12}
      class="z-50 min-w-[9.5rem] rounded-lg border border-slate-200 bg-white p-1 text-xs text-slate-700 focus:outline-none"
    >
      {#each items as item, idx (`${item.label}-${idx}`)}
        {#if item.dividerBefore}
          <DropdownMenu.Separator class="my-1 h-px bg-slate-200" />
        {/if}
        <DropdownMenu.Item
          disabled={!!item.disabled}
          onSelect={() => {
            if (!item.disabled) item.onclick?.();
          }}
          class="flex w-full cursor-pointer items-center gap-2 rounded-md px-2.5 py-1.5 text-left font-medium transition-colors duration-150 outline-none select-none data-[disabled]:cursor-not-allowed data-[disabled]:opacity-45 {item.danger
            ? 'text-rose-600 data-[highlighted]:bg-rose-50 data-[highlighted]:text-rose-700'
            : 'text-slate-700 data-[highlighted]:bg-slate-100 data-[highlighted]:text-slate-900'}"
        >
          {#if item.icon}
            {@const Icon = item.icon}
            <Icon size={13} class="shrink-0" aria-hidden="true" />
          {/if}
          <span class="truncate">{item.label}</span>
        </DropdownMenu.Item>
      {/each}
    </DropdownMenu.Content>
  </DropdownMenu.Portal>
</DropdownMenu.Root>
