<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { tr, type Message } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import {
    appendListings,
    compareSemver,
    latestRelease,
    marketplaceError,
    marketplaceInstall,
    marketplaceListing,
    marketplacePage,
    marketplaceStatus,
    searchListings,
    type MarketplaceListing
  } from '$lib/marketplace';
  import { lastListings, rememberListings } from '$lib/discoverCache';
  import ModIcon from '$lib/components/ModIcon.svelte';
  import { Button } from '$lib/components/ui/button';
  import MarketplaceMod from './MarketplaceMod.svelte';
  import { Download, RefreshCw, Search, ShieldAlert } from '@lucide/svelte';

  let listings = $state<MarketplaceListing[]>(lastListings());
  let nextOffset = $state<number | null>(null);
  let busy = $state(true);
  let downloadsAdvertised = $state(false);
  let error = $state<Message | null>(null);
  let installingId = $state<string | null>(null);
  let latestVersions = $state<Record<string, { id: string; version: string }>>({});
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
      const [status, page] = await Promise.all([
        offset === 0 ? marketplaceStatus().catch(() => null) : Promise.resolve(null),
        marketplacePage(offset)
      ]);
      if (offset === 0) rememberListings(page.listings);
      if (!disposed) {
        if (status) downloadsAdvertised = status.downloadsAdvertised;
        listings = offset === 0 ? page.listings : appendListings(listings, page.listings);
        nextOffset = page.nextOffset;
        if (downloadsAdvertised) void loadVersions(page.listings);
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

  /** Fills in each card's version, one listing at a time and only while Discover is open. */
  async function loadVersions(items: MarketplaceListing[]) {
    for (const { id } of items) {
      if (disposed) return;
      if (latestVersions[id]) continue;
      try {
        const latest = latestRelease((await marketplaceListing(id)).releases);
        if (latest) latestVersions[id] = { id: latest.id, version: latest.version };
      } catch (reason) {
        if (marketplaceError(reason) === 'marketplace.unavailable') return;
      }
    }
  }

  async function installFromCard(listing: MarketplaceListing) {
    if (installingId || app.busy || app.regularBlocked) return;
    installingId = listing.id;
    try {
      let release = latestVersions[listing.id];
      if (!release) {
        const latest = latestRelease((await marketplaceListing(listing.id)).releases);
        if (latest) release = { id: latest.id, version: latest.version };
      }
      if (!release) {
        app.notify(tr('marketplace.noReleases'), true);
        return;
      }
      const next = await app.run(
        () => marketplaceInstall(listing.id, release.id),
        tr('marketplace.installedSuccess', { name: listing.name })
      );
      if (next) app.go({ name: 'installed', id: listing.id });
    } catch (reason) {
      app.notify(tr(marketplaceError(reason)), true);
    } finally {
      installingId = null;
    }
  }

  onMount(() => {
    void load(0);
    return () => { disposed = true; };
  });

  async function back(id: string) {
    app.go({ name: 'discover' });
    await tick();
    const button = document.getElementById(`listing-${id}`);
    (button ?? search)?.focus();
    button?.closest('li')?.scrollIntoView({ block: 'nearest' });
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
<div class="mx-auto flex max-w-[1180px] flex-col gap-5 p-6">
  <header class="flex flex-wrap items-end justify-between gap-x-6 gap-y-3">
    <div>
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.discover')}</h1>
      <p class="text-text-2">{tr('marketplace.description')}</p>
    </div>
    <div class="flex min-w-0 flex-1 basis-72 items-center justify-end gap-2">
      <label class="flex h-9 min-w-0 max-w-sm flex-1 items-center gap-2 rounded-md border border-line-2 bg-raised px-3 text-text-3 transition-colors duration-[var(--dur-fast)] focus-within:border-accent-text hover:border-text-3">
        <Search class="size-4 shrink-0" aria-hidden="true" />
        <input bind:this={search} bind:value={query} type="search" placeholder={tr('marketplace.searchLoaded')}
          aria-label={tr('marketplace.searchLoaded')} class="min-w-0 flex-1 bg-transparent text-[13px] text-text outline-none placeholder:text-text-3" />
        <kbd class="mono rounded-xs border border-line-2 px-1.5 text-[11px]">/</kbd>
      </label>
      <Button variant="outline" size="icon" title={tr('marketplace.refresh')} aria-label={tr('marketplace.refresh')} onclick={() => load(0)} disabled={busy}>
        <RefreshCw class="size-4 {busy ? 'animate-spin' : ''}" aria-hidden="true" />
      </Button>
    </div>
  </header>

  <div class="flex gap-3 rounded-lg border border-line bg-sunken/70 px-4 py-3 text-[12.5px] leading-[18px] text-text-2">
    <ShieldAlert class="mt-px size-4 shrink-0 text-warn" aria-hidden="true" />
    <div class="flex flex-col gap-1">
      <p>{tr(downloadsAdvertised ? 'marketplace.installHelp' : 'marketplace.trustNotice')}</p>
      <p>{tr('marketplace.nativeModWarning')}</p>
    </div>
  </div>

  <section aria-labelledby="marketplace-results" aria-busy={busy} class="flex flex-col gap-3">
    <div class="flex flex-wrap items-baseline justify-between gap-x-4">
      <h2 id="marketplace-results" class="text-[15px] font-semibold">{tr('marketplace.listings')}</h2>
      <p role="status" aria-live="polite" class="text-[12.5px] {error ? 'text-err' : 'text-text-3'}">
        {#if error}{tr(error)}
        {:else if visible.length > 0}{tr('marketplace.loadedCount', { count: visible.length })}
        {:else if busy}{tr('marketplace.loading')}
        {:else if listings.length === 0}{tr('marketplace.empty')}
        {:else}{tr('marketplace.noMatches')}
        {/if}
      </p>
    </div>
    {#if error}
      <div><Button variant="outline" disabled={busy} onclick={() => load(retryOffset)}>{tr('marketplace.retry')}</Button></div>
    {/if}
    {#if visible.length > 0}
      <ul class="grid grid-cols-[repeat(auto-fill,minmax(min(100%,330px),1fr))] gap-3">
        {#each visible as listing (listing.id)}
          {@const installed = app.preview(listing.id)}
          {@const latest = latestVersions[listing.id]}
          {@const hasUpdate = !!installed && !!latest && compareSemver(latest.version, installed.version) > 0}
          <li class="group relative isolate flex min-w-0 flex-col gap-3 rounded-xl border border-line bg-raised p-4 transition-colors duration-[var(--dur-fast)] hover:border-line-2 hover:bg-hover/60">
            <div class="flex items-center gap-3.5">
              <ModIcon name={listing.name} iconPath={listing.icon_path} iconAlt={listing.icon_alt} size={46} />
              <div class="min-w-0 flex-1">
                <h3 class="min-w-0 break-words text-[14px] leading-5 font-semibold">
                  <button id="listing-{listing.id}" class="listing-link text-left transition-colors duration-[var(--dur-fast)] group-hover:text-accent-text"
                    onclick={() => app.go({ name: 'mod', id: listing.id })}>{listing.name}</button>
                </h3>
                {#if listing.authors.length > 0}
                  <p class="truncate text-[12px] text-text-3">{tr('marketplace.authors', { names: listing.authors.map(a => a.name).join(', ') })}</p>
                {/if}
              </div>
            </div>
            <p class="line-clamp-3 break-words text-text-2" title={listing.summary}>{listing.summary}</p>
            <div class="mt-auto flex min-h-8 items-center justify-between gap-2">
              <div class="flex min-w-0 flex-wrap items-center gap-1.5 text-[11.5px]">
                <span class="rounded-xs bg-sunken px-1.5 py-0.5 text-text-2">{listing.category}</span>
                {#if hasUpdate && latest}
                  <span class="rounded-xs bg-accent-soft px-1.5 py-0.5 text-accent-text">{tr('marketplace.updateTo', { version: latest.version })}</span>
                {:else}
                  {#if installed}<span class="rounded-xs bg-ok-soft px-1.5 py-0.5 text-ok">{tr('common.installed')}</span>{/if}
                  {#if latest}<span class="mono text-text-3">{latest.version}</span>{/if}
                {/if}
              </div>
              {#if downloadsAdvertised}
                <div class="relative z-10 flex shrink-0 items-center gap-2">
                  {#if hasUpdate && latest}
                    <Button size="sm" disabled={!!installingId || app.busy || app.regularBlocked} onclick={() => installFromCard(listing)}>
                      <Download aria-hidden="true" />{installingId === listing.id ? tr('marketplace.installing') : tr('common.update')}
                    </Button>
                  {:else if installed}
                    <Button size="sm" variant="ghost" onclick={() => app.go({ name: 'installed', id: listing.id })}>
                      {tr('marketplace.openInstalled')}
                    </Button>
                  {:else}
                    <Button size="sm" variant="outline" disabled={!!installingId || app.busy || app.regularBlocked} onclick={() => installFromCard(listing)}>
                      <Download aria-hidden="true" />{installingId === listing.id ? tr('marketplace.installing') : tr('common.install')}
                    </Button>
                  {/if}
                </div>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {:else if busy}
      <!-- Same size as the real cards, so nothing moves when they arrive. -->
      <div aria-hidden="true" class="grid grid-cols-[repeat(auto-fill,minmax(min(100%,330px),1fr))] gap-3">
        {#each { length: 6 }, i (i)}
          <div class="flex h-[164px] flex-col gap-3 rounded-xl border border-line bg-raised p-4">
            <div class="flex items-center gap-3.5"><span class="size-[46px] rounded-lg bg-active"></span><span class="h-2.5 w-2/5 rounded-full bg-active"></span></div>
            <span class="h-2.5 w-11/12 rounded-full bg-active"></span><span class="h-2.5 w-3/5 rounded-full bg-active"></span>
          </div>
        {/each}
      </div>
    {/if}
    {#if nextOffset !== null && !error}
      {@const offset = nextOffset}
      <div class="flex justify-center"><Button variant="outline" disabled={busy} onclick={() => load(offset)}>{tr('marketplace.more')}</Button></div>
    {/if}
  </section>
</div>
{/if}

<style>
  /* Extend the title's native button to the card. The action stays above it,
     including when its disabled button ignores pointer events. */
  .listing-link::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: var(--radius-xl);
    cursor: pointer;
  }
  .listing-link:focus-visible { outline: none; }
  .listing-link:focus-visible::after {
    outline: 2px solid var(--accent-text);
    outline-offset: -3px;
  }
</style>
