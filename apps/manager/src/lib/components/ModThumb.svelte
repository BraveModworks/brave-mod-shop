<script lang="ts">
  // With no reviewed screenshot, the thumbnail shows which part of Brave the mod changes.
  import { tr } from '$lib/i18n.svelte';
  import { regionLabel } from '$lib/catalog-labels';
  let { region, tint, height = 112, rect, label }: { region: string; tint: string; height?: number; rect?: [number, number, number, number]; label?: string } = $props();
  const R: Record<string, [number, number, number, number]> = {
    vtabs: [0, 22, 22, 78], tabs: [3, 5, 60, 12], toolbar: [0, 0, 100, 22], address: [24, 5, 46, 12], ntp: [30, 42, 40, 24],
    sidebar: [78, 22, 22, 78], downloads: [0, 86, 100, 14], shields: [83, 5, 13, 12], reader: [18, 32, 64, 56]
  };
  const r = $derived(rect ?? R[region] ?? R.toolbar);
  const detailed = $derived(height >= 72);
  const insetClass = $derived(height >= 160 ? 'inset-4' : height >= 72 ? 'inset-2.5' : 'inset-1');
</script>

<div class="relative overflow-hidden rounded-md ring-1 ring-inset ring-white/10" style="height: {height}px; background: linear-gradient(155deg, rgba(255,255,255,0.06), rgba(0,0,0,0.18)), {tint}" role="img" aria-label={label ?? tr('catalog.changesRegion', { region: regionLabel(region) })}>
  <div class="absolute {insetClass} overflow-hidden rounded-[4px] border border-white/15 bg-[#0E1116]/65 shadow-xs">
    {#if detailed}
      <div aria-hidden="true" class="absolute inset-x-0 top-0 flex h-[22%] items-center gap-1 border-b border-white/10 bg-white/[0.04] px-2">
        <span class="h-1.5 w-[18%] rounded-full bg-white/15"></span>
        <span class="h-1.5 w-[14%] rounded-full bg-white/10"></span>
        <span class="ml-auto h-2 w-[36%] rounded-full bg-white/[0.08]"></span>
        <span class="ml-1 flex gap-1">
          <span class="size-1 rounded-full bg-white/20"></span>
          <span class="size-1 rounded-full bg-white/20"></span>
        </span>
      </div>
      <div aria-hidden="true" class="absolute inset-x-[12%] top-[36%] flex flex-col gap-1.5 opacity-45">
        <span class="h-1.5 w-2/5 rounded-full bg-white/15"></span>
        <span class="h-1 w-3/4 rounded-full bg-white/10"></span>
        <span class="h-1 w-3/5 rounded-full bg-white/10"></span>
      </div>
    {:else}
      <div aria-hidden="true" class="absolute inset-x-0 top-0 h-[22%] border-b border-white/10 bg-white/[0.05]"></div>
    {/if}
    <div class="absolute rounded-[2px] bg-[var(--accent)]/90 ring-1 ring-white/30" style="left: {r[0]}%; top: {r[1]}%; width: {r[2]}%; height: {r[3]}%"></div>
  </div>
</div>
