<script lang="ts">
  import { app } from '$lib/app.svelte';
  import { untrack } from 'svelte';
  import { setLocale, tr } from '$lib/i18n.svelte';
  import { recoveryCopy, startsBrave } from '$lib/braveChanges';
  import TitleBar from '$lib/components/TitleBar.svelte';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import CommandPalette from '$lib/components/CommandPalette.svelte';
  import Discover from '$lib/views/Discover.svelte';
  import MarketplaceDiscover from '$lib/views/MarketplaceDiscover.svelte';
  import { inTauri } from '$lib/api';
  import { Button } from '$lib/components/ui/button';
  import ModDetails from '$lib/views/ModDetails.svelte';
  import Installed from '$lib/views/Installed.svelte';
  import ModSettingsPage from '$lib/views/ModSettingsPage.svelte';
  import Updates from '$lib/views/Updates.svelte';
  import MarketplaceUpdates from '$lib/views/MarketplaceUpdates.svelte';
  import Studio from '$lib/views/Studio.svelte';
  import Settings from '$lib/views/Settings.svelte';
  import Setup from '$lib/views/Setup.svelte';
  import AppUpdateDialog from '$lib/components/AppUpdateDialog.svelte';
  import PendingChanges from '$lib/components/PendingChanges.svelte';
  import BraveRestart from '$lib/components/BraveRestart.svelte';
  import { desktopUpdate } from '$lib/desktopUpdate.svelte';
  import { setup } from '$lib/setup.svelte';
  import { CircleCheck, CircleAlert } from '@lucide/svelte';

  app.load();
  const desktop = inTauri();
  $effect(() => { if (desktop && !setup.open && app.startup?.atSignIn) void app.handleSignIn(); });
  $effect(() => { if (desktop && !setup.open) untrack(() => void desktopUpdate.check()); });
  $effect(() => {
    if (!desktop || (!app.regular.available && !app.regularBlocked)) return;
    const timer = setInterval(() => { if (!app.busy) void app.refreshRegular(); }, app.regularBlocked ? 750 : 2000);
    return () => clearInterval(timer);
  });

  const mq = (q: string) => window.matchMedia(q);
  let systemLight = $state(mq('(prefers-color-scheme: light)').matches);
  let systemReduce = $state(mq('(prefers-reduced-motion: reduce)').matches);
  let mainEl = $state<HTMLElement | null>(null);
  $effect(() => {
    const a = mq('(prefers-color-scheme: light)'), b = mq('(prefers-reduced-motion: reduce)');
    const onA = (e: MediaQueryListEvent) => (systemLight = e.matches), onB = (e: MediaQueryListEvent) => (systemReduce = e.matches);
    a.addEventListener('change', onA); b.addEventListener('change', onB);
    return () => { a.removeEventListener('change', onA); b.removeEventListener('change', onB); };
  });
  $effect(() => {
    const t = app.prefs.theme;
    const root = document.documentElement;
    root.lang = setLocale(app.prefs.lang);
    root.classList.toggle('light', t === 'light' || (t === 'system' && systemLight));
    root.classList.toggle('comfortable', app.prefs.density === 'comfortable');
    root.classList.toggle('reduce-motion', app.prefs.motion === 'always' || (app.prefs.motion === 'system' && systemReduce));
  });
  $effect(() => {
    void app.route;
    if (mainEl) mainEl.scrollTop = 0;
  });
  const collapsed = $derived(app.sidebarCollapsed);
  const recovery = $derived(recoveryCopy(app.regular));

  function onKey(e: KeyboardEvent) {
    if (!e.ctrlKey || setup.open || app.progress) return;
    const k = e.key.toLowerCase();
    if (k === 'k') { e.preventDefault(); app.paletteOpen = !app.paletteOpen; }
    if (k === 'b') { e.preventDefault(); app.toggleSidebar(); }
    if (k === ',') { e.preventDefault(); app.go({ name: 'settings' }); }
  }

</script>

<svelte:window onkeydown={onKey} onresize={() => app.setNarrow(window.innerWidth < 960)} onfocus={() => { if (desktop && !app.busy) void app.refreshRegular(); }} />

