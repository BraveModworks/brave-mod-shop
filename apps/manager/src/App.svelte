<script lang="ts">
  import { app } from '$lib/app.svelte';
  import { untrack } from 'svelte';
  import { setLocale, tr } from '$lib/i18n.svelte';
  import TitleBar from '$lib/components/TitleBar.svelte';
  import Sidebar from '$lib/components/Sidebar.svelte';
  import CommandPalette from '$lib/components/CommandPalette.svelte';
  import Discover from '$lib/views/Discover.svelte';
  import MarketplaceDiscover from '$lib/views/MarketplaceDiscover.svelte';
  import { api, inTauri } from '$lib/api';
  import NativeActivationPanel from '$lib/components/NativeActivationPanel.svelte';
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
  import { desktopUpdate } from '$lib/desktopUpdate.svelte';
  import { setup } from '$lib/setup.svelte';
  import { CircleCheck, CircleAlert } from '@lucide/svelte';

  app.load();
  const desktop = inTauri();
  $effect(() => { if (desktop && !setup.open) untrack(() => void desktopUpdate.check()); });
  $effect(() => {
    if (!desktop || (!app.regularBusy && !app.regularActivating && app.regular.phase !== 'recovery')) return;
    const timer = setInterval(() => { if (!app.busy) void app.refreshRegular(); }, 750);
    return () => clearInterval(timer);
  });

  const mq = (q: string) => window.matchMedia(q);
  let systemLight = $state(mq('(prefers-color-scheme: light)').matches);
  let systemReduce = $state(mq('(prefers-reduced-motion: reduce)').matches);
  let narrow = $state(window.innerWidth < 960);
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
  const collapsed = $derived(app.on('sidebarCollapsed') || (app.on('autoCollapse') && narrow));

  function onKey(e: KeyboardEvent) {
    if (!e.ctrlKey || setup.open) return;
    const k = e.key.toLowerCase();
    if (k === 'k') { e.preventDefault(); app.paletteOpen = !app.paletteOpen; }
    if (k === 'b') { e.preventDefault(); app.setPref('sidebarCollapsed', String(!collapsed)); }
    if (k === ',') { e.preventDefault(); app.go({ name: 'settings' }); }
  }

  function restartForRuntime() {
    const store = app.store;
    const current = store?.previews.find(({ id }) => id === app.regular.id);
    if (store && current) {
      void app.activateRegular(current.id, current.sha256, store.revision);
    }
  }
</script>

<svelte:window onkeydown={onKey} onresize={() => (narrow = window.innerWidth < 960)} />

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
  {#if desktop && app.nativeActivation}
    <NativeActivationPanel progress={app.nativeActivation} dismiss={() => (app.nativeActivation = null)} />
  {:else if desktop && app.regularChanging}
    <div role="status" class="flex shrink-0 items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{tr('native.applying')}</p>
    </div>
  {/if}
  {#if desktop && !app.busy && app.regular.phase === 'recovery'}
    <div role="alert" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-warn/40 bg-warn-soft px-4 py-2.5 text-[13px]">
      <CircleAlert class="size-4 shrink-0 text-warn" aria-hidden="true" />
      <p class="flex-1">{tr(app.regular.failure ?? 'native.recovery')}</p>
      <Button variant="outline" size="sm" disabled={app.busy} onclick={() => app.runRegular(api.recoverRegular)}>{tr('native.recover')}</Button>
    </div>
  {:else if desktop && app.regular.phase === 'running' && app.regular.runtimeUpdateReady}
    <div role="status" class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
      <p class="flex-1">{tr('native.runtimeUpdateReady')}</p>
      <Button variant="outline" size="sm" disabled={app.busy || app.regularActivating || !app.store} onclick={restartForRuntime}>{tr('native.restartConfirm')}</Button>
    </div>
  {/if}
  <div class="flex min-h-0 flex-1">
    {#if app.route.name !== 'settings'}<Sidebar {collapsed} />{/if}
    <main class="min-w-0 flex-1 overflow-auto bg-bg">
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
