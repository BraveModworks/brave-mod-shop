<script lang="ts">
  import { onMount } from 'svelte';
  import { tr } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import { appendListings, marketplacePage, searchListings, type MarketplaceListing } from '$lib/marketplace';
  import { Button } from '$lib/components/ui/button';
  import { RefreshCw, Search } from '@lucide/svelte';

  let listings = $state<MarketplaceListing[]>([]);
  let nextOffset = $state<number | null>(null);
  let busy = $state(true);
  let error = $state<'unsupported' | 'unavailable' | null>(null);
  let query = $state('');
  let disposed = false;
  let search: HTMLInputElement;
  const visible = $derived.by(() => {
    const matches = searchListings(listings, query);
    return app.prefs.defaultSort === 'name' ? matches.sort((a, b) => a.name.localeCompare(b.name, app.prefs.lang)) : matches;
  });

  async function load(refresh: boolean) {
    const offset = refresh ? 0 : nextOffset;
    if (offset === null) return;
    busy = true;
    error = null;
    if (refresh) { listings = []; nextOffset = null; }
    try {
      const page = await marketplacePage(offset);
      if (!disposed) {
        listings = appendListings(listings, page.listings);
        nextOffset = page.nextOffset;
      }
    } catch (reason) {
      if (!disposed) error = reason === 'unsupported' ? 'unsupported' : 'unavailable';
    } finally {
      if (!disposed) busy = false;
    }
  }

  onMount(() => { void load(true); return () => { disposed = true; }; });

  function onKey(event: KeyboardEvent) {
    if (event.key === '/' && !(event.target as HTMLElement)?.closest('input, textarea, [contenteditable]')
        && !app.paletteOpen) {
      event.preventDefault();
      search?.focus();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="mx-auto flex max-w-[1180px] flex-col gap-6 p-6">
  <header class="flex flex-wrap items-start justify-between gap-4">
    <div>
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.discover')}</h1>
      <p class="text-text-2">{tr('marketplace.description')}</p>
    </div>
    <Button variant="outline" onclick={() => load(true)} disabled={busy}>
      <RefreshCw class="size-4" aria-hidden="true" />{tr('marketplace.refresh')}
    </Button>
  </header>

  <div class="rounded-lg border border-line bg-raised p-4">
    <p class="font-medium">{tr('marketplace.readOnly')}</p>
    <p class="mt-1 max-w-[75ch] text-text-2">{tr('marketplace.trustNotice')}</p>
    <p class="mt-2 max-w-[75ch] text-text-2">{tr('marketplace.nativeModWarning')}</p>
  </div>

  <label class="flex h-9 min-w-0 items-center gap-2 rounded-md border border-line-2 bg-raised px-3 text-text-3 focus-within:border-accent-text">
    <Search class="size-4" aria-hidden="true" />
    <input bind:this={search} bind:value={query} type="search" placeholder={tr('marketplace.searchLoaded')}
      aria-label={tr('marketplace.searchLoaded')} class="min-w-0 flex-1 bg-transparent text-[13px] text-text outline-none placeholder:text-text-3" />
    <kbd class="mono rounded-xs border border-line-2 px-1.5 text-[11px]">/</kbd>
  </label>

  <section aria-labelledby="marketplace-results" aria-busy={busy} class="flex flex-col gap-3">
    <h2 id="marketplace-results" class="font-semibold">{tr('marketplace.listings')}</h2>
    <p role="status" aria-live="polite" class="text-text-2">
      {#if busy}{tr('marketplace.loading')}
      {:else if error}{tr(error === 'unsupported' ? 'marketplace.unsupported' : 'marketplace.unavailable')}
      {:else if listings.length === 0}{tr('marketplace.empty')}
      {:else if visible.length === 0}{tr('marketplace.noMatches')}
      {:else}{tr('marketplace.loadedCount', { count: visible.length })}
      {/if}
    </p>
    {#if error}
      <div><Button variant="outline" disabled={busy} onclick={() => load(listings.length === 0)}>{tr('marketplace.retry')}</Button></div>
    {/if}
    {#if visible.length > 0}
      <ul class="flex flex-col divide-y divide-line overflow-hidden rounded-lg border border-line bg-raised">
        {#each visible as listing (listing.id)}
          <li class="min-w-0 p-4">
            <div class="flex flex-wrap items-baseline justify-between gap-2">
              <h3 class="min-w-0 break-words font-semibold">{listing.name}</h3>
              <span class="text-[12px] text-text-2">{listing.category}</span>
            </div>
            {#if listing.authors.length > 0}
              <p class="mt-1 break-words text-[12px] text-text-2">{tr('marketplace.authors', { names: listing.authors.map(a => a.name).join(', ') })}</p>
            {/if}
            <p class="mt-2 break-words text-text-2">{listing.summary}</p>
            <details class="mt-3">
              <summary class="cursor-pointer text-accent-text">{tr('mod.details')}</summary>
              <p class="mt-2 whitespace-pre-wrap break-words text-text-2">{listing.description}</p>
              <dl class="mt-3 grid gap-2 text-[12px]">
                <div><dt class="font-medium">{tr('marketplace.license')}</dt><dd class="break-words text-text-2">{listing.license}</dd></div>
                <div><dt class="font-medium">{tr('marketplace.repository')}</dt><dd class="break-all text-text-2">{listing.repository_url}</dd></div>
                {#if listing.tags.length > 0}<div><dt class="font-medium">{tr('marketplace.tags')}</dt><dd class="break-words text-text-2">{listing.tags.join(', ')}</dd></div>{/if}
              </dl>
            </details>
          </li>
        {/each}
      </ul>
    {/if}
    {#if nextOffset !== null && !error}
      <div class="flex justify-center"><Button variant="outline" disabled={busy} onclick={() => load(false)}>{tr('marketplace.more')}</Button></div>
    {/if}
  </section>
</div>
