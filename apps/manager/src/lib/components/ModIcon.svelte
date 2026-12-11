<script lang="ts">
  import { marketplaceIcon } from '$lib/marketplace';

  let {
    name,
    iconPath = null,
    iconAlt = null,
    size = 40
  }: {
    name: string;
    iconPath?: string | null;
    iconAlt?: string | null;
    size?: number;
  } = $props();

  let src = $state<string | null>(null);
  let failed = $state(false);

  const initials = $derived(
    name
      .trim()
      .split(/\s+/)
      .slice(0, 2)
      .map((part) => part[0]?.toUpperCase() ?? '')
      .join('') || 'M'
  );

  $effect(() => {
    const path = iconPath;
    src = null;
    failed = false;
    if (!path) return;
    let cancelled = false;
    void marketplaceIcon(path).then((uri) => {
      if (!cancelled && uri) src = uri;
    });
    return () => {
      cancelled = true;
    };
  });
</script>

<span
  class="inline-flex shrink-0 items-center justify-center overflow-hidden rounded-lg border border-line bg-sunken font-semibold text-accent-text select-none"
  style="width: {size}px; height: {size}px; font-size: {Math.max(11, Math.round(size * 0.36))}px"
>
  {#if src && !failed}
    <img {src} alt={iconAlt ?? name} class="size-full object-cover" onerror={() => (failed = true)} />
  {:else}
    <span aria-hidden="true">{initials}</span>
  {/if}
</span>
