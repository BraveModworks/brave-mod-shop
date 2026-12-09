<script lang="ts">
  import { onMount } from 'svelte';
  import { ArrowLeft } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { tr, type Message } from '$lib/i18n.svelte';
  import { marketplaceError, marketplaceListing, type MarketplaceDetails } from '$lib/marketplace';

  let { id, onBack }: { id: string; onBack: (id: string) => Promise<void> } = $props();
  let details = $state<MarketplaceDetails | null>(null);
  let busy = $state(true);
  let error = $state<Message | null>(null);
  let heading: HTMLHeadingElement;

  async function load() {
    busy = true;
    error = null;
    details = null;
    try {
      details = await marketplaceListing(id);
    } catch (reason) {
      error = reason === 'notFound' ? 'marketplace.listingMissing' : marketplaceError(reason);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    heading.focus();
    void load();
  });
</script>

<div class="mx-auto flex max-w-[900px] flex-col gap-5 p-6">
  <div>
    <Button variant="ghost" size="sm" onclick={() => onBack(id)}>
      <ArrowLeft aria-hidden="true" />{tr('common.back')}
    </Button>
  </div>
  <header>
    <h1 bind:this={heading} tabindex="-1" class="break-words text-[20px] leading-7 font-semibold">
      {details?.listing.name ?? tr('mod.details')}
    </h1>
    {#if busy || error}
      <p role="status" class="mt-1 text-text-2">{tr(error ?? 'marketplace.loading')}</p>
    {/if}
    {#if error && error !== 'marketplace.listingMissing'}
      <Button class="mt-3" variant="outline" onclick={load}>{tr('marketplace.retry')}</Button>
    {/if}
  </header>
  {#if details}
    {@const { listing, releases } = details}
    <div class="rounded-lg border border-line bg-sunken/70 p-4">
      <p class="font-medium">{tr('marketplace.readOnly')}</p>
      <p class="mt-1 text-text-2">{tr('marketplace.trustNotice')}</p>
    </div>
    <section aria-label={tr('mod.details')} class="rounded-lg border border-line bg-raised p-4">
      <p class="whitespace-pre-wrap break-words font-medium">{listing.summary}</p>
      {#if listing.description}<p class="mt-2 whitespace-pre-wrap break-words text-text-2">{listing.description}</p>{/if}
      {#if listing.authors.length}
        <p class="mt-3 break-words text-text-2">{tr('marketplace.authors', { names: listing.authors.map(author => author.name).join(', ') })}</p>
      {/if}
      <dl class="mt-3 grid gap-2 sm:grid-cols-2">
        <div><dt class="font-medium">{tr('marketplace.license')}</dt><dd class="break-words text-text-2">{listing.license}</dd></div>
        <div><dt class="font-medium">{tr('marketplace.repository')}</dt><dd class="break-all text-text-2">{listing.repository_url}</dd></div>
        {#if listing.tags.length}<div><dt class="font-medium">{tr('marketplace.tags')}</dt><dd class="break-words text-text-2">{listing.tags.join(', ')}</dd></div>{/if}
      </dl>
    </section>
    <section aria-labelledby="marketplace-release-heading">
      <h2 id="marketplace-release-heading" class="mb-2 font-semibold">{tr('marketplace.releaseNotes')}</h2>
      {#if releases === null}
        <p class="text-text-2">{tr('marketplace.releasesUnavailable')}</p>
        <Button class="mt-2" size="sm" variant="outline" onclick={load}>{tr('marketplace.retry')}</Button>
      {:else if releases.length === 0}
        <p class="text-text-2">{tr('marketplace.noReleases')}</p>
      {:else}
        <ul class="divide-y divide-line rounded-lg border border-line bg-raised">
          {#each releases as release}
            <li class="p-4">
              <h3 class="mono break-words font-semibold">{release.version}</h3>
              {#if release.changelog}<p class="mt-1 whitespace-pre-wrap break-words text-text-2">{release.changelog}</p>{/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</div>
