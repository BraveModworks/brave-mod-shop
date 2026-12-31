<script lang="ts">
  import { includesMod, sameSet, startsBrave, type Selection } from '$lib/braveChanges';
  import { app } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { Play, RotateCw, Undo2 } from '@lucide/svelte';
  import { Button } from './ui/button';
  const pending = $derived(app.pending!);
  const conflict = $derived(pending.plan?.conflicts[0]);
  // Brave on Linux gets its stock layout back while it stays open.
  const stopOnly = $derived(!pending.requested.length && (app.linux || app.regular.compatibility !== 'compatible'));
  const starts = $derived(startsBrave(app.regular));
  const removed = $derived(pending.active.filter(mod => !includesMod(pending.selected, mod)));
  const paused = $derived(pending.requested.filter(mod => !includesMod(pending.selected, mod)));
  const names = (mods: Selection[]) => mods.map(mod => app.preview(mod.id)?.name ?? mod.id).join(' · ');
  let remember = $state(false);
</script>

<section class="pending-bar flex max-h-[40vh] shrink-0 flex-wrap items-center gap-x-4 gap-y-2 overflow-auto border-t border-line-2 bg-raised px-5 py-3"
  aria-label={tr('batch.title')}>
  <div class="min-w-0 flex-[1_1_300px] break-words text-[12.5px] text-text-2">
    <div role="status" aria-atomic="true">
      <p class="text-[13px] font-semibold text-text">{tr('batch.title')}</p>
      {#if removed.length}
        <p><span class="mr-1 font-medium text-text">{tr('common.off')}</span> {names(removed)}</p>
      {/if}
      {#if pending.selected.length}
        <p><span class="mr-1 font-medium text-accent-text">{tr('planner.selection')}</span> {names(pending.selected)}</p>
      {/if}
      {#if paused.length}
        <p><span class="mr-1 font-medium text-warn">{tr('planner.paused')}</span> {names(paused)}</p>
      {/if}
      {#if app.stale || pending.error}
        <p class="mt-1 text-warn">{pending.error || tr('batch.stale')}</p>
      {:else if pending.selected.length && !pending.plan}
        <p>{tr('planner.checking')}</p>
      {:else if pending.plan?.blocked.length}
        {#each pending.plan.blocked as block}
          <p class="mt-1 text-warn">{app.preview(block.id)?.name ?? block.id} · {tr(`planner.${block.reason}`)}</p>
        {/each}
      {:else if !conflict && !app.changesValid}
        <p class="mt-1 text-warn">{tr(sameSet(pending.selected, pending.active) ? 'planner.unchanged' : 'batch.stale')}</p>
      {/if}
    </div>
    {#if conflict && !app.stale}
      {@const choice = conflict}
      <fieldset class="mt-2 min-w-0 border-t border-line pt-1">
        <legend class="pr-2 font-medium text-warn">{tr('planner.choose', { slot: tr(`planner.${choice.slot}`) })}</legend>
        <label class="mb-2 flex items-center gap-2">
          <input type="checkbox" class="accent-current" bind:checked={remember} />{tr('planner.remember')}
        </label>
        <div class="flex flex-wrap gap-2">
          {#each choice.ids as id (id)}
            {@const mod = app.preview(id)}
            <Button size="sm" variant="outline" class="h-auto min-h-8 max-w-full flex-wrap whitespace-normal break-all"
              disabled={app.busy} onclick={() => { app.resolve(choice, id, remember); remember = false; }}>
              {mod?.name ?? id} · {mod?.version} {mod && app.isActive(mod) ? '· ' + tr('common.active') : ''}
              <span class="mono text-[11px] text-text-3">{id}</span>
            </Button>
          {/each}
        </div>
      </fieldset>
    {/if}
  </div>
  <div class="flex flex-wrap items-center gap-2">
    {#if paused.length && !app.stale}
      <Button size="sm" variant="outline" disabled={app.busy} onclick={() => app.reconsider()}>{tr('planner.reconsider')}</Button>
    {/if}
    <Button size="sm" variant="ghost" disabled={app.busy} onclick={() => (app.pending = null)}>
      <Undo2 aria-hidden="true" />{tr('batch.discard')}
    </Button>
    <Button size="sm" class="h-auto min-h-8 whitespace-normal" disabled={app.busy || !app.changesValid} onclick={() => app.applyChanges()}>
      {#if starts}<Play aria-hidden="true" />{:else if !stopOnly}<RotateCw aria-hidden="true" />{/if}
      {tr(stopOnly ? 'native.stopForStock' : starts ? 'batch.applyStart' : 'batch.apply')}
    </Button>
  </div>
</section>

<style>
  .pending-bar { animation: enter 170ms ease-out; }
  @keyframes enter { from { opacity: 0; transform: translateY(5px); } }
</style>
