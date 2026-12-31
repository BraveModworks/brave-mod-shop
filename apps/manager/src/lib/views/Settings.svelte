<script lang="ts">
  // App-wide settings only. Each mod's settings are on its own page, opened from Installed.
  import { claim } from '$lib/braveChanges';
  import { app, PREF_DEFAULTS, type PrefKey } from '$lib/app.svelte';
  import { api, bytes, braveShort, errText, inTauri, type CleanupPlan, type Usage } from '$lib/api';
  import { LANGUAGE_NAMES, tr, type Message } from '$lib/i18n.svelte';
  import { localizedPage, PAGES, searchRows } from '$lib/settings-index';
  import Row from '$lib/components/settings/Row.svelte';
  import PrefSwitch from '$lib/components/settings/PrefSwitch.svelte';
  import PrefSelect from '$lib/components/settings/PrefSelect.svelte';
  import ResetPreferences from '$lib/components/settings/ResetPreferences.svelte';
  import ModList from '$lib/components/settings/ModList.svelte';
  import { desktopUpdateMode } from '$lib/preferences';
  import Pending from '$lib/components/Pending.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Switch } from '$lib/components/ui/switch';
  import { tick, type Snippet } from 'svelte';
  import { appUpdate } from '$lib/appUpdate.svelte';
  import { desktopUpdate } from '$lib/desktopUpdate.svelte';
  import { setup } from '$lib/setup.svelte';
  import { ArrowLeft, Search, Palette, Monitor, RefreshCw, HardDrive, GitMerge, ShieldCheck, EyeOff, Stethoscope, Code, Info, CircleCheck, TriangleAlert, FolderOpen } from '@lucide/svelte';
  import wordDark from '../../assets/wordmark-on-dark.png';
  import wordLight from '../../assets/wordmark-on-light.png';

  const SOURCE_REPOSITORY = 'BraveModworks/brave-mod-shop';

  const page = $derived(app.route.name === 'settings' && app.route.page && PAGES[app.route.page] ? app.route.page : 'appearance');
  let q = $state('');
  let flash = $state('');
  let search: HTMLInputElement;
  const results = $derived(searchRows(q, inTauri(), app.regular.available, app.linux));
  const pageInfo = $derived(localizedPage(page));

  async function jump(p: string, row: string) {
    q = '';
    app.go({ name: 'settings', page: p });
    await tick();
    document.getElementById(`row-${row}`)?.scrollIntoView({ block: 'center' });
    flash = row;
    setTimeout(() => (flash = ''), 1600);
  }
  function onKey(e: KeyboardEvent) { if (e.ctrlKey && e.key.toLowerCase() === 'f') { e.preventDefault(); search.focus(); } }

  const PAGE_KEYS: Record<string, PrefKey[]> = {
    appearance: ['theme', 'density', 'motion', 'autoCollapse', 'sidebarCollapsed', 'lang', 'defaultSort'],
    ...(inTauri() ? { updates: ['updMode', 'freq'] } : { updates: ['updMode', 'pause', 'pre', 'freq'], storage: ['backup', 'keep'] })
  };
  const modified = $derived((PAGE_KEYS[page] ?? []).some((k) => app.prefs[k] !== PREF_DEFAULTS[k]));
  const NAV: [Message, [string, typeof Palette][]][] = [
    ['settings.general', [['appearance', Palette], ['brave', Monitor]]],
    ['palette.mods', [['updates', RefreshCw], ['storage', HardDrive], ['conflicts', GitMerge]]],
    ['settings.safety', [['security', ShieldCheck], ['privacy', EyeOff]]],
    ['settings.advanced', [['diagnostics', Stethoscope], ['developer', Code]]]
  ];

  // Real backends: storage usage, orphan cleanup, Brave detection.
  let usage = $state<Usage | null>(null);
  let plan = $state<CleanupPlan | null>(null);
  let cleaning = $state(false);
  let scanning = $state(false);
  let exportingDiagnostics = $state(false);

  async function exportDiagnostics() {
    exportingDiagnostics = true;
    try {
      if (await api.exportDiagnostics()) app.notify(tr('settings.reportSaved'));
    } catch (e) {
      app.notify(errText(e), true);
    } finally {
      exportingDiagnostics = false;
    }
  }
  $effect(() => { if (page === 'storage' && !usage) api.usage().then((u) => (usage = u)).catch(() => {}); });
  async function reviewCleanup() { try { plan = await api.planCleanup(); } catch (e) { app.notify(errText(e), true); } }
  async function runCleanup() {
    cleaning = true;
    try {
      const r = await api.runCleanup();
      app.notify(r.complete ? tr('storage.resourceCleanupCompleted', {bundles: r.removedObjects, images: r.removedImages, size: bytes(r.removedBytes)}) : tr('settings.cleanupPartial'), !r.complete);
      plan = null; usage = await api.usage();
    } catch (e) { app.notify(errText(e), true); plan = null; }
    cleaning = false;
  }
  async function rescan() { scanning = true; try { app.brave = await api.detectBrave(); } catch (e) { app.notify(errText(e), true); } scanning = false; }
  async function openFolder() { try { await api.openStoreFolder(); } catch (e) { app.notify(errText(e), true); } }

  const conflicts = $derived(app.pending?.plan?.conflicts.length ?? 0);
  const THEMES = $derived([['system', tr('appearance.system'), '#F7F8FA', '#16191D'], ['light', tr('appearance.light'), '#F7F8FA', '#F7F8FA'], ['dark', tr('appearance.dark'), '#16191D', '#16191D']] as const);
  let lightNow = $state(document.documentElement.classList.contains('light'));
  $effect(() => { void app.prefs.theme; queueMicrotask(() => (lightNow = document.documentElement.classList.contains('light'))); });
