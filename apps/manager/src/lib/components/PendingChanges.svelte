<script lang="ts">
  import { app } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { RotateCw, Undo2 } from '@lucide/svelte';
  import { Button } from './ui/button';
  const before = $derived(app.pending?.before.id);
  const after = $derived(app.pending?.after?.id);
  const stopOnly = $derived(!after && app.regular.compatibility !== 'compatible');
</script>

<section class="pending-bar flex max-h-[35vh] shrink-0 flex-wrap items-center gap-x-4 gap-y-2 overflow-auto border-t border-line-2 bg-raised px-5 py-3"
  aria-label={tr('batch.title')}>
  <div class="min-w-0 flex-[1_1_260px]" role="status" aria-atomic="true">
    <p class="text-[13px] font-semibold">{tr('batch.title')}</p>
    <div class="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-[12.5px] text-text-2">
      {#if before}
        <span class="min-w-0 break-words"><span class="mr-1 font-medium text-text">{tr('common.off')}</span> {app.preview(before)?.name ?? before}</span>
      {/if}
      {#if after}
        <span class="min-w-0 break-words"><span class="mr-1 font-medium text-accent-text">{tr('common.on')}</span> {app.preview(after)?.name ?? after}</span>
      {/if}
    </div>
    {#if !app.changesValid}<p class="mt-1 text-[12.5px] text-warn">{tr('batch.stale')}</p>{/if}
  </div>
  <div class="flex flex-wrap items-center gap-2">
    <Button size="sm" variant="ghost" disabled={app.busy} onclick={() => (app.pending = null)}>
      <Undo2 aria-hidden="true" />{tr('batch.discard')}
    </Button>
    <Button size="sm" class="h-auto min-h-8 whitespace-normal" disabled={app.busy || !app.changesValid} onclick={() => app.applyChanges()}>
      {#if !stopOnly}<RotateCw aria-hidden="true" />{/if}
      {tr(stopOnly ? 'native.stopForStock' : 'batch.apply')}
    </Button>
  </div>
</section>

<style>
  .pending-bar { animation: enter 170ms ease-out; }
  @keyframes enter { from { opacity: 0; transform: translateY(5px); } }
</style>
