<script lang="ts">
  import { onMount } from 'svelte';
  import { ArrowLeft, CheckCircle2, Download } from '@lucide/svelte';
  import { app } from '$lib/app.svelte';
  import { bytes } from '$lib/api';
  import ModIcon from '$lib/components/ModIcon.svelte';
  import { Button } from '$lib/components/ui/button';
  import { tr, type Message } from '$lib/i18n.svelte';
  import {
    compareSemver,
    latestRelease as newestRelease,
    marketplaceError,
    marketplaceInstall,
    marketplaceListing,
    marketplaceStatus,
    type MarketplaceDetails,
    type MarketplaceRelease
  } from '$lib/marketplace';

  let { id, onBack }: { id: string; onBack: (id: string) => Promise<void> } = $props();
  let details = $state<MarketplaceDetails | null>(null);
  let downloadsAdvertised = $state(false);
  let busy = $state(true);
  let installingVersion = $state<string | null>(null);
  let error = $state<Message | null>(null);
  let heading: HTMLHeadingElement;

  const installed = $derived(app.preview(id));
  const latestRelease = $derived(newestRelease(details?.releases ?? null) ?? details?.releases?.[0] ?? null);
  const updateAvailable = $derived(
    !!installed && !!latestRelease && compareSemver(latestRelease.version, installed.version) > 0
  );

  async function load() {
    busy = true;
    error = null;
    details = null;
    try {
      const [status, item] = await Promise.all([
        marketplaceStatus().catch(() => ({ downloadsAdvertised: false, distributionAdvertised: false })),
        marketplaceListing(id)
      ]);
      downloadsAdvertised = status.downloadsAdvertised;
      details = item;
    } catch (reason) {
      error = reason === 'notFound' ? 'marketplace.listingMissing' : marketplaceError(reason);
    } finally {
      busy = false;
    }
  }

  async function installRelease(release: MarketplaceRelease) {
    if (!details || !release.id || installingVersion || app.busy || app.regularBlocked) return;
    installingVersion = release.id;
    try {
      const next = await app.run(
        () => marketplaceInstall(details!.listing.id, release.id!),
        tr('marketplace.installedSuccess', { name: details.listing.name })
      );
      if (next) app.go({ name: 'installed', id: details.listing.id });
    } catch (reason) {
      app.notify(tr(marketplaceError(reason)), true);
    } finally {
      installingVersion = null;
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
  <header class="flex flex-wrap items-start justify-between gap-4">
    <div class="flex min-w-0 items-start gap-4">
      {#if details}
        <ModIcon name={details.listing.name} iconPath={details.listing.icon_path} iconAlt={details.listing.icon_alt} size={56} />
      {/if}
      <div class="min-w-0">
        <h1 bind:this={heading} tabindex="-1" class="break-words text-[20px] leading-7 font-semibold">
          {details?.listing.name ?? tr('mod.details')}
        </h1>
        {#if latestRelease}
          <p class="mt-0.5 flex flex-wrap items-center gap-2 text-[12.5px] text-text-2">
            <span class="mono">{tr('marketplace.latestVersion', { version: latestRelease.version })}</span>
            {#if latestRelease.channel}
              <span class="rounded-xs bg-sunken px-1.5 py-0.5 text-[11px]">{latestRelease.channel}</span>
            {/if}
            {#if latestRelease.byte_length}
              <span>{bytes(latestRelease.byte_length)}</span>
            {/if}
          </p>
        {/if}
      </div>
    </div>
    {#if details && downloadsAdvertised && latestRelease?.id}
      <div class="flex flex-wrap items-center gap-2">
        {#if updateAvailable}
          <Button disabled={!!installingVersion || app.busy || app.regularBlocked} onclick={() => installRelease(latestRelease)}>
            <Download aria-hidden="true" />{installingVersion === latestRelease.id ? tr('marketplace.installing') : tr('marketplace.updateTo', { version: latestRelease.version })}
          </Button>
        {:else if installed}
          <span class="flex items-center gap-1.5 rounded-md bg-ok-soft px-2.5 py-1.5 text-[12.5px] font-medium text-ok">
            <CheckCircle2 class="size-4" aria-hidden="true" />{tr('common.installed')}
          </span>
          <Button variant="outline" onclick={() => app.go({ name: 'installed', id })}>
            {tr('marketplace.openInstalled')}
          </Button>
        {:else}
          <Button disabled={!!installingVersion || app.busy || app.regularBlocked} onclick={() => installRelease(latestRelease)}>
            <Download aria-hidden="true" />{installingVersion === latestRelease.id ? tr('marketplace.installing') : tr('common.install')}
          </Button>
        {/if}
      </div>
    {/if}
    {#if busy || error}
      <p role="status" class="w-full text-text-2">{tr(error ?? 'marketplace.loading')}</p>
    {/if}
    {#if error && error !== 'marketplace.listingMissing'}
      <Button variant="outline" onclick={load}>{tr('marketplace.retry')}</Button>
    {/if}
  </header>
  {#if details}
    {@const { listing, releases } = details}
    {#if app.regularBlocked}
      <p role="status" class="rounded-lg border border-warn/40 bg-warn-soft px-4 py-3 text-[13px]">{tr('marketplace.stopBeforeInstall')}</p>
    {/if}
    <div class="rounded-lg border border-line bg-sunken/70 p-4">
      <p class="font-medium">{tr(downloadsAdvertised ? 'marketplace.managerName' : 'marketplace.readOnly')}</p>
      <p class="mt-1 text-text-2">{tr(downloadsAdvertised ? 'marketplace.installHelp' : 'marketplace.trustNotice')}</p>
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
          {#each releases as release (release.id ?? release.version)}
            {@const builds = release.verified_builds?.map(b => b.brave).filter(Boolean).join(', ')}
            <li class="p-4">
              <div class="flex flex-wrap items-baseline justify-between gap-2">
                <div class="flex flex-wrap items-center gap-2">
                  <h3 class="mono break-words font-semibold">{release.version}</h3>
                  {#if release.channel}<span class="rounded-xs bg-sunken px-1.5 py-0.5 text-[11px] text-text-2">{release.channel}</span>{/if}
                  {#if release.byte_length}<span class="text-[12px] text-text-3">{bytes(release.byte_length)}</span>{/if}
                </div>
                {#if downloadsAdvertised && release.id && (!installed || compareSemver(release.version, installed.version) > 0)}
                  <Button size="sm" variant="outline" disabled={!!installingVersion || app.busy || app.regularBlocked} onclick={() => installRelease(release)}>
                    <Download aria-hidden="true" />{installingVersion === release.id ? tr('marketplace.installing') : tr(installed ? 'common.update' : 'common.install')}
                  </Button>
                {/if}
              </div>
              {#if builds}<p class="mt-1 text-[12px] text-text-3">{tr('marketplace.verifiedForBrave', { builds })}</p>{/if}
              {#if release.changelog}<p class="mt-1.5 whitespace-pre-wrap break-words text-text-2">{release.changelog}</p>{/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</div>
