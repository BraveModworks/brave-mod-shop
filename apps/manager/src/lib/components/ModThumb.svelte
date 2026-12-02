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
</script>

<div class="relative overflow-hidden rounded-md" style="height: {height}px; background: {tint}" role="img" aria-label={label ?? tr('catalog.changesRegion', { region: regionLabel(region) })}>
  <div class="absolute inset-3 rounded-xs border border-white/15 bg-black/20">
    <div class="absolute rounded-xs bg-primary/85" style="left: {r[0]}%; top: {r[1]}%; width: {r[2]}%; height: {r[3]}%"></div>
  </div>
</div>
