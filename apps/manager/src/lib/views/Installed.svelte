<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { claim } from '$lib/braveChanges';
  import { app } from '$lib/app.svelte';
  import { api, errText, inTauri } from '$lib/api';
  import { SAMPLE_INSTALLED } from '$lib/sample';
  import { knownIconFor, marketplacePage } from '$lib/marketplace';
  import { modUpdates } from '$lib/modUpdates.svelte';
  import ModIcon from '$lib/components/ModIcon.svelte';
  import ModThumb from '$lib/components/ModThumb.svelte';
  import PreviewPanel from '$lib/components/PreviewPanel.svelte';
  import SampleModPanel from '$lib/components/SampleModPanel.svelte';
  import Pending from '$lib/components/Pending.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Switch } from '$lib/components/ui/switch';
  import { CircleCheck, CirclePause, CircleAlert, TriangleAlert, FileUp, FolderOpen, Pause, FlaskConical, X, Search } from '@lucide/svelte';

  type Filter = 'all' | 'active' | 'disabled' | 'attention';
  let filter = $state<Filter>('all');
  let q = $state('');
  let bannerHidden = $state(false);

  const previews = $derived(app.store?.previews ?? []);
  let iconTick = $state(0);
  $effect(() => {
    if (!inTauri() || !previews.some((p) => !knownIconFor(p.id))) return;
    void marketplacePage(0).then(() => { iconTick++; }).catch(() => {});
  });
  const samples = $derived(SAMPLE_INSTALLED.filter((s) => app.sample[s.id]).map((s) => ({ def: s, st: app.sample[s.id], mod: app.mod(s.id)! })));
  const attention = (st: { status: string; update?: string }, conflict?: string) => st.status === 'incompat' || st.status === 'failed' || (!!conflict && !app.conflictReviewed && !!app.sample[conflict]);
  const matchQ = (name: string) => !q.trim() || name.toLowerCase().includes(q.trim().toLowerCase());
  const activeCount = $derived(previews.filter(p => app.isActive(p)).length);
  const shownPreviews = $derived(previews.filter((p) => matchQ(p.name) && (filter === 'all' || (filter === 'active' ? app.isActive(p) : filter === 'disabled' ? !app.isActive(p) : !!app.issue(p)))));
  const shownSamples = $derived(samples.filter((x) => matchQ(x.mod.name) && (filter === 'all' || (filter === 'attention' ? attention(x.st, x.def.conflict) : x.st.status === filter))));
  const counts = $derived({
    all: previews.length + samples.length,
    active: activeCount + samples.filter((x) => x.st.status === 'active').length,
    disabled: previews.length - activeCount + samples.filter((x) => x.st.status === 'disabled').length,
    attention: previews.filter(p => app.issue(p)).length + samples.filter((x) => attention(x.st, x.def.conflict)).length
  });
  const FILTERS = $derived<[Filter, string][]>([['all', tr('common.all')], ['active', tr('common.active')], ['disabled', tr('common.disabled')], ['attention', tr('installed.attention')]]);
  const selId = $derived.by(() => {
    const r = app.route;
    const want = r.name === 'installed' ? r.id : undefined;
    if (want && (app.preview(want) || app.sample[want])) return want;
    return previews[0]?.id ?? samples[0]?.def.id;
  });
  const conflictOn = $derived(!!app.sample['org.example.compact-toolbar'] && !!app.sample['org.example.downloads-shelf-classic'] && !app.conflictReviewed && !bannerHidden);
  const statusIcon = { active: CircleCheck, disabled: CirclePause, incompat: TriangleAlert, failed: CircleAlert } as const;
  const statusText = $derived({ active: tr('common.active'), disabled: tr('common.disabled'), incompat: tr('common.incompatible'), failed: tr('common.failed') });
  const statusTone = { active: 'text-ok', disabled: 'text-text-3', incompat: 'text-warn', failed: 'text-err' } as const;

  async function importBundle() {
    const before = new Map(previews.map((p) => [p.id, p.sha256]));
    const s = await app.run(() => api.importPreview(), tr('installed.imported'));
    const added = s?.previews.find((p) => before.get(p.id) !== p.sha256);
    if (added) app.go({ name: 'installed', id: added.id });
  }
  async function pauseAll() {
    if (app.regularBusy) {
      if (app.store) app.stageOff();
      else await app.stopRegular();
      return;
    }
    for (const x of samples) if (x.st.status === 'active') app.sample[x.def.id].status = 'disabled';
    const message = tr(inTauri() ? 'installed.previewStopped' : 'installed.paused');
    if (app.store?.active) await app.run(() => api.disable(), message);
    else app.notify(message);
  }
  async function openFolder() {
    try { await api.openStoreFolder(); } catch (e) { app.notify(errText(e), true); }
  }
</script>

