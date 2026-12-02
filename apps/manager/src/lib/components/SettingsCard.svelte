<script lang="ts">
  // Summary of a mod's settings in Installed; the form itself is on the mod's own settings page.
  import { tr } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import { Button } from '$lib/components/ui/button';
  import { SlidersHorizontal } from '@lucide/svelte';
  let { id, count, changed = 0, note = '' }: { id: string; count: number; changed?: number; note?: string } = $props();
</script>

<section aria-labelledby="set-{id}" class="flex flex-wrap items-center gap-3 rounded-lg border border-line bg-raised p-3.5">
  <SlidersHorizontal class="size-4 shrink-0 text-text-3" aria-hidden="true" />
  <div class="min-w-0 flex-1">
    <h3 id="set-{id}" class="font-medium">{tr('nav.settings')}</h3>
    <p class="text-[12.5px] text-text-3">
      {#if count === 0}{tr('mod.noSettings')}{:else}{tr('mod.settingsCount', { count })}{changed ? ' · ' + tr('mod.settingsChanged', { count: changed }) : ''}{note ? ` · ${note}` : ''}{/if}
    </p>
  </div>
  {#if count}<Button size="sm" variant="outline" onclick={() => app.go({ name: 'modSettings', id })}>{tr('mod.openSettings')}</Button>{/if}
</section>
