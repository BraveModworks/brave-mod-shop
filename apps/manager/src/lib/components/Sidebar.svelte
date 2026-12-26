<script lang="ts">
  import { inTauri } from '$lib/api';
  import { app, type Route } from '$lib/app.svelte';
  import { desktopUpdate } from '$lib/desktopUpdate.svelte';
  import { modUpdates } from '$lib/modUpdates.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { Compass, Package, RefreshCw, Code, Settings, PanelLeftClose, PanelLeftOpen, ShieldAlert } from '@lucide/svelte';

  let { collapsed }: { collapsed: boolean } = $props();
  const desktop = inTauri();
  const updateCount = $derived(
    desktop
      ? modUpdates.items.length + (desktopUpdate.status?.version ? 1 : 0) + (app.regular.runtimeUpdateReady ? 1 : 0)
      : app.updatesCount
  );
  const items = $derived([
    { name: 'discover', label: tr('nav.discover'), icon: Compass, count: 0 },
    { name: 'installed', label: tr('nav.installed'), icon: Package, count: app.installedCount },
    { name: 'updates', label: tr('nav.updates'), icon: RefreshCw, count: updateCount }
  ] as const);
  const current = (n: string) => app.route.name === n || (n === 'discover' && app.route.name === 'mod') || (n === 'installed' && app.route.name === 'modSettings');
  const preview = $derived(app.activePreviewId ? app.preview(app.activePreviewId)?.name : null);
  const hostTitle = $derived(
    app.storeError || !desktop
      ? tr('nav.previewUnavailable')
      : app.store
        ? tr(app.regular.available ? 'nav.runtimeReady' : 'nav.previewReady')
        : tr('nav.previewChecking')
  );
  const hostState = $derived(
    app.regularBusy ? tr(app.regular.phase === 'running' ? 'native.running' : app.regular.phase === 'stopping' ? 'native.stopping' : 'native.starting') : preview ? tr('nav.previewing', { name: preview }) : tr(app.regular.available ? 'nav.noActiveMod' : 'nav.noPreview')
  );
  const hostBuild = $derived(app.releaseBrave?.build ? 'Brave ' + app.releaseBrave.build : tr('nav.braveMissing'));
  const hostDot = $derived(app.storeError ? 'bg-err' : !desktop ? 'bg-text-3' : app.store ? 'bg-ok' : 'bg-warn');
</script>

{#snippet nav(name: string, label: string, Icon: typeof Compass, count: number)}
  <button onclick={() => app.go({ name } as Route)} aria-current={current(name) ? 'page' : undefined} title={collapsed ? label : undefined}
    class="relative flex h-8 items-center rounded-sm text-left text-[13px] transition-colors duration-[var(--dur-fast)] {collapsed ? 'justify-center px-0' : 'gap-2.5 px-2'} {current(name) ? 'bg-active font-medium text-text' : 'text-text-2 hover:bg-hover hover:text-text'}">
    {#if current(name)}<span aria-hidden="true" class="absolute top-1.5 bottom-1.5 left-0 w-0.5 rounded-r-full bg-[var(--accent)]"></span>{/if}
    <Icon class="size-4 shrink-0" aria-hidden="true" />
    {#if !collapsed}
      <span class="flex-1 truncate">{label}</span>
      {#if count}<span class="mono text-[11.5px] text-text-3">{count}</span>{/if}
    {:else}
      {#if count}<span aria-hidden="true" class="absolute top-1.5 right-1.5 size-1.5 rounded-full {name === 'updates' ? 'bg-accent-text' : 'bg-text-3'}"></span>{/if}
      <span class="sr-only-x">{label}{count ? `, ${count}` : ''}</span>
    {/if}
  </button>
{/snippet}

<nav aria-label={tr('nav.primary')} class="flex shrink-0 flex-col gap-0.5 border-r border-line bg-sunken p-2 transition-[width] duration-[var(--dur-base)] ease-[var(--ease-emph)] {collapsed ? 'w-[52px]' : 'w-[216px]'}">
  {#each items as it (it.name)}{@render nav(it.name, it.label, it.icon, it.count)}{/each}
  {#if !collapsed}<p class="px-2 pt-4 pb-1 text-[11.5px] font-medium text-text-3">{tr('nav.create')}</p>{:else}<div class="my-2 border-t border-line"></div>{/if}
  {@render nav('studio', tr('nav.studio'), Code, 0)}
  <div class="flex-1"></div>

  {#if app.store?.safeMode}
    <button onclick={() => app.go({ name: 'settings', page: 'diagnostics' })} title={tr('nav.safeModeOn')} class="mb-1 flex h-8 items-center rounded-sm text-[13px] text-warn hover:bg-hover {collapsed ? 'justify-center px-0' : 'gap-2.5 px-2'}">
      <ShieldAlert class="size-4 shrink-0" aria-hidden="true" />{#if !collapsed}{tr('nav.safeModeOn')}{:else}<span class="sr-only-x">{tr('nav.safeModeOn')}</span>{/if}
    </button>
  {/if}
  {@render nav('settings', tr('nav.settings'), Settings, 0)}

  {#if !collapsed}
    <button onclick={() => app.go({ name: 'settings', page: 'diagnostics' })} class="mt-2 flex flex-col gap-0.5 rounded-md border border-line bg-raised p-2.5 text-left text-[12px] transition-colors duration-[var(--dur-fast)] hover:border-line-2 hover:bg-hover">
      <span class="flex items-center gap-1.5 font-medium text-text">
        <span class="size-2 shrink-0 rounded-full {hostDot}" aria-hidden="true"></span><span class="truncate">{hostTitle}</span>
      </span>
      <span class="truncate text-text-2" title={hostState}>{hostState}</span>
      <span class="truncate text-[11.5px] text-text-3" title={hostBuild}>{hostBuild}</span>
    </button>
  {:else}
    <button onclick={() => app.go({ name: 'settings', page: 'diagnostics' })} title={hostTitle} aria-label={hostTitle}
      class="mt-1 grid h-8 place-items-center rounded-sm hover:bg-hover">
      <span class="size-2.5 rounded-full {hostDot}" aria-hidden="true"></span>
    </button>
  {/if}
  <button onclick={() => app.toggleSidebar()} aria-label={collapsed ? tr('nav.expand') : tr('nav.collapse')} aria-expanded={!collapsed} title="Ctrl B"
    class="mt-1 flex h-8 items-center rounded-sm text-[13px] text-text-3 transition-colors duration-[var(--dur-fast)] hover:bg-hover hover:text-text {collapsed ? 'justify-center px-0' : 'gap-2.5 px-2'}">
    {#if collapsed}<PanelLeftOpen class="size-4" aria-hidden="true" />{:else}<PanelLeftClose class="size-4" aria-hidden="true" />{tr('nav.collapseShort')}{/if}
  </button>
</nav>