<div class="flex h-full min-h-0 flex-col">
  <header class="flex flex-wrap items-start gap-3 border-b border-line px-6 py-4">
    <div class="min-w-0 flex-1">
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.installed')}</h1>
      <p class="flex flex-wrap items-center gap-1.5 text-text-2">
        {#if inTauri()}{tr(app.regular.available ? 'installed.betaHint' : 'settings.devPreviewsHint')}
        {:else}{tr('installed.description')} <Pending issue="service" kind="off" />{/if}
      </p>
    </div>
    <div class="flex shrink-0 flex-wrap items-center gap-2">
      <Button variant="outline" size="sm" disabled={app.busy || app.regularBlocked || !app.store} onclick={importBundle}><FileUp aria-hidden="true" />{tr('installed.import')}</Button>
      <Button variant="outline" size="sm" onclick={openFolder}><FolderOpen aria-hidden="true" />{tr(inTauri() ? 'settings.openFolder' : 'installed.folder')}</Button>
      <Button variant="outline" size="sm" onclick={pauseAll} disabled={inTauri() && (app.busy || !app.activePreviewId || !!app.pending || (app.regularBusy && app.regular.phase !== 'running'))}>
        <Pause aria-hidden="true" />{tr(inTauri() ? app.regularBusy ? 'batch.disableAction' : 'installed.stopPreview' : 'installed.pauseAll')}
      </Button>
    </div>
  </header>
  {#if conflictOn}
    <div role="alert" class="flex flex-wrap items-center gap-3 border-b border-warn/40 bg-warn-soft px-6 py-2.5 text-[12.5px]">
      <TriangleAlert class="size-4 shrink-0 text-warn" aria-hidden="true" />
      <p class="flex-1">{tr('installed.conflictBanner', { name: app.mod(app.loadOrder.at(-1)!)?.name ?? app.loadOrder.at(-1) ?? '' })}</p>
      <Button size="sm" variant="outline" onclick={() => app.go({ name: 'installed', id: 'org.example.compact-toolbar' })}>{tr('common.review')}</Button>
      <Button size="icon-sm" variant="ghost" aria-label={tr('common.dismiss')} onclick={() => (bannerHidden = true)}><X aria-hidden="true" /></Button>
    </div>
  {/if}

  <div class="flex min-h-0 flex-1 flex-col md:flex-row">
    <section aria-label={tr('installed.mods')} class="flex max-h-[50%] w-full shrink-0 flex-col border-r border-line md:max-h-none md:w-[min(356px,42%)]">
      <div class="flex flex-col gap-2 p-3">
        <div role="group" aria-label={tr('installed.filter')} class="flex flex-wrap items-center gap-1">
          {#each FILTERS as [v, l] (v)}
            <button aria-pressed={filter === v} onclick={() => (filter = v)} class="min-h-7 whitespace-nowrap rounded-sm px-2 py-0.5 text-[12px] transition-colors duration-[var(--dur-fast)] {filter === v ? 'bg-active font-medium text-text' : 'text-text-2 hover:bg-hover hover:text-text'}">{l} <span class="mono text-[11px] text-text-3">{counts[v]}</span></button>
          {/each}
        </div>
        <label class="flex h-8 items-center gap-2 rounded-sm border border-line-2 bg-bg px-2 text-text-3 focus-within:border-accent-text">
          <Search class="size-3.5" aria-hidden="true" />
          <input type="search" bind:value={q} placeholder={tr('installed.filterMods')} aria-label={tr('installed.filterMods')} class="min-w-0 flex-1 bg-transparent text-[13px] text-text outline-none placeholder:text-text-3" />
        </label>
      </div>
      <div class="flex-1 overflow-auto px-2 pb-3">
        {#if app.storeNeedsMigration}
          <div class="m-1 mb-3 rounded-md border border-warn/40 bg-warn-soft p-3 text-[12.5px] text-text-2">
            <p class="mb-2">{tr('installed.upgradeHint')}</p>
            <Button variant="outline" size="sm" disabled={app.busy} onclick={() => app.migratePreviewStore()}>{tr('installed.upgrade')}</Button>
          </div>
        {:else if app.storeError}
          <p role="alert" class="m-1 mb-3 rounded-md border border-err/40 bg-err-soft p-3 text-[12.5px] text-text-2">{app.storeError}</p>
        {/if}
        {#if shownPreviews.length}
          <p class="px-2 pt-1 pb-1 text-[11.5px] font-medium text-text-3">{tr(inTauri() && app.regular.available ? 'installed.mods' : 'settings.devPreviews')}</p>
          <ul class="mb-2 flex flex-col gap-0.5">
            {#each shownPreviews as b (b.id)}
              {@const on = app.isActive(b)}
              {@const icon = (void iconTick, knownIconFor(b.id))}
              {@const native = app.regular.available && !!claim(b)}
              {@const wanted = app.selected(b)}
              {@const issue = app.issue(b)}
              {@const update = modUpdates.for(b.id)}
              <li class="flex items-center gap-2 rounded-md pr-3 {selId === b.id ? 'bg-active' : 'hover:bg-hover'}">
                <button onclick={() => app.go({ name: 'installed', id: b.id })} aria-current={selId === b.id ? 'true' : undefined} data-row
                class="flex min-w-0 flex-1 items-center gap-3 rounded-md p-2 text-left">
                {#if inTauri() || icon}
                  <ModIcon name={b.name} iconPath={icon?.path} iconAlt={icon?.alt} size={32} />
                {:else}
                  <FlaskConical class="size-4 shrink-0 text-text-3" aria-hidden="true" />
                {/if}
                <span class="min-w-0 flex-1"><span class="flex items-center gap-1.5"><span class="truncate font-medium">{b.name}</span><span class="rounded-xs bg-sunken px-1 text-[10.5px] text-text-2">{tr('common.local')}</span></span>
                  <span class="flex flex-wrap items-center gap-1 text-[12px] {on ? 'text-ok' : 'text-text-3'}">{#if on && app.regularBusy}<CircleCheck class="size-3" aria-hidden="true" />{tr(app.regular.phase === 'running' ? 'native.running' : app.regular.phase === 'stopping' ? 'native.stopping' : 'native.starting')}{:else if on}<CircleCheck class="size-3" aria-hidden="true" />{tr('installed.previewing')}{:else}<CirclePause class="size-3" aria-hidden="true" />{tr('common.off')}{/if}<span class="mono text-text-3">· {b.version}</span></span>
                  {#if issue}<span class="block text-[11.5px] text-warn">{tr(issue)}</span>{/if}
                  {#if update}<span class="block text-[11.5px] text-accent-text">{tr('marketplace.updateTo', { version: update.version })}</span>{/if}
                </span>
              </button>
              {#if native}
                <div class="flex shrink-0 flex-col items-end gap-1">
                  <Switch bind:checked={() => wanted, checked => app.stage(b, checked)} disabled={!app.canStage(b)} aria-label={tr('batch.toggle', { name: b.name })} />
                  {#if on !== wanted}<span class="max-w-24 text-right text-[11px] text-accent-text">{tr(wanted ? 'batch.enable' : 'batch.disable')}</span>{/if}
                </div>
              {/if}
              </li>
            {/each}
          </ul>
        {/if}
        {#if shownSamples.length}
          <p class="flex items-center gap-1.5 px-2 pt-1 pb-1 text-[11.5px] font-medium text-text-3">{tr('installed.mods')} <Pending issue="lifecycle" /></p>
          <ul class="flex flex-col gap-0.5">
            {#each shownSamples as x (x.def.id)}
              {@const Icon = statusIcon[x.st.status]}
              <li><button onclick={() => app.go({ name: 'installed', id: x.def.id })} aria-current={selId === x.def.id ? 'true' : undefined} data-row
                class="flex w-full items-center gap-3 rounded-md p-2 text-left {selId === x.def.id ? 'bg-active' : 'hover:bg-hover'}">
                <div class="w-10 shrink-0"><ModThumb region={x.mod.region} tint={x.mod.tint} height={30} /></div>
                <span class="min-w-0 flex-1">
                  <span class="flex items-center gap-1.5"><span class="truncate font-medium">{x.mod.name}</span>
                    {#if x.def.conflict && app.sample[x.def.conflict]}<span class="rounded-xs bg-warn-soft px-1 text-[10.5px] text-warn">{tr('installed.conflict')}</span>{/if}
                    {#if x.st.update}<span class="mono rounded-xs bg-accent-soft px-1 text-[10.5px] text-accent-text">{x.st.update}</span>{/if}</span>
                  <span class="flex items-center gap-1 text-[12px] {statusTone[x.st.status]}"><Icon class="size-3" aria-hidden="true" />{statusText[x.st.status]}<span class="mono text-text-3">· {x.st.version} · {x.mod.authors[0].name}</span></span>
                </span>
              </button></li>
            {/each}
          </ul>
        {/if}
        {#if !shownPreviews.length && !shownSamples.length && !app.storeError}
          <div class="m-1 flex flex-col items-start gap-2 rounded-lg border border-dashed border-line-2 p-4 text-text-2">
            {#if counts.all === 0}
              <p class="font-medium">{tr('installed.empty')}</p>
              <p class="text-[12.5px] text-text-3">{tr(inTauri() ? (app.regular.available ? 'installed.emptyBetaHint' : 'installed.emptyNativeHint') : 'installed.emptyHint')}</p>
              <Button size="sm" onclick={() => app.go({ name: 'discover' })}>{tr('installed.browse')}</Button>
            {:else}
              <p class="font-medium">{tr('installed.noMatch')}</p>
              <p class="text-[12.5px] text-text-3">{q.trim() ? tr('installed.noQueryMatch', { query: q.trim() }) : tr('installed.noStateMatch')}</p>
              <Button size="sm" variant="outline" onclick={() => { q = ''; filter = 'all'; }}>{tr('installed.showAll')}</Button>
            {/if}
          </div>
        {/if}
      </div>
    </section>

    <section class="min-w-0 flex-1 overflow-auto" aria-label={tr('mod.details')}>
      {#if selId && app.preview(selId)}
        {#key selId}<PreviewPanel bundle={app.preview(selId)!} />{/key}
      {:else if selId && app.sample[selId]}
        {#key selId}<SampleModPanel id={selId} />{/key}
      {/if}
    </section>
  </div>
</div>
