<script>
  let { variant = 'list', rows = 3 } = $props();
</script>

{#if variant === 'stats'}
  <div
    class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-5"
    aria-busy="true"
    aria-label="加载中"
  >
    {#each Array(4) as _, i (i)}
      <div
        class="bg-white border border-slate-200 rounded-lg p-5 flex items-center justify-between animate-pulse"
      >
        <div class="space-y-2.5 flex-1">
          <div class="h-3 w-20 bg-slate-200 rounded"></div>
          <div class="h-7 w-16 bg-slate-200 rounded"></div>
          <div class="h-3 w-28 bg-slate-100 rounded"></div>
        </div>
        <div class="w-10 h-10 rounded-md bg-slate-100 border border-slate-200 shrink-0"></div>
      </div>
    {/each}
  </div>
{:else if variant === 'page'}
  <div class="space-y-6 animate-pulse" aria-busy="true" aria-label="加载中">
    <div class="bg-white border border-slate-200 rounded-lg p-6 flex items-center justify-between">
      <div class="space-y-2">
        <div class="h-4 w-28 bg-slate-200 rounded"></div>
        <div class="h-3 w-56 bg-slate-100 rounded"></div>
      </div>
      <div class="h-8 w-24 bg-slate-200 rounded-md"></div>
    </div>
    <div class="space-y-3">
      {#each Array(rows) as _, i (i)}
        <div class="bg-white border border-slate-200 rounded-lg p-5 space-y-2.5">
          <div class="h-4 w-44 bg-slate-200 rounded"></div>
          <div class="h-3 w-72 bg-slate-100 rounded"></div>
        </div>
      {/each}
    </div>
  </div>
{:else}
  <div class="space-y-3 animate-pulse" aria-busy="true" aria-label="加载中">
    {#each Array(rows) as _, i (i)}
      <div
        class="bg-white border border-slate-200 rounded-lg p-5 flex items-center justify-between gap-4"
      >
        <div class="space-y-2 flex-1 min-w-0">
          <div class="h-4 w-40 bg-slate-200 rounded"></div>
          <div class="h-3 w-64 max-w-full bg-slate-100 rounded"></div>
        </div>
        <div class="flex items-center gap-2 shrink-0">
          <div class="h-8 w-16 bg-slate-100 rounded-md"></div>
          <div class="h-8 w-8 bg-slate-100 rounded-md"></div>
        </div>
      </div>
    {/each}
  </div>
{/if}
