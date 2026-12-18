<script>
  import { Tooltip } from 'bits-ui';

  let { text = '', clamp = 1, className = '', as = 'span' } = $props();

  let clampClass = $derived(clamp === 2 ? 'line-clamp-2' : 'truncate');
</script>

{#if text}
  <Tooltip.Root delayDuration={250}>
    <Tooltip.Trigger
      class="max-w-full text-left cursor-inherit bg-transparent border-0 p-0 inline-block min-w-0 {className}"
    >
      {#if as === 'p'}
        <p class="{clampClass} m-0" title={text}>{text}</p>
      {:else if as === 'div'}
        <div class={clampClass} title={text}>{text}</div>
      {:else}
        <span class="{clampClass} block" title={text}>{text}</span>
      {/if}
    </Tooltip.Trigger>
    <Tooltip.Portal>
      <Tooltip.Content
        sideOffset={6}
        collisionPadding={12}
        class="z-50 max-w-sm rounded-md border border-slate-200 bg-slate-900 px-2.5 py-1.5 text-[11px] leading-relaxed text-slate-50 break-all"
      >
        {text}
      </Tooltip.Content>
    </Tooltip.Portal>
  </Tooltip.Root>
{/if}
