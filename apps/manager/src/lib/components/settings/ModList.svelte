<script lang="ts">
  // Saves the installed mods as a list, and offers the mods of a saved list from the marketplace.
  // The file only names mods: every install is verified and confirmed like any other.
  import { onDestroy } from 'svelte';
  import { app } from '$lib/app.svelte';
  import { api, errText, type ListedMod } from '$lib/api';
  import { tr } from '$lib/i18n.svelte';
  import { latestRelease, marketplaceError, marketplaceInstall, marketplaceListing, type InstallableRelease } from '$lib/marketplace';
  import { Button } from '$lib/components/ui/button';
  import { CircleCheck, Download } from '@lucide/svelte';
  import Row from './Row.svelte';

  let { flash = false }: { flash?: boolean } = $props();

  type Lookup = 'checking' | 'missing' | 'failed' | InstallableRelease;
  let list = $state<ListedMod[] | null>(null);
  let lookups = $state<Record<string, Lookup>>({});
  let saving = $state(false);
  let reading = $state(false);
  let installing = $state<string | null>(null);
  // Closing the list, or opening another, drops the lookups still to come.
  let current = 0;
  onDestroy(() => { current++; });

  async function save() {
    saving = true;
    try { if (await api.exportModList()) app.notify(tr('modList.saved')); }
    catch (error) { app.notify(errText(error), true); }
    finally { saving = false; }
  }

  async function open() {
    reading = true;
    try {
      const mods = await api.readModList();
      if (mods) { list = mods; await lookUp(mods); }
    } catch (error) { app.notify(errText(error), true); }
    finally { reading = false; }
  }

  async function lookUp(mods: ListedMod[]) {
    const run = ++current;
    const wanted = mods.filter((mod) => !app.preview(mod.id));
    lookups = Object.fromEntries(wanted.map((mod) => [mod.id, 'checking' as const]));
    reading = false;
    for (const { id } of wanted) {
      let result: Lookup;
      try {
        const { releases } = await marketplaceListing(id);
        result = releases ? latestRelease(releases) ?? 'missing' : 'failed';
      } catch (reason) {
        result = marketplaceError(reason) === 'marketplace.listingMissing' ? 'missing' : 'failed';
      }
      if (run !== current) return;
      lookups[id] = result;
    }
  }

  async function install(mod: ListedMod, release: InstallableRelease) {
    if (installing || app.busy || app.regularBlocked) return;
    installing = mod.id;
    await app.run(() => marketplaceInstall(mod.id, release.id), tr('marketplace.installedSuccess', { name: mod.name }));
    installing = null;
  }

  function close() { current++; list = null; }
  const failed = $derived(Object.values(lookups).includes('failed'));
  const looking = $derived(Object.values(lookups).includes('checking'));
</script>

<Row id="export" label={tr('settings.modList')} hint={tr('settings.modListHint')} {flash}>
  <Button size="sm" variant="outline" disabled={reading} onclick={open}>{tr('settings.restore')}</Button>
  <Button size="sm" variant="outline" disabled={saving || !app.store?.previews.length} onclick={save}>{tr('settings.export')}</Button>
</Row>
{#if list}
  <section aria-labelledby="mod-list-h" class="flex flex-col gap-2 bg-sunken px-4 py-3 text-[12.5px]">
    <div class="flex flex-wrap items-center gap-2">
      <h3 id="mod-list-h" class="flex-1 font-medium">{tr('modList.title')}</h3>
      {#if failed && !looking}<Button size="sm" variant="outline" onclick={() => list && lookUp(list)}>{tr('marketplace.retry')}</Button>{/if}
      <Button size="sm" variant="ghost" onclick={close}>{tr('common.dismiss')}</Button>
    </div>
    <p class="text-text-2">{tr(list.length ? 'modList.help' : 'modList.empty')}</p>
    {#if app.regularBlocked}<p role="status" class="text-warn">{tr('marketplace.stopBeforeInstall')}</p>{/if}
    {#if list.length}
      <ul class="divide-y divide-line rounded-md border border-line bg-raised">
        {#each list as mod (mod.id)}
          {@const installed = app.preview(mod.id)}
          {@const found = lookups[mod.id]}
          <li class="flex flex-wrap items-center gap-x-4 gap-y-1 px-3 py-2">
            <span class="min-w-0 flex-[1_1_10rem]">
              <span class="block break-words font-medium">{mod.name}</span>
              <span class="mono block break-all text-[11.5px] text-text-3">{mod.id} · {mod.version}</span>
            </span>
            {#if installed}
              <span class="flex items-center gap-1 text-ok"><CircleCheck class="size-3.5" aria-hidden="true" />{tr('common.installed')} <span class="mono text-text-3">{installed.version}</span></span>
            {:else if typeof found === 'object'}
              <span class="flex items-center gap-3">
                <span class="mono text-text-3">{found.version}</span>
                <Button size="sm" aria-label={tr('modList.install', { name: mod.name })} disabled={!!installing || app.busy || app.regularBlocked} onclick={() => install(mod, found)}>
                  <Download aria-hidden="true" />{tr(installing === mod.id ? 'marketplace.installing' : 'common.install')}
                </Button>
              </span>
            {:else}
              <span class="text-text-3">{tr(found === 'missing' ? 'modList.missing' : found === 'failed' ? 'settings.unavailable' : 'settings.checking')}</span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}
