<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { tr, type Message } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import { appendListings, marketplaceError, marketplacePage, searchListings, type MarketplaceListing } from '$lib/marketplace';
  import { Button } from '$lib/components/ui/button';
  import MarketplaceMod from './MarketplaceMod.svelte';
  import { RefreshCw, Search } from '@lucide/svelte';

  let listings = $state<MarketplaceListing[]>([]);
  let nextOffset = $state<number | null>(null);
  let busy = $state(true);
  let error = $state<Message | null>(null);
  let retryOffset = 0;
  let query = $state('');
  let disposed = false;
  let search = $state<HTMLInputElement>();
  const detailId = $derived(app.route.name === 'mod' ? app.route.id : undefined);
  const visible = $derived.by(() => {
    const matches = searchListings(listings, query);
    return app.prefs.defaultSort === 'name' ? matches.sort((a, b) => a.name.localeCompare(b.name, app.prefs.lang)) : matches;
  });

  async function load(offset: number) {
    busy = true;
    error = null;
    try {
      const page = await marketplacePage(offset);
      if (!disposed) {
        listings = offset === 0 ? page.listings : appendListings(listings, page.listings);
        nextOffset = page.nextOffset;
      }
    } catch (reason) {
      if (!disposed) {
        retryOffset = offset;
        error = marketplaceError(reason);
      }
    } finally {
      if (!disposed) busy = false;
    }
  }

  onMount(() => {
    void load(0);
    return () => { disposed = true; };
  });

  async function back(id: string) {
    app.go({ name: 'discover' });
    await tick();
    (document.getElementById(`listing-${id}`) ?? search)?.focus();
  }

  function onKey(event: KeyboardEvent) {
    if (!detailId && event.key === '/' && !(event.target as HTMLElement)?.closest('input, textarea, [contenteditable]')
        && !app.paletteOpen) {
      event.preventDefault();
      search?.focus();
    }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if detailId}
  {#key detailId}<MarketplaceMod id={detailId} onBack={back} />{/key}
{:else}
<div class="mx-auto flex max-w-[1180px] flex-col gap-6 p-6">
  <header class="flex flex-wrap items-start justify-between gap-4">
    <div>
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.discover')}</h1>
      <p class="text-text-2">{tr('marketplace.description')}</p>
    </div>
    <Button variant="outline" onclick={() => load(0)} disabled={busy}>
      <RefreshCw class="size-4" aria-hidden="true" />{tr('marketplace.refresh')}
    </Button>
  </header>

  <div class="rounded-lg border border-line bg-sunken/70 p-4">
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
      {:else if error}{tr(error)}
      {:else if listings.length === 0}{tr('marketplace.empty')}
      {:else if visible.length === 0}{tr('marketplace.noMatches')}
      {:else}{tr('marketplace.loadedCount', { count: visible.length })}
      {/if}
    </p>
    {#if error}
      <div><Button variant="outline" disabled={busy} onclick={() => load(retryOffset)}>{tr('marketplace.retry')}</Button></div>
    {/if}
    {#if visible.length > 0}
      <ul class="flex flex-col divide-y divide-line overflow-hidden rounded-lg border border-line bg-raised">
        {#each visible as listing (listing.id)}
          <li class="min-w-0 p-4 transition-colors duration-[var(--dur-fast)] hover:bg-hover/50">
            <div class="flex flex-wrap items-baseline justify-between gap-2">
              <h3 class="min-w-0 break-words font-semibold">
                <button id="listing-{listing.id}" class="text-left text-accent-text hover:underline"
                  onclick={() => app.go({ name: 'mod', id: listing.id })}>{listing.name}</button>
              </h3>
              <span class="text-[12px] text-text-2">{listing.category}</span>
            </div>
            {#if listing.authors.length > 0}
              <p class="mt-1 break-words text-[12px] text-text-2">{tr('marketplace.authors', { names: listing.authors.map(a => a.name).join(', ') })}</p>
            {/if}
            <p class="mt-2 break-words text-text-2">{listing.summary}</p>
          </li>
        {/each}
      </ul>
    {/if}
    {#if nextOffset !== null && !error}
      {@const offset = nextOffset}
      <div class="flex justify-center"><Button variant="outline" disabled={busy} onclick={() => load(offset)}>{tr('marketplace.more')}</Button></div>
    {/if}
  </section>
</div>
{/if}