{#if setup.open}<Setup />{:else}
<div class="flex h-full flex-col">
  <TitleBar />
  {#if desktop && desktopUpdate.status?.version}
    <div role="status" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{tr('appUpdate.availableDescription', { version: desktopUpdate.status.version, current: desktopUpdate.status.current })}</p>
      {#if desktopUpdate.message}<span>{desktopUpdate.text}</span>{/if}
      <Button variant="outline" size="sm" disabled={desktopUpdate.busy || app.regularBlocked || app.busy} onclick={() => desktopUpdate.install()}>{desktopUpdate.busy ? tr('appUpdate.download') : tr('appUpdate.now')}</Button>
    </div>
  {/if}
  {#if desktop && app.reviewingRestart && !app.progress}
    <div role="status" class="sr-only">{tr('restart.review')}</div>
  {/if}
  {#if desktop && app.regular.phase === 'recovery'}
    <div role="alert" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-warn/40 bg-warn-soft px-4 py-2.5 text-[13px]">
      <CircleAlert class="size-4 shrink-0 text-warn" aria-hidden="true" />
      <p class="flex-1">{tr(recovery.text)}</p>
      <Button variant="outline" size="sm" disabled={app.busy} onclick={() => app.recoverRegular()}>{tr(recovery.action)}</Button>
    </div>
  {:else if desktop && app.regular.available && app.regular.compatibility !== 'compatible'}
    <div role="status" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{app.runtimeCompatibilityText}</p>
      {#if app.regular.compatibility === 'unsupported' && app.regular.runtimeLookup !== 'disabled'}
        {@const checkingRuntime = app.runtimeChecking || app.regular.runtimeLookup === 'checking'}
        <Button variant="outline" size="sm" disabled={app.busy || checkingRuntime} onclick={() => app.checkRuntime()}>{tr(checkingRuntime ? 'settings.checking' : 'marketplace.runtimeCheck')}</Button>
      {/if}
      {#if app.regular.id && app.regular.phase !== 'stopping'}
        <Button variant="outline" size="sm" disabled={app.busy} onclick={() => app.stopRegular()}>{tr('native.stopForStock')}</Button>
      {/if}
    </div>
  {:else if desktop && app.resumable}
    {@const closed = startsBrave(app.regular)}
    <div role="status" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{tr(closed ? 'resume.closed' : 'resume.open', { names: app.resumable.map((mod) => mod.name).join(' · ') })}</p>
      <Button size="sm" disabled={app.busy} onclick={() => app.resume()}>{tr(closed ? 'resume.start' : 'resume.restart')}</Button>
    </div>
  {:else if desktop && !app.pending && app.runtimeStaged && app.route.name !== 'installed' && app.route.name !== 'updates'}
    <div role="status" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{tr('native.runtimeStaged', { build: app.regular.installedBuild ?? '' })}</p>
      <Button variant="outline" size="sm" disabled={app.busy} onclick={() => app.chooseRuntimeMod()}>{tr('nav.installed')}</Button>
    </div>
  {:else if desktop && !app.pending && app.regular.phase === 'running' && app.regular.runtimeUpdateReady}
    <div role="status" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{tr(app.canRestartRuntime ? 'native.runtimeUpdateReady' : 'native.missingCapabilities')}</p>
      {#if app.canRestartRuntime}
        <Button variant="outline" size="sm" disabled={app.busy} onclick={() => app.restartRuntime()}>{tr('native.restartConfirm')}</Button>
      {:else}
        <Button variant="outline" size="sm" disabled={app.busy} onclick={() => app.stopRegular()}>{tr('installed.stopPreview')}</Button>
      {/if}
    </div>
  {/if}
  <div class="flex min-h-0 flex-1">
    {#if app.route.name !== 'settings'}<Sidebar {collapsed} />{/if}
    <main bind:this={mainEl} class="min-w-0 flex-1 overflow-auto bg-bg">
      {#if desktop && (app.route.name === 'discover' || app.route.name === 'mod')}<MarketplaceDiscover />
      {:else if app.route.name === 'discover'}<Discover />
      {:else if app.route.name === 'mod'}<ModDetails id={app.route.id} />
      {:else if app.route.name === 'installed'}<Installed />
      {:else if app.route.name === 'modSettings'}<ModSettingsPage id={app.route.id} />
      {:else if app.route.name === 'updates'}{#if desktop}<MarketplaceUpdates />{:else}<Updates />{/if}
      {:else if app.route.name === 'studio'}<Studio />
      {:else if app.route.name === 'settings'}<Settings />
      {/if}
    </main>
  </div>
  {#if desktop && app.pending && !app.progress}<PendingChanges />{/if}
  {#if app.progress}<BraveRestart progress={app.progress} />{/if}
  <CommandPalette />
  {#if !desktop}<AppUpdateDialog />{/if}
  {#if app.toast}
    <div role="status" class="fixed bottom-5 left-1/2 z-50 flex -translate-x-1/2 items-center gap-2 rounded-lg bg-overlay px-3.5 py-2.5 text-[13px] shadow-pop">
      {#if app.toast.err}<CircleAlert class="size-4 text-err" aria-hidden="true" />{:else}<CircleCheck class="size-4 text-ok" aria-hidden="true" />{/if}
      {app.toast.text}
    </div>
  {/if}
</div>
{/if}
