<script lang="ts">
  // Ctrl K: one search across mods, settings and commands.
  import { app } from '$lib/app.svelte';
  import { api, inTauri } from '$lib/api';
  import { SAMPLE_MODS } from '$lib/sample';
  import { tr } from '$lib/i18n.svelte';
  import { localizedPage, searchRows } from '$lib/settings-index';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Search, Puzzle, Settings, CornerDownLeft } from '@lucide/svelte';

  let q = $state('');
  let sel = $state(0);

  type Group = 'mods' | 'settings' | 'commands';
  type Item = { group: Group; label: string; hint: string; run: () => void };
  const commands = $derived<Item[]>([
    { group: 'commands', label: tr('palette.goDiscover'), hint: '', run: () => app.go({ name: 'discover' }) },
    { group: 'commands', label: tr('palette.goInstalled'), hint: '', run: () => app.go({ name: 'installed' }) },
    { group: 'commands', label: tr('palette.goUpdates'), hint: '', run: () => app.go({ name: 'updates' }) },
    { group: 'commands', label: tr('palette.openStudio'), hint: '', run: () => app.go({ name: 'studio' }) },
    { group: 'commands', label: tr('palette.openSettings'), hint: 'Ctrl ,', run: () => app.go({ name: 'settings' }) },
    { group: 'commands', label: tr('palette.import'), hint: tr('nav.installed'), run: () => { app.go({ name: 'installed' }); app.run(() => api.importPreview(), tr('palette.imported')); } },
    { group: 'commands', label: tr('palette.toggleSidebar'), hint: 'Ctrl B', run: () => { app.setPref('sidebarCollapsed', String(!app.on('sidebarCollapsed'))); app.paletteOpen = false; } },
    { group: 'commands', label: tr('palette.darkTheme'), hint: '', run: () => { app.setPref('theme', 'dark'); app.paletteOpen = false; } },
    { group: 'commands', label: tr('palette.lightTheme'), hint: '', run: () => { app.setPref('theme', 'light'); app.paletteOpen = false; } },
    { group: 'commands', label: tr('palette.safeMode'), hint: tr('palette.stopPreviews'), run: () => { app.paletteOpen = false; app.run(() => api.setSafeMode(true), tr('nav.safeModeOn')); } }
  ]);

  const items = $derived.by((): Item[] => {
    const t = q.trim().toLowerCase();
    const mods = (inTauri() ? [] : SAMPLE_MODS).filter((m) => !t || `${m.name} ${m.authors.map((a) => a.name).join(' ')} ${m.summary}`.toLowerCase().includes(t))
      .slice(0, t ? 6 : 3)
      .map((m) => ({ group: 'mods' as const, label: m.name, hint: tr('palette.by', { name: m.authors[0].name }), run: () => app.go({ name: 'mod', id: m.id }) }));
    const settings = [
      ...searchRows(q, inTauri()).slice(0, 6).map((r) => ({ group: 'settings' as const, label: r[2], hint: localizedPage(r[1])[1], run: () => app.go({ name: 'settings', page: r[1] }) })),
      // Each installed mod's own settings page, matched by mod name only.
      ...(t ? app.withSettings.filter((m) => tr('palette.modSettings', { name: m.name }).toLowerCase().includes(t)).slice(0, 4).map((m) => ({ group: 'settings' as const, label: tr('palette.modSettings', { name: m.name }), hint: tr('nav.installed'), run: () => app.go({ name: 'modSettings', id: m.id }) })) : [])
    ];
    const cmds = commands.filter((c) => !t || c.label.toLowerCase().includes(t));
    return [...mods, ...settings, ...cmds];
  });
  $effect(() => { void q; sel = 0; });
  $effect(() => { if (app.paletteOpen) q = ''; });

  function key(e: KeyboardEvent) {
    if (e.key === 'ArrowDown') { e.preventDefault(); sel = Math.min(items.length - 1, sel + 1); }
    if (e.key === 'ArrowUp') { e.preventDefault(); sel = Math.max(0, sel - 1); }
    if (e.key === 'Enter' && items[sel]) { e.preventDefault(); items[sel].run(); }
  }
  const icon = { mods: Puzzle, settings: Settings, commands: CornerDownLeft } as const;
  const groups = $derived({ mods: tr('palette.mods'), settings: tr('nav.settings'), commands: tr('palette.commands') });
</script>

<Dialog.Root open={app.paletteOpen} onOpenChange={(o: boolean) => (app.paletteOpen = o)}>
  <Dialog.Content class="top-[18%] translate-y-0 gap-0 p-0 sm:max-w-[560px]" showCloseButton={false}>
    <Dialog.Title class="sr-only-x">{tr('window.search')}</Dialog.Title>
    <div class="flex items-center gap-2 border-b border-line px-3">
      <Search class="size-4 text-text-3" aria-hidden="true" />
      <input bind:value={q} onkeydown={key} placeholder={tr('window.search')} aria-label={tr('window.search')}
        role="combobox" aria-expanded="true" aria-controls="palette-list" aria-activedescendant={items[sel] ? `pal-${sel}` : undefined}
        class="h-11 flex-1 bg-transparent text-[14px] outline-none placeholder:text-text-3" />
    </div>
    <ul id="palette-list" role="listbox" aria-label={tr('palette.results')} class="max-h-[360px] overflow-auto p-1.5">
      {#each items as it, i (it.group + it.label)}
        {#if i === 0 || items[i - 1].group !== it.group}<li role="presentation" class="px-2 pt-2 pb-1 text-[11.5px] font-medium text-text-3">{groups[it.group]}</li>{/if}
        {@const Icon = icon[it.group]}
        <li id="pal-{i}" role="option" aria-selected={i === sel}>
          <button tabindex="-1" onmouseenter={() => (sel = i)} onclick={it.run} class="flex h-8 w-full items-center gap-2.5 rounded-sm px-2 text-left {i === sel ? 'bg-active' : ''}">
            <Icon class="size-3.5 text-text-3" aria-hidden="true" /><span class="flex-1 truncate">{it.label}</span><span class="text-[12px] text-text-3">{it.hint}</span>
          </button>
        </li>
      {:else}
        <li class="px-3 py-6 text-center text-text-3">{tr('palette.noMatches', { query: q.trim() })}</li>
      {/each}
    </ul>
  </Dialog.Content>
</Dialog.Root>
