<script lang="ts">
  import { onMount } from 'svelte';
  import { CircleCheck, Download, RefreshCw } from '@lucide/svelte';
  import { app } from '$lib/app.svelte';
  import { bytes } from '$lib/api';
  import { desktopUpdate } from '$lib/desktopUpdate.svelte';
  import { modUpdates } from '$lib/modUpdates.svelte';
  import ModIcon from '$lib/components/ModIcon.svelte';
  import { Button } from '$lib/components/ui/button';
  import { tr } from '$lib/i18n.svelte';
  import { knownIconFor } from '$lib/marketplace';

  const checkingRuntime = $derived(app.runtimeChecking || app.regular.runtimeLookup === 'checking');

  onMount(() => {
    void modUpdates.opened();
    if (!desktopUpdate.status && !desktopUpdate.busy) void desktopUpdate.check();
  });
</script>

<div class="mx-auto flex max-w-[900px] flex-col gap-5 p-6">
  <header class="flex flex-wrap items-start justify-between gap-3">
    <div>
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.updates')}</h1>
      <p class="text-text-2">{tr('marketplace.managerName')}</p>
    </div>
    <Button variant="outline" onclick={() => modUpdates.check()} disabled={modUpdates.checking || !app.store}>
      <RefreshCw class="size-4" aria-hidden="true" />{tr('marketplace.checkMods')}
    </Button>
  </header>

  <section class="rounded-lg border border-line bg-raised p-4" aria-labelledby="mods-update-heading">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h2 id="mods-update-heading" class="font-semibold">{tr('marketplace.updatesHeading')}</h2>
    </div>
    {#if !modUpdates.automatic}
      <p class="mt-1 text-[12.5px] text-text-2">{tr('modUpdates.off')} <button class="text-accent-text underline" onclick={() => app.go({ name: 'settings', page: 'updates' })}>{tr('modUpdates.change')}</button></p>
    {/if}
    {#if app.regularBlocked && modUpdates.items.length > 0}
      <p role="status" class="mt-2 rounded-md border border-warn/40 bg-warn-soft px-3 py-2 text-[12.5px]">{tr('marketplace.stopBeforeInstall')}</p>
    {/if}
    <div role="status" class="mt-2 text-text-2">
      {#if modUpdates.checking}<p>{tr('settings.checking')}</p>
      {:else if modUpdates.error}<p class="text-err">{tr(modUpdates.error)}</p>
      {:else if !modUpdates.last}<p>{tr('modUpdates.never')}</p>
      {:else if modUpdates.missed}<p class="text-warn">{tr('modUpdates.missed', { count: modUpdates.missed })}</p>
      {:else if !modUpdates.items.length}
        <p class="flex items-center gap-1.5"><CircleCheck class="size-4 text-ok" aria-hidden="true" />{tr('marketplace.noModUpdates')}</p>
      {/if}
      {#if modUpdates.last && !modUpdates.checking}
        <p class="mt-0.5 text-[12px] text-text-3">{tr('modUpdates.lastChecked', { time: new Date(modUpdates.last.at) })}</p>
      {/if}
    </div>
    {#if modUpdates.items.length}
      <ul class="mt-3 flex flex-col divide-y divide-line rounded-md border border-line">
        {#each modUpdates.items as item (item.installed.id)}
          {@const { installed, latest } = item}
          {@const icon = knownIconFor(installed.id)}
          <li class="flex flex-wrap items-center gap-3 p-3">
            <ModIcon name={installed.name} iconPath={icon?.path} iconAlt={icon?.alt} size={40} />
            <div class="min-w-0 flex-1">
              <p class="font-medium">
                {installed.name}
                <span class="mono ml-1.5 text-[12px] font-normal text-text-3">{installed.version} &rarr; {latest.version}</span>
              </p>
              <p class="text-[12px] text-text-3">
                {[latest.builds && tr('marketplace.verifiedForBrave', { builds: latest.builds }), latest.size && bytes(latest.size)].filter(Boolean).join(' · ')}
              </p>
              {#if latest.changelog}
                <p class="mt-1 line-clamp-2 text-[12.5px] text-text-2">{latest.changelog}</p>
              {/if}
            </div>
            <Button size="sm" aria-label={tr('modUpdates.update', { name: installed.name, version: latest.version })} disabled={!!modUpdates.updating || app.busy || app.regularBlocked} onclick={() => modUpdates.install(item)}>
              <Download aria-hidden="true" />{tr(modUpdates.updating === installed.id ? 'common.updating' : 'common.update')}
            </Button>
          </li>
        {/each}
      </ul>
    {:else if !modUpdates.checking}
      <div class="mt-3">
        <Button size="sm" variant="outline" onclick={() => app.go({ name: 'discover' })}>{tr('installed.browse')}</Button>
      </div>
    {/if}
  </section>

  <section class="rounded-lg border border-line bg-raised p-4" aria-labelledby="desktop-update-heading">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h2 id="desktop-update-heading" class="font-semibold">{tr('marketplace.desktopSection')}</h2>
      <Button size="sm" variant="outline" disabled={desktopUpdate.busy} onclick={() => desktopUpdate.check()}>
        <RefreshCw class="size-3.5" aria-hidden="true" />{tr('settings.checkUpdates')}
      </Button>
    </div>
    <p class="mt-1.5 text-[13px] text-text-2">
      {tr('marketplace.currentVersion', { version: desktopUpdate.current })}
    </p>
    {#if desktopUpdate.status?.version}
      <p role="status" class="mt-2 font-medium text-accent-text">
        {tr('appUpdate.availableDescription', { version: desktopUpdate.status.version, current: desktopUpdate.status.current })}
      </p>
      <div class="mt-3 flex flex-wrap gap-2">
        <Button size="sm" disabled={desktopUpdate.busy || app.regularBlocked || app.busy} onclick={() => desktopUpdate.install()}>
          {desktopUpdate.action}
        </Button>
        {#if desktopUpdate.status.manual}<p class="self-center text-[12.5px] text-text-2">{tr('appUpdate.packageHint')}</p>{/if}
      </div>
    {:else if desktopUpdate.message}
      <p role="status" class="mt-1.5 text-[12.5px] text-text-2">{desktopUpdate.text}</p>
    {/if}
  </section>

  {#if app.regular.available}
    <section class="rounded-lg border border-line bg-raised p-4" aria-labelledby="runtime-update-heading">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h2 id="runtime-update-heading" class="font-semibold">{tr('marketplace.runtimeSection')}</h2>
        <Button size="sm" variant="outline" disabled={checkingRuntime || app.busy || app.regular.runtimeLookup === 'disabled' || !['compatible', 'unsupported'].includes(app.regular.compatibility)} onclick={() => app.checkRuntime()}>
          <RefreshCw class="size-3.5" aria-hidden="true" />{tr(checkingRuntime ? 'settings.checking' : 'marketplace.runtimeCheck')}
        </Button>
      </div>
      <p class="mt-1.5 text-[13px] text-text-2">
        {#if app.regular.sessionBuild}
          {tr('native.activeBuild', { build: app.regular.sessionBuild })}
        {/if}
        {#if app.regular.runtimeRevision}
          {tr('marketplace.runtimeCurrent', { revision: app.regular.runtimeRevision })}
        {:else if !app.regular.id}
          {tr('marketplace.runtimeNotActive')}
        {/if}
      </p>
      <p role="status" class="mt-1.5 text-[12.5px] text-text-2">{app.runtimeCompatibilityText}</p>
      {#if app.regular.runtimeTrust}
        <p class="mt-1 text-[12px] text-text-3">{tr(`native.runtimeTrust.${app.regular.runtimeTrust}`)}</p>
      {/if}
      {#if app.regular.groupBorder === false && app.regular.capabilities?.includes('ui.tab-groups')}
        <p class="mt-1 text-[12px] text-text-3">{tr('native.groupBorderUnavailable')}</p>
      {/if}
      {#if app.regular.compatibility === 'compatible' && app.regular.runtimeLookup === 'failed'}
        <p role="status" class="mt-1.5 text-[12.5px] text-text-2">{tr('native.runtimeCheckFailed')}</p>
      {:else if app.runtimeChecked}
        <p role="status" class="mt-1.5 text-[12.5px] text-text-2">{tr('marketplace.runtimeChecked')}</p>
      {/if}
      {#if app.runtimeStaged}
        <div class="mt-3 flex flex-wrap items-center gap-2">
          <p class="text-[13px]">{tr('native.runtimeStaged', { build: app.regular.installedBuild ?? '' })}</p>
          <Button size="sm" disabled={app.busy} onclick={() => app.chooseRuntimeMod()}>{tr('nav.installed')}</Button>
        </div>
      {:else if app.canRestartRuntime}
        <div class="mt-3">
          <Button size="sm" disabled={app.busy} onclick={() => app.restartRuntime()}>{tr('native.restartConfirm')}</Button>
        </div>
      {/if}
    </section>
  {/if}
</div>