</script>

<svelte:window onkeydown={onKey} />

{#snippet card(title: string, body: Snippet)}
  <section class="overflow-hidden rounded-lg border border-line bg-raised">
    <h2 class="border-b border-line px-4 py-2.5 text-[13px] font-semibold">{title}</h2>
    {@render body()}
  </section>
{/snippet}

<div class="flex h-full min-h-0">
  <nav aria-label={tr('nav.settings')} class="flex w-[250px] shrink-0 flex-col gap-0.5 overflow-auto border-r border-line bg-sunken p-2 pb-3">
    <button onclick={() => app.go({ name: 'discover' })} class="mb-1 flex h-8 items-center gap-2 rounded-sm px-2 text-[13px] text-text-2 hover:bg-hover hover:text-text"><ArrowLeft class="size-4" aria-hidden="true" />{tr('settings.back')}</button>
    <label class="mb-1.5 flex h-8 items-center gap-2 rounded-sm border border-line-2 bg-bg px-2 text-text-3 focus-within:border-accent-text">
      <Search class="size-3.5" aria-hidden="true" />
      <input bind:this={search} type="search" bind:value={q} placeholder={tr('settings.search')} aria-label={tr('settings.search')} class="min-w-0 flex-1 bg-transparent text-[13px] text-text outline-none placeholder:text-text-3" />
      <kbd class="mono rounded-xs border border-line-2 px-1 text-[10.5px]">Ctrl F</kbd>
    </label>
    {#each NAV as [group, items] (group)}
      <p class="px-2 pt-2 pb-0.5 text-[11px] font-medium text-text-3">{tr(group)}</p>
      {#each items as [id, Icon] (id)}
        {@const label = localizedPage(id)[1]}
        {@const badge = id === 'brave' ? (app.releaseBrave?.short ?? '') : id === 'storage' && usage ? bytes(usage.bytes) : id === 'conflicts' && conflicts ? String(conflicts) : ''}
        <button onclick={() => app.go({ name: 'settings', page: id })} aria-current={page === id && !q ? 'page' : undefined} title={label}
          class="flex min-h-7 w-full items-center gap-2.5 rounded-sm px-2 py-1 text-left text-[13px] transition-colors duration-[var(--dur-fast)] {page === id && !q ? 'bg-active font-medium text-text' : 'text-text-2 hover:bg-hover hover:text-text'}">
          <Icon class="size-4 shrink-0" aria-hidden="true" /><span class="min-w-0 flex-1 truncate">{label}</span>
          {#if badge}<span class="mono rounded-xs px-1 text-[11px] {id === 'conflicts' ? 'bg-warn-soft text-warn' : 'text-text-3'}">{badge}</span>{/if}
        </button>
      {/each}
    {/each}
    <div class="pt-1.5"></div>
    <button onclick={() => app.go({ name: 'settings', page: 'about' })} aria-current={page === 'about' && !q ? 'page' : undefined}
      class="flex min-h-7 w-full items-center gap-2.5 rounded-sm px-2 py-1 text-left text-[13px] transition-colors duration-[var(--dur-fast)] {page === 'about' && !q ? 'bg-active font-medium text-text' : 'text-text-2 hover:bg-hover hover:text-text'}">
      <Info class="size-4 shrink-0" aria-hidden="true" /><span class="flex-1">{tr('settings.about')}</span><span class="mono text-[11px] text-text-3">{desktopUpdate.current}</span>
    </button>
    <p class="mt-auto px-2 pt-3 text-[11.5px] leading-4 text-text-3">{tr('settings.modSettingsHint')}</p>
  </nav>

  <section class="min-w-0 flex-1 overflow-auto">
    <div class="mx-auto flex max-w-[780px] flex-col gap-4 p-6">
      {#if q.trim()}
        <h1 class="text-[20px] leading-7 font-semibold">{tr('settings.searchResults')}</h1>
        <p class="text-text-3">{tr('settings.searchMatches', { count: results.length, query: q.trim() })}</p>
        {#if results.length === 0}
          <p class="text-text-2">{tr('settings.searchEmpty', { query: q.trim() })}</p>
        {:else}
          <ul class="overflow-hidden rounded-lg border border-line bg-raised">
            {#each results as r (r[0])}
              <li><button onclick={() => jump(r[1], r[0])} class="flex w-full items-center justify-between gap-3 border-b border-line px-4 py-2.5 text-left last:border-b-0 hover:bg-hover">
                <span>{r[2]}</span><span class="text-[12px] text-text-3">{localizedPage(r[1])[0] ? `${localizedPage(r[1])[0]} › ` : ''}{localizedPage(r[1])[1]}</span>
              </button></li>
            {/each}
          </ul>
        {/if}
      {:else}
        <header class="flex flex-wrap items-end gap-3">
          <div class="min-w-0 flex-1">
            {#if pageInfo[0]}<p class="text-[12px] text-text-3">{pageInfo[0]}</p>{/if}
            <h1 class="text-[20px] leading-7 font-semibold">{pageInfo[1]}</h1>
            <p class="text-text-2">{pageInfo[2]}</p>
          </div>
          {#if modified}<Button variant="outline" size="sm" onclick={() => app.resetPrefs(PAGE_KEYS[page])}>{tr('settings.resetPage')}</Button>{/if}
          {#if PAGE_KEYS[page]}<span class="text-[12px] text-text-3">{page === 'appearance' || page === 'updates' ? tr('settings.savedManager') : tr('settings.savedLocal')}</span>{/if}
        </header>

        {#if page === 'appearance'}
          {#snippet themeBody()}
            <div class="flex flex-col gap-3 p-4">
              <p class="text-[12px] text-text-3">{app.prefs.theme === 'system' ? tr('appearance.followTheme') : tr('appearance.thisPC')}</p>
              <div id="row-theme" role="radiogroup" aria-label={tr('appearance.theme')} class="grid grid-cols-3 gap-3 rounded-md transition-colors duration-500 {flash === 'theme' ? 'bg-accent-soft' : ''}">
                {#each THEMES as [v, l, a, b] (v)}
                  {@const selected = app.prefs.theme === v}
                  <button role="radio" aria-checked={selected} onclick={() => app.setPref('theme', v)} class="flex flex-col gap-2 rounded-md border-2 p-2 text-left transition-colors duration-[var(--dur-fast)] {selected ? 'border-accent-text bg-accent-soft/20' : 'border-line hover:border-line-2'}">
                    <span class="relative flex h-16 overflow-hidden rounded-sm border border-line" aria-hidden="true">
                      <span class="relative flex-1 overflow-hidden p-1.5" style="background: {a}">
                        <span class="block h-1.5 w-3/4 rounded-full" style="background: {a === '#F7F8FA' ? '#CBD0D7' : '#2D323A'}"></span>
                        <span class="mt-1.5 block h-5 rounded-[3px] border" style="background: {a === '#F7F8FA' ? '#FFFFFF' : '#1F2329'}; border-color: {a === '#F7F8FA' ? '#E1E4E9' : '#2A2E35'}"></span>
                        <span class="mt-1.5 block h-1.5 w-1/2 rounded-full bg-[var(--accent)]"></span>
                      </span>
                      <span class="relative flex-1 overflow-hidden border-l p-1.5" style="background: {b}; border-color: {v === 'system' ? 'rgba(128,128,128,0.25)' : 'transparent'}">
                        <span class="block h-1.5 w-2/3 rounded-full" style="background: {b === '#F7F8FA' ? '#CBD0D7' : '#2D323A'}"></span>
                        <span class="mt-1.5 block h-5 rounded-[3px] border" style="background: {b === '#F7F8FA' ? '#FFFFFF' : '#1F2329'}; border-color: {b === '#F7F8FA' ? '#E1E4E9' : '#2A2E35'}"></span>
                        <span class="mt-1.5 block h-1.5 w-2/5 rounded-full" style="background: {b === '#F7F8FA' ? '#E1E4E9' : '#3A3F48'}"></span>
                      </span>
                    </span>
                    <span class="flex items-center justify-between text-[12.5px] {selected ? 'font-medium text-text' : 'text-text-2'}">
                      <span>{l}</span>
                      {#if selected}<CircleCheck class="size-3.5 text-accent-text" aria-hidden="true" />{/if}
                    </span>
                  </button>
                {/each}
              </div>
            </div>
          {/snippet}
          {@render card(tr('appearance.theme'), themeBody)}
          {#snippet layoutBody()}
            <Row id="density" label={tr('appearance.density')} hint={tr('appearance.densityHint')} flash={flash === 'density'}>
              <div role="radiogroup" aria-label={tr('appearance.density')} class="flex rounded-sm border border-line bg-sunken p-0.5">
                {#each [['compact', tr('appearance.compact')], ['comfortable', tr('appearance.comfortable')]] as [v, l] (v)}
                  <button role="radio" aria-checked={app.prefs.density === v} onclick={() => app.setPref('density', v)} class="h-7 rounded-xs px-3 text-[12.5px] transition-colors duration-[var(--dur-fast)] {app.prefs.density === v ? 'bg-raised font-medium text-text shadow-xs ring-1 ring-line-2' : 'text-text-2 hover:text-text'}">{l}</button>
                {/each}
              </div>
            </Row>
            <PrefSelect k="motion" id="motion" label={tr('appearance.motion')} hint={tr('appearance.motionHint')} options={{ system: tr('appearance.followSystem'), always: tr('appearance.always'), never: tr('appearance.never') }} width="w-44" flash={flash === 'motion'} />
            <PrefSwitch k="autoCollapse" id="autocol" label={tr('appearance.autoCollapse')} hint={tr('appearance.autoCollapseHint')} flash={flash === 'autocol'} />
          {/snippet}
          {@render card(tr('appearance.layout'), layoutBody)}
          {#snippet langBody()}
            <PrefSelect k="lang" id="lang" label={tr('appearance.language')} hint={tr('appearance.languageHint')} options={LANGUAGE_NAMES} flash={flash === 'lang'} />
          {/snippet}
          {@render card(tr('appearance.language'), langBody)}

          {#snippet discoverBody()}
            <PrefSelect k="defaultSort" id="sort" label={tr('appearance.defaultSort')} hint={tr('appearance.defaultSortHint')} options={{ updated: tr('appearance.recent'), name: tr('appearance.name') }} width="w-48" flash={flash === 'sort'} />
          {/snippet}
          {@render card(tr('nav.discover'), discoverBody)}

        {:else if page === 'brave'}
          {#if inTauri()}
            {#snippet startupBody()}
              <Row id="startup" forId="startup-switch" label={tr('startup.manager')} hint={tr(app.startup?.available ? 'startup.managerHint' : 'startup.unavailable')} flash={flash === 'startup'}>
                <Switch id="startup-switch" bind:checked={() => !!app.startup?.enabled, enabled => void app.setStartup(enabled, false)} disabled={!app.startup?.available || app.savingStartup || app.busy} />
              </Row>
              {#if app.regular.available && !app.linux}
                <Row id="open-brave" forId="open-brave-switch" label={tr('startup.browser')} hint={tr('startup.browserHint')} flash={flash === 'open-brave'}>
                  <Switch id="open-brave-switch" bind:checked={() => !!app.startup?.openBrave, checked => void app.setStartup(true, checked)} disabled={!app.startup?.available || !app.startup.enabled || app.savingStartup || app.busy} />
                </Row>
              {/if}
            {/snippet}
            {@render card(tr('startup.title'), startupBody)}
          {/if}
          {#snippet installBody()}
            <div id="row-installs" class="flex flex-wrap items-center gap-2 border-b border-line px-4 py-2.5 transition-colors duration-500 {flash === 'installs' ? 'bg-accent-soft' : ''}">
              <p class="flex-1 text-[12px] text-text-3">{tr('settings.braveDetect')}</p>
              <Button size="sm" variant="outline" onclick={rescan} disabled={scanning}>{scanning ? tr('settings.scanning') : tr('settings.scanAgain')}</Button>
            </div>
            {#each app.brave ?? [] as b (b.channel)}
              <Row id="ch-{b.channel}" label={`Brave ${b.channel}${b.build ? ` ${braveShort(b.build)}` : ` · ${tr(b.path ? 'setup.unknownVersion' : 'settings.notFound')}`}`} hint={b.path ? [b.path, b.build].filter(Boolean).join(' · ') : tr('settings.notInstalled')} />
            {:else}
              <p class="px-4 py-3 text-text-3">{app.brave ? tr('settings.noBrave') : tr('settings.lookingBrave')}</p>
            {/each}
          {/snippet}
          {@render card(tr('settings.installations'), installBody)}
        {:else if page === 'updates'}
          {#snippet updBody()}
            {#if inTauri()}
              <PrefSelect k="updMode" id="updmode" label={tr('settings.updateMode')} hint={tr('modUpdates.modeHint')} options={{ notifyOnly: tr('settings.notifyOnly'), disabled: tr('settings.noCheck') }} value={desktopUpdateMode(app.prefs.updMode)} flash={flash === 'updmode'} />
              <PrefSelect k="freq" id="freq" label={tr('settings.checkUpdates')} hint={tr('modUpdates.checkHint')} options={{ daily: tr('settings.daily'), sixHours: tr('settings.sixHours'), onOpen: tr('settings.onOpen') }} disabled={app.prefs.updMode === 'disabled'} flash={flash === 'freq'} />
              <Row id="marketplace-updates" label={tr('nav.updates')} hint={tr('setup.betaUpdatesHint')} flash={flash === 'marketplace-updates'}>
                <Button size="sm" variant="outline" onclick={() => app.go({ name: 'updates' })}>{tr('marketplace.checkMods')}</Button>
              </Row>
            {:else}
            <PrefSelect k="updMode" id="updmode" label={tr('settings.updateMode')} hint={tr('settings.updateModeHint')} options={{ installCompatible: tr('settings.installCompatible'), downloadThenAsk: tr('settings.downloadAsk'), notifyOnly: tr('settings.notifyOnly'), disabled: tr('settings.noCheck') }} pending="updates" flash={flash === 'updmode'} />
            <PrefSwitch k="pause" id="pause" label={tr('settings.pauseBroken')} hint={tr('settings.pauseBrokenHint')} pending="updates" flash={flash === 'pause'} />
            <PrefSwitch k="pre" id="pre" label={tr('settings.preRelease')} hint={tr('settings.preReleaseHint')} pending="updates" flash={flash === 'pre'} />
            <PrefSelect k="freq" id="freq" label={tr('settings.checkUpdates')} hint={tr('settings.checkUpdatesHint')} options={{ daily: tr('settings.daily'), sixHours: tr('settings.sixHours'), onOpen: tr('settings.onOpen') }} pending="updates" flash={flash === 'freq'} />
              <p class="px-4 py-2.5 text-[12px] text-text-3"><button class="text-accent-text underline text-left" onclick={() => app.go({ name: 'updates' })}>{tr('settings.pendingUpdates')}</button></p>
            {/if}
          {/snippet}
          {@render card(tr('settings.modUpdates'), updBody)}

        {:else if page === 'storage'}
          {#snippet locBody()}
            <Row id="location" label={tr('settings.modStorage')} hint={usage?.path ?? tr('settings.loading')} flash={flash === 'location'}>
              <Button size="sm" variant="outline" onclick={openFolder}><FolderOpen aria-hidden="true" />{tr('settings.openFolder')}</Button>
            </Row>
            <Row id="space" label={`${tr('settings.spaceUsed')} ${usage ? bytes(usage.bytes) : ''}`} hint={usage ? tr('settings.storeFiles', { count: usage.files }) : ''} flash={flash === 'space'} />
            <Row id="cleanup" label={tr('settings.cleanup')} hint={tr('settings.cleanupHint')} flash={flash === 'cleanup'}>
              <Button size="sm" variant="outline" onclick={reviewCleanup} disabled={!!app.activePreviewId}>{tr('settings.review')}</Button>
            </Row>
            {#if plan}
              <div class="border-b border-line bg-sunken px-4 py-3 text-[12.5px]">
                {#if plan.objects.length === 0 && !plan.unusedImages}
                  <p>{tr('settings.noCleanup')}</p>
                {:else}
                  <p class="font-medium">{tr('storage.resourceCleanupSummary', {bundles: plan.objects.length, images: plan.unusedImages, size: bytes(plan.candidateBytes)})}</p>
                  <ul class="mono my-1.5 flex flex-col gap-0.5 text-[11.5px] text-text-2">{#each plan.objects as o (o.sha256)}<li>{o.id} {o.version} · {o.sha256.slice(0, 12)}…</li>{/each}</ul>
                  <div class="flex gap-2"><Button size="sm" variant="destructive" disabled={cleaning} onclick={runCleanup}>{tr('settings.deleteCount', {count: plan.objects.length + plan.unusedImages})}</Button><Button size="sm" variant="ghost" onclick={() => (plan = null)}>{tr('common.cancel')}</Button></div>
                {/if}
                {#if plan.retainedPending}<p class="mt-2 text-text-3">{tr('settings.retainedFiles', {count: plan.retainedPending})}</p>{/if}
              </div>
            {/if}
          {/snippet}
          {@render card(tr('settings.locationSpace'), locBody)}
          {#snippet backupBody()}
            {#if inTauri()}<ModList flash={flash === 'export'} />{:else}
            <PrefSwitch k="backup" id="backup" label={tr('settings.backupBefore')} hint={tr('settings.backupBeforeHint')} pending="lifecycle" flash={flash === 'backup'} />
            <PrefSelect k="keep" id="keep" label={tr('settings.keep')} hint={tr('settings.previousVersions')} options={{ '1': tr('settings.versions', { count: 1 }), '3': tr('settings.versions', { count: 3 }), '5': tr('settings.versions', { count: 5 }), '10': tr('settings.versions', { count: 10 }) }} width="w-36" pending="lifecycle" />
            <Row id="export" label={tr('settings.modList')} hint={tr('settings.modListHint')} pending="lifecycle" flash={flash === 'export'}>
              <Button size="sm" variant="outline" disabled>{tr('settings.restore')}</Button><Button size="sm" variant="outline" disabled>{tr('settings.export')}</Button>
            </Row>
            {/if}
          {/snippet}
          {@render card(inTauri() ? tr('palette.mods') : tr('settings.backups'), backupBody)}

        {:else if page === 'conflicts'}
          {#snippet selectionBody()}
            <div id="row-order" class="divide-y divide-line {flash === 'order' ? 'bg-accent-soft' : ''}">
              {#each app.store?.previews ?? [] as mod (mod.id)}
                {@const role = claim(mod)}
                {@const issue = app.issue(mod)}
                <button class="flex w-full flex-wrap items-center gap-x-4 gap-y-1 px-4 py-3 text-left hover:bg-hover"
                  onclick={() => app.go({ name: 'installed', id: mod.id })}>
                  <span class="min-w-0 flex-[1_1_10rem] break-words">
                    <span class="block font-medium">{mod.name}</span>
                    <span class="text-[12px] text-text-3">{role ? tr(`planner.${role}`) : tr('settings.devPreviews')} · {mod.version}</span>
                  </span>
                  <span class="text-[12px] {issue ? 'text-warn' : app.selected(mod) ? 'text-accent-text' : 'text-text-3'}">
                    {tr(issue ?? (app.selected(mod) !== app.isActive(mod) && role
                      ? app.selected(mod) ? 'batch.enable' : 'batch.disable'
                      : app.isActive(mod) ? 'common.active' : 'common.off'))}
                  </span>
                </button>
              {:else}
                <p class="px-4 py-3 text-text-2">{app.storeError ?? tr('installed.empty')}</p>
              {/each}
            </div>
          {/snippet}
          {@render card(tr('planner.selection'), selectionBody)}
          {#snippet newBody()}
            <Row id="newconflict" forId="keep-active" label={tr('settings.keepWinner')} hint={tr('settings.newConflictHint')} flash={flash === 'newconflict'}>
              <Switch id="keep-active" bind:checked={() => app.keepActive, value => app.setPolicy(value)} />
            </Row>
            {#if app.hasChoices}
              <div class="px-4 py-3">
                <Button size="sm" variant="outline" onclick={() => app.setPolicy(app.keepActive, new Map())}>{tr('planner.forget')}</Button>
              </div>
            {/if}
          {/snippet}
          {@render card(tr('settings.newConflicts'), newBody)}

        {:else if page === 'security'}
          {#snippet pkgBody()}
            {#if inTauri()}
              <Row id="catalog" label={tr('settings.catalogIndex')} hint={tr('marketplace.installHelp')} flash={flash === 'catalog'}><span class="flex items-center gap-1 text-[12.5px] text-ok"><CircleCheck class="size-3.5" aria-hidden="true" />{tr('settings.betaCatalogStatus')}</span></Row>
            {:else}
              <Row id="catalog" label={tr('settings.catalogIndex')} hint={tr('settings.catalogIndexHint')} pending="catalog" flash={flash === 'catalog'}><span class="text-[12.5px] text-text-3">{tr('settings.notAvailable')}</span></Row>
            {/if}
            <Row id="previews" label={tr('settings.devPreviews')} hint={tr('settings.devPreviewsHint')}><span class="flex items-center gap-1 text-[12.5px] text-ok"><CircleCheck class="size-3.5" aria-hidden="true" />{tr('settings.enforced')}</span></Row>
          {/snippet}
          {@render card(tr('settings.packages'), pkgBody)}
        {:else if page === 'privacy'}
          {#snippet netBody()}
            <div id="row-network" class="flex flex-col gap-3 p-4 text-[12.5px] {flash === 'network' ? 'bg-accent-soft' : ''}">
              <p class="flex gap-2"><CircleCheck class="mt-0.5 size-4 shrink-0 text-ok" aria-hidden="true" /><span>{tr('settings.webviewPrivacy')}</span></p>
              {#if inTauri()}
                <div><p class="font-medium">{tr('settings.catalogSync')}</p><p class="text-text-3">{tr('settings.betaCatalogSyncHint')}</p></div>
              {:else}
                <div><p class="font-medium">{tr('settings.catalogSync')} <Pending issue="catalog" kind="off" /></p><p class="text-text-3">{tr('settings.catalogSyncHint')}</p></div>
              {/if}
              <div><p class="font-medium">{tr('settings.usageData')}</p><p class="text-text-3">{tr('settings.noTelemetry')}</p></div>
              <div><p class="font-medium">{tr('settings.installedMods')}</p><p class="text-text-3">{tr('settings.noModNetwork')}</p></div>
            </div>
          {/snippet}
          {@render card(tr('settings.deviceData'), netBody)}

        {:else if page === 'diagnostics'}
          {#snippet diagnosticsBody()}
            <Row id="store" label={tr('settings.previewStore')} hint={app.storeError ?? (!inTauri() ? tr('settings.notAvailable') : app.store ? tr('settings.storeStatus', { revision: app.store.revision, count: app.store.previews.length }) : tr('settings.checking'))} flash={flash === 'store'}>
              {#if app.storeError}
                <span class="flex items-center gap-1 text-[12.5px] text-err"><TriangleAlert class="size-3.5" aria-hidden="true" />{tr('settings.unavailable')}</span>
              {:else if !inTauri()}
                <span class="text-[12.5px] text-text-3">{tr('settings.notAvailable')}</span>
              {:else if app.store}
                <span class="flex items-center gap-1 text-[12.5px] text-ok"><CircleCheck class="size-3.5" aria-hidden="true" />OK</span>
              {/if}
            </Row>
            {#if app.regular.available}
              <Row id="crash-logging" label={tr('settings.crashLogging')} hint={tr('settings.crashLoggingHint')} forId="crash-logging-switch" flash={flash === 'crash-logging'}>
                <Switch id="crash-logging-switch" checked={!!app.regular.crashLogging} disabled={app.busy} onCheckedChange={(enabled: boolean) => app.runRegular(() => api.setCrashLogging(enabled))} />
              </Row>
            {/if}
            <Row id="bundle" label={tr('settings.diagnosticsReport')} hint={tr('settings.diagnosticsHint')} flash={flash === 'bundle'}>
              <Button size="sm" variant="outline" onclick={exportDiagnostics} disabled={exportingDiagnostics || !inTauri()}>
                {exportingDiagnostics ? tr('settings.saving') : tr('settings.saveReport')}
              </Button>
            </Row>
          {/snippet}
          {@render card(tr('settings.diagnosticsTitle'), diagnosticsBody)}
          {#snippet recBody()}
            <Row id="safe" label={tr('settings.safeMode')} hint={tr('settings.safeModeHint')} forId="safe-sw" flash={flash === 'safe'}>
              <Switch id="safe-sw" checked={!!app.store?.safeMode} disabled={app.busy || !app.store} onCheckedChange={(c: boolean) => app.run(() => api.setSafeMode(c), c ? tr('settings.safeOn') : tr('settings.safeOff'))} />
            </Row>
            <ResetPreferences flash={flash === 'reset'} />
          {/snippet}
          {@render card(tr('settings.recovery'), recBody)}

        {:else if page === 'developer'}
          {#snippet devBody()}
            <div class="px-4 py-3"><Button size="sm" variant="outline" onclick={() => app.go({ name: 'studio' })}>{tr('palette.openStudio')}</Button></div>
          {/snippet}
          {@render card(tr('settings.localMods'), devBody)}

        {:else}
          <div id="row-version" class="flex flex-col gap-3 rounded-lg border border-line bg-raised p-4">
            <img src={lightNow ? wordLight : wordDark} alt="BraveModworks" class="h-10 w-fit" />
            <p class="font-medium">{inTauri() ? tr('settings.betaAbout', { version: desktopUpdate.current }) : tr('settings.prototype')}</p>
            <p class="flex flex-wrap items-center gap-2 text-[12.5px] text-text-3">
              {#if inTauri()}{desktopUpdate.status?.current ?? ''} {desktopUpdate.text}
              {:else}{tr('settings.sampleRelease')} <Pending issue="service" />{/if}
            </p>
            <div class="flex flex-wrap gap-2">
              <Button size="sm" variant="outline" disabled={inTauri() && desktopUpdate.busy} onclick={() => inTauri() ? desktopUpdate.check() : appUpdate.check()}><RefreshCw aria-hidden="true" />{tr('settings.checkUpdates')}</Button>
              <Button size="sm" variant="outline" onclick={() => setup.restart()}>{tr('settings.runSetup')}</Button>
            </div>
            <p class="text-text-2">{tr('settings.independent')}</p>
            <dl class="grid grid-cols-[120px_1fr] gap-y-1 text-[12.5px]">
              <dt class="text-text-3">{tr('settings.licenses')}</dt><dd class="mono text-[12px]">LICENSING.md</dd>
              <dt class="text-text-3">{tr('settings.sourceCode')}</dt><dd class="mono text-[12px]">{SOURCE_REPOSITORY}</dd>
              <dt class="text-text-3">{tr('settings.reportProblem')}</dt><dd class="mono text-[12px]">SECURITY.md · GitHub issues</dd>
            </dl>
          </div>
        {/if}
      {/if}
    </div>
  </section>
</div>
