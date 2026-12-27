<script lang="ts">
  import { app } from '$lib/app.svelte';
  import { onMount, untrack } from 'svelte';
  import { setLocale, tr } from '$lib/i18n.svelte';
  import { applyAppearance, rememberAppearance } from '$lib/appearance';
  import { recoveryCopy, startsBrave } from '$lib/braveChanges';
  import TitleBar from '$lib/components/TitleBar.svelte';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import Lazy, { once } from '$lib/components/Lazy.svelte';
  import MarketplaceDiscover from '$lib/views/MarketplaceDiscover.svelte';
  import { api, inTauri } from '$lib/api';
  import { Button } from '$lib/components/ui/button';
  import { desktopUpdate } from '$lib/desktopUpdate.svelte';
  import { modUpdates } from '$lib/modUpdates.svelte';
  import { setup } from '$lib/setup.svelte';
  import { CircleCheck, CircleAlert } from '@lucide/svelte';

  app.load();
  const desktop = inTauri();
  // Only the first screen is part of the start. The rest loads right after it,
  // while the app is idle, so opening another page doesn't wait either.
  const installed = () => import('$lib/views/Installed.svelte');
  const modSettings = () => import('$lib/views/ModSettingsPage.svelte');
  const updates = () => import('$lib/views/MarketplaceUpdates.svelte');
  const studio = () => import('$lib/views/Studio.svelte');
  const settings = () => import('$lib/views/Settings.svelte');
  const palette = () => import('$lib/components/CommandPalette.svelte');
  const pendingChanges = () => import('$lib/components/PendingChanges.svelte');
  const braveRestart = () => import('$lib/components/BraveRestart.svelte');
  const setupWizard = () => import('$lib/views/Setup.svelte');
  // The sample catalog of the browser preview. The desktop app never loads it.
  const sampleDiscover = () => import('$lib/views/Discover.svelte');
  const sampleDetails = () => import('$lib/views/ModDetails.svelte');
  const sampleUpdates = () => import('$lib/views/Updates.svelte');
  const sampleAppUpdate = () => import('$lib/components/AppUpdateDialog.svelte');
  let paletteUsed = $state(false);
  $effect(() => { if (app.paletteOpen) paletteUsed = true; });
  onMount(() => {
    const idle = requestIdleCallback(() => {
      for (const load of [installed, palette, pendingChanges, braveRestart, settings, updates, modSettings, studio]) {
        void once(load as () => Promise<never>).catch(() => {});
      }
    }, { timeout: 3000 });
    return () => cancelIdleCallback(idle);
  });
  $effect(() => { if (desktop && !setup.open && app.startup?.atSignIn) void app.handleSignIn(); });
  $effect(() => { if (desktop && !setup.open) untrack(() => void desktopUpdate.check()); });
  const canCheckMods = $derived(desktop && !setup.open && app.prefsLoaded && !!app.store);
  $effect(() => {
    if (!canCheckMods) return;
    void [app.prefs.updMode, app.prefs.freq];
    untrack(() => void modUpdates.tick());
    const timer = setInterval(() => void modUpdates.tick(), 5 * 60_000);
    return () => clearInterval(timer);
  });
  $effect(() => {
    if (!desktop || (!app.regular.available && !app.regularBlocked)) return;
    const timer = setInterval(() => {
      // A minimized manager refreshes on focus. Only a change in progress needs it sooner.
      if (!app.busy && (!document.hidden || app.regularBlocked)) void app.refreshRegular();
    }, app.regularBlocked && app.regular.phase !== 'running' ? 750 : 2000);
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
    void setLocale(app.prefs.lang).then((lang) => (document.documentElement.lang = lang)).catch(() => {});
  });
  $effect(() => applyAppearance(app.prefs, systemLight, systemReduce));
  $effect(() => { if (desktop) rememberAppearance(app.prefs); });
  // Mods end with the manager, so the menu says what Quit does while they are on.
  const quitLabel = $derived(tr(app.regularBusy ? 'tray.quitWithMods' : 'tray.quit'));
  $effect(() => { if (desktop) void api.setTrayLabels(tr('tray.open'), quitLabel).catch(() => {}); });
  let shown = app.route;
  $effect(() => {
    // Setting it on the first draw as well would force one more full layout.
    if (app.route === shown) return;
    shown = app.route;
    if (mainEl) mainEl.scrollTop = 0;
  });
  const collapsed = $derived(app.sidebarCollapsed);
  // Discover keeps its list while one of its mods is open.
  const page = $derived(desktop && app.route.name === 'mod' ? 'discover' : app.route.name);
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

