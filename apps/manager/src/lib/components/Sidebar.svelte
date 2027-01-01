<script lang="ts">
  import { app, type Route } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { Compass, Package, RefreshCw, Code, Settings, PanelLeftClose, PanelLeftOpen, ShieldAlert } from '@lucide/svelte';

  let { collapsed }: { collapsed: boolean } = $props();
  const items = $derived([
    { name: 'discover', label: tr('nav.discover'), icon: Compass, count: 0 },
    { name: 'installed', label: tr('nav.installed'), icon: Package, count: app.installedCount },
    { name: 'updates', label: tr('nav.updates'), icon: RefreshCw, count: app.updatesCount }
  ] as const);
  const current = (n: string) => app.route.name === n || (n === 'discover' && app.route.name === 'mod') || (n === 'installed' && app.route.name === 'modSettings');
  const preview = $derived(app.activePreviewId ? app.preview(app.activePreviewId)?.name : null);
</script>

{#snippet nav(name: string, label: string, Icon: typeof Compass, count: number)}
  <button onclick={() => app.go({ name } as Route)} aria-current={current(name) ? 'page' : undefined} title={collapsed ? label : undefined}
    class="flex h-8 items-center gap-2.5 rounded-sm px-2 text-left text-[13px] transition-colors duration-[var(--dur-fast)] {current(name) ? 'bg-active text-text' : 'text-text-2 hover:bg-hover hover:text-text'}">
    <Icon class="size-4 shrink-0" aria-hidden="true" />
    {#if !collapsed}
      <span class="flex-1 truncate">{label}</span>
      {#if count}<span class="mono text-[11.5px] text-text-3">{count}</span>{/if}
    {:else}<span class="sr-only-x">{label}{count ? `, ${count}` : ''}</span>{/if}
  </button>
{/snippet}

<nav aria-label={tr('nav.primary')} class="flex shrink-0 flex-col border-r border-line bg-sunken p-2 transition-[width] duration-[var(--dur-base)] ease-[var(--ease-emph)] {collapsed ? 'w-[52px]' : 'w-[216px]'}">
  {#each items as it (it.name)}{@render nav(it.name, it.label, it.icon, it.count)}{/each}
  {#if !collapsed}<p class="px-2 pt-4 pb-1 text-[11.5px] font-medium text-text-3">{tr('nav.create')}</p>{:else}<div class="my-2 border-t border-line"></div>{/if}
  {@render nav('studio', tr('nav.studio'), Code, 0)}
  <div class="flex-1"></div>

  {#if app.store?.safeMode}
    <button onclick={() => app.go({ name: 'settings', page: 'diagnostics' })} title={tr('nav.safeModeOn')} class="mb-1 flex h-8 items-center gap-2.5 rounded-sm px-2 text-[13px] text-warn hover:bg-hover">
      <ShieldAlert class="size-4 shrink-0" aria-hidden="true" />{#if !collapsed}{tr('nav.safeModeOn')}{:else}<span class="sr-only-x">{tr('nav.safeModeOn')}</span>{/if}
    </button>
  {/if}
  {@render nav('settings', tr('nav.settings'), Settings, 0)}

  {#if !collapsed}
    <button onclick={() => app.go({ name: 'settings', page: 'diagnostics' })} class="mt-2 flex flex-col gap-0.5 rounded-md border border-line bg-raised p-2.5 text-left text-[12px] hover:bg-hover">
      <span class="flex items-center gap-1.5 font-medium text-text">
        <span class="size-2 rounded-full {app.storeError ? 'bg-err' : 'bg-ok'}" aria-hidden="true"></span>{app.storeError ? tr('nav.previewUnavailable') : app.store ? tr('nav.previewReady') : tr('nav.previewChecking')}
      </span>
      <span class="text-text-3">{app.regularBusy ? tr(app.regular.phase === 'running' ? 'native.running' : app.regular.phase === 'stopping' ? 'native.stopping' : 'native.starting') : preview ? tr('nav.previewing', { name: preview }) : tr('nav.noPreview')} · {app.releaseBrave?.build ? 'Brave ' + app.releaseBrave.build : tr('nav.braveMissing')}</span>
    </button>
  {/if}
  <button onclick={() => app.setPref('sidebarCollapsed', String(!collapsed))} aria-label={collapsed ? tr('nav.expand') : tr('nav.collapse')} aria-expanded={!collapsed} title="Ctrl B"
    class="mt-1 flex h-8 items-center gap-2.5 rounded-sm px-2 text-[13px] text-text-3 hover:bg-hover hover:text-text">
    {#if collapsed}<PanelLeftOpen class="size-4" aria-hidden="true" />{:else}<PanelLeftClose class="size-4" aria-hidden="true" />{tr('nav.collapseShort')}{/if}
  </button>
</nav>