{#if setup.open}<Lazy load={setupWizard} props={{}} />{:else}
<div class="flex h-full flex-col">
  <TitleBar />
  {#if desktop && desktopUpdate.status?.version}
    <div role="status" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{tr('appUpdate.availableDescription', { version: desktopUpdate.status.version, current: desktopUpdate.status.current })}</p>
      {#if desktopUpdate.message}<span>{desktopUpdate.text}</span>{/if}
      <Button variant="outline" size="sm" disabled={desktopUpdate.busy || app.regularBlocked || app.busy} onclick={() => desktopUpdate.install()}>{desktopUpdate.action}</Button>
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
  {:else if desktop && app.linux}
    <div role="status" class="flex shrink-0 items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <CircleAlert class="size-4 shrink-0 text-warn" aria-hidden="true" />
      <p class="flex-1">{app.runtimeUnavailableText}</p>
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
      <!-- A page that fails to draw is replaced by a message. The rest of the app keeps working. -->
      {#key page}<svelte:boundary>
        {#if desktop && (app.route.name === 'discover' || app.route.name === 'mod')}<MarketplaceDiscover />
        {:else if app.route.name === 'discover'}<Lazy load={sampleDiscover} props={{}} />
        {:else if app.route.name === 'mod'}<Lazy load={sampleDetails} props={{ id: app.route.id }} />
        {:else if app.route.name === 'installed'}<Lazy load={installed} props={{}} />
        {:else if app.route.name === 'modSettings'}<Lazy load={modSettings} props={{ id: app.route.id }} />
        {:else if app.route.name === 'updates'}{#if desktop}<Lazy load={updates} props={{}} />{:else}<Lazy load={sampleUpdates} props={{}} />{/if}
        {:else if app.route.name === 'studio'}<Lazy load={studio} props={{}} />
        {:else if app.route.name === 'settings'}<Lazy load={settings} props={{}} />
        {/if}
        {#snippet failed(_error, reset)}
          <div role="alert" class="flex h-full flex-col items-center justify-center gap-3 p-6 text-center">
            <CircleAlert class="size-8 text-err" aria-hidden="true" />
            <p class="max-w-[52ch] text-text-2">{tr('view.failed')}</p>
            <Button variant="outline" onclick={reset}>{tr('common.tryAgain')}</Button>
          </div>
        {/snippet}
      </svelte:boundary>{/key}
    </main>
  </div>
  {#if desktop && app.pending && !app.progress}<Lazy load={pendingChanges} props={{}} />{/if}
  {#if app.progress}<Lazy load={braveRestart} props={{ progress: app.progress }} />{/if}
  {#if paletteUsed}<Lazy load={palette} props={{}} />{/if}
  {#if !desktop}<Lazy load={sampleAppUpdate} props={{}} />{/if}
  {#if app.toast}
    <div role="status" class="fixed bottom-5 left-1/2 z-50 flex -translate-x-1/2 items-center gap-2 rounded-lg bg-overlay px-3.5 py-2.5 text-[13px] shadow-pop">
      {#if app.toast.err}<CircleAlert class="size-4 text-err" aria-hidden="true" />{:else}<CircleCheck class="size-4 text-ok" aria-hidden="true" />{/if}
      {app.toast.text}
    </div>
  {/if}
</div>
{/if}
