<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { app, ago, compatible } from '$lib/app.svelte';
  import { SAMPLE_MODS, FEATURED, CATEGORIES, SAMPLE_BRAVE, WHERE, type CatalogMod, type Category } from '$lib/sample';
  import { categoryLabel, regionLabel } from '$lib/catalog-labels';
  import ModThumb from '$lib/components/ModThumb.svelte';
  import InstallButton from '$lib/components/InstallButton.svelte';
  import Banner from '$lib/components/Banner.svelte';
  import Pending from '$lib/components/Pending.svelte';
  import * as Select from '$lib/components/ui/select';
  import { Button } from '$lib/components/ui/button';
  import { ChevronLeft, ChevronRight, RefreshCw, Search, TriangleAlert, CircleCheck } from '@lucide/svelte';

  const SORTS = $derived({ updated: tr('appearance.recent'), name: tr('appearance.name') });
  type Sort = keyof typeof SORTS;
  const TITLES = $derived<Record<Sort, string>>({ updated: tr('appearance.recent'), name: tr('catalog.allMods') });
  let q = $state('');
  let cat = $state<'all' | Category>('all');
  let sortOverride = $state<Sort>();
  const sort = $derived(sortOverride ?? (app.prefs.defaultSort === 'name' ? 'name' : 'updated'));
  let compatOnly = $state(false);
  let verifiedOnly = $state(false);
  let all = $state(false);
  let fi = $state(0);
  let search: HTMLInputElement;

  const byId = (id: string) => SAMPLE_MODS.find((m) => m.id === id)!;
  const authorLine = (m: CatalogMod) => m.authors.filter((a) => a.role !== 'contributor').map((a) => a.name).join(', ');
  const featured = $derived(byId(FEATURED[((fi % 3) + 3) % 3]));
  const list = $derived.by(() => {
    const t = q.trim().toLowerCase();
    const by: Record<Sort, (a: CatalogMod, b: CatalogMod) => number> = {
      updated: (a, b) => a.updatedDaysAgo - b.updatedDaysAgo, name: (a, b) => a.name.localeCompare(b.name)
    };
    return SAMPLE_MODS.filter((m) => (cat === 'all' || m.category === cat) && (!compatOnly || compatible(m)) && (!verifiedOnly || m.publisherVerified)
      && (!t || `${m.name} ${m.authors.map((a) => a.name).join(' ')} ${m.summary} ${CATEGORIES[m.category]} ${categoryLabel(m.category)} ${m.tags.join(' ')} ${WHERE[m.region]} ${regionLabel(m.region)}`.toLowerCase().includes(t)))
      .sort(by[sort]);
  });
  const grid = $derived(all ? list : list.slice(0, 8));
  const open = (m: CatalogMod) => app.go({ name: 'mod', id: m.id });
  const clear = () => { q = ''; cat = 'all'; compatOnly = false; verifiedOnly = false; };

  function onKey(e: KeyboardEvent) {
    const typing = (e.target as HTMLElement)?.closest('input, textarea, [contenteditable]');
    if (e.key === '/' && !typing && !app.paletteOpen) { e.preventDefault(); search.focus(); }
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="mx-auto flex max-w-[1180px] flex-col gap-6 p-6">
  <header class="flex flex-wrap items-start justify-between gap-4">
    <div>
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.discover')}</h1>
      <p class="text-text-2">{tr('catalog.intro', { build: SAMPLE_BRAVE.short })}</p>
    </div>
    <div class="flex items-center gap-2 text-[12px] text-text-3">
      {tr('catalog.notSynced')} <Pending issue="catalog" />
      <Button variant="ghost" size="icon-sm" disabled aria-label={tr('catalog.refreshUnavailable')}><RefreshCw aria-hidden="true" /></Button>
    </div>
  </header>

  <Banner issue="catalog" title={tr('catalog.sampleTitle')}>{tr('catalog.sampleHelp')}</Banner>

  <div class="flex flex-col gap-3">
    <div class="flex flex-wrap items-center gap-2">
      <label class="flex h-9 min-w-[280px] flex-1 items-center gap-2 rounded-md border border-line-2 bg-raised px-3 text-text-3 focus-within:border-accent-text">
        <Search class="size-4" aria-hidden="true" />
        <input bind:this={search} type="search" bind:value={q} oninput={() => (all = false)} placeholder={tr('catalog.searchHint')} aria-label={tr('catalog.search')}
          class="min-w-0 flex-1 bg-transparent text-[13px] text-text outline-none placeholder:text-text-3" />
        <kbd class="mono rounded-xs border border-line-2 px-1.5 text-[11px]">/</kbd>
      </label>
      <span id="sort-l" class="text-[12.5px] text-text-3">{tr('catalog.sort')}</span>
      <Select.Root type="single" value={sort} onValueChange={(value) => {
        if (value === 'updated' || value === 'name') sortOverride = value;
      }}>
        <Select.Trigger class="h-auto min-h-9 w-[180px] max-w-full whitespace-normal text-left" aria-labelledby="sort-l">{SORTS[sort]}</Select.Trigger>
        <Select.Content>{#each Object.entries(SORTS) as [v, l] (v)}<Select.Item value={v} label={l} />{/each}</Select.Content>
      </Select.Root>
    </div>
    <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
      <div role="group" aria-label={tr('catalog.category')} class="flex flex-wrap gap-1.5">
        {#each [['all', tr('common.all')], ...Object.keys(CATEGORIES).map(c => [c, categoryLabel(c as Category)])] as [v, l] (v)}
          <button aria-pressed={cat === v} onclick={() => { cat = v as typeof cat; all = false; }}
            class="h-7 rounded-full border px-3 text-[12.5px] {cat === v ? 'border-text bg-text text-bg' : 'border-line-2 text-text-2 hover:bg-hover'}">{l}</button>
        {/each}
      </div>
      <div class="flex flex-wrap gap-x-4 gap-y-1 text-[12.5px] text-text-2">
        <label class="flex items-center gap-1.5"><input type="checkbox" bind:checked={compatOnly} class="accent-[var(--accent)]" />{tr('catalog.compatOnly')}</label>
        <label class="flex items-center gap-1.5"><input type="checkbox" bind:checked={verifiedOnly} class="accent-[var(--accent)]" />{tr('catalog.verifiedOnly')}</label>
      </div>
    </div>
  </div>

  {#if !q.trim() && cat === 'all'}
    <section aria-labelledby="feat-h" class="grid gap-5 rounded-lg border border-line bg-raised p-4 md:grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)]">
      <div class="flex flex-col gap-2">
        <ModThumb region={featured.region} tint={featured.tint} height={220} />
        <p class="text-[12px] text-text-3">{tr('catalog.changesRegion', { region: regionLabel(featured.region) })}</p>
      </div>
      <div class="flex flex-col gap-2.5">
        <div class="flex items-center justify-between">
          <span class="text-[11.5px] font-medium tracking-wide text-accent-text uppercase">{tr('catalog.featured')}</span>
          <div class="flex items-center gap-1 text-[12px] text-text-3">
            <Button variant="ghost" size="icon-sm" onclick={() => (fi += 2)} aria-label={tr('catalog.previous')}><ChevronLeft aria-hidden="true" /></Button>
            <span aria-live="polite">{((fi % 3) + 3) % 3 + 1} / 3</span>
            <Button variant="ghost" size="icon-sm" onclick={() => (fi += 1)} aria-label={tr('catalog.next')}><ChevronRight aria-hidden="true" /></Button>
          </div>
        </div>
        <h2 id="feat-h" class="text-[20px] leading-7 font-semibold">{featured.name}</h2>
        <p class="text-[12px] text-text-3">{tr('catalog.by', { name: authorLine(featured) })} <span class="text-text-3">{tr('catalog.authorClaim')}</span></p>
        <p class="text-text-2">{featured.description}</p>
        <dl class="grid grid-cols-[110px_1fr] gap-x-3 gap-y-1 text-[12.5px]">
          <dt class="text-text-3">{tr('mod.compatibility')}</dt>
          <dd class="flex items-center gap-1">{#if compatible(featured)}<CircleCheck class="size-3.5 text-ok" aria-hidden="true" />{tr('catalog.works', { build: SAMPLE_BRAVE.build })}{:else}<TriangleAlert class="size-3.5 text-warn" aria-hidden="true" />{tr('sample.untested', { build: SAMPLE_BRAVE.short })}{/if}</dd>
          <dt class="text-text-3">{tr('catalog.supports')}</dt><dd>{tr('catalog.range', { min: featured.brave[0], max: featured.brave[1] })}</dd>
          <dt class="text-text-3">{tr('common.version')}</dt><dd><span class="mono">{featured.version}</span> · {ago(featured.updatedDaysAgo)}</dd>
        </dl>
        <div class="mt-auto flex flex-wrap gap-2 pt-2">
          <InstallButton mod={featured} size="default" />
          <Button variant="outline" onclick={() => open(featured)}>{tr('catalog.viewDetails')}</Button>
        </div>
      </div>
    </section>

  {/if}

  <section aria-labelledby="grid-h" class="flex flex-col gap-3">
    <div class="flex items-baseline justify-between">
      <h2 id="grid-h" class="text-[13px] font-semibold">{cat === 'all' ? TITLES[sort] : tr('catalog.categoryTitle', { title: TITLES[sort], category: categoryLabel(cat) })}</h2>
      <span class="text-[12px] text-text-3">{tr('catalog.modCount', { count: list.length })}</span>
    </div>
    {#if list.length === 0}
      <div class="flex flex-col items-center gap-2 rounded-lg border border-dashed border-line-2 p-10 text-center">
        <p class="font-medium">{tr('catalog.noMatches')}</p>
        <p class="text-text-2">
          {#if verifiedOnly}{tr('catalog.noVerified')}
          {:else if q.trim()}{cat === 'all' ? tr('catalog.noQuery', { query: q.trim() }) : tr('catalog.noCategoryQuery', { query: q.trim(), category: categoryLabel(cat) })}
          {:else}{tr('catalog.noCategory')}{/if}
        </p>
        <Button variant="outline" size="sm" onclick={clear}>{tr('catalog.clear')}</Button>
      </div>
    {:else}
      <ul class="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {#each grid as m (m.id)}
          <li class="flex flex-col overflow-hidden rounded-lg border border-line bg-raised transition-colors duration-[var(--dur-fast)] hover:border-line-2">
            <button onclick={() => open(m)} class="flex flex-1 flex-col gap-1.5 p-3 text-left transition-colors duration-[var(--dur-fast)] hover:bg-hover/70" aria-label={tr('catalog.openDetails', { name: m.name, author: m.authors[0].name })}>
              <ModThumb region={m.region} tint={m.tint} height={96} />
              <span class="mt-1 font-semibold">{m.name}</span>
              <span class="text-[12px] text-text-3">{m.authors[0].name} · {categoryLabel(m.category)}</span>
              <span class="line-clamp-2 text-text-2">{m.summary}</span>
            </button>
            <div class="flex items-center justify-between gap-2 border-t border-line px-3 py-2 text-[12px]">
              {#if compatible(m)}
                <span class="flex items-center gap-1 text-ok"><CircleCheck class="size-3.5 shrink-0" aria-hidden="true" />{SAMPLE_BRAVE.short}</span>
              {:else}
                <span class="flex items-center gap-1 text-warn"><TriangleAlert class="size-3.5 shrink-0" aria-hidden="true" />{m.needsBrave ? `${m.needsBrave}+` : tr('catalog.upTo', { version: m.brave[1] })}</span>
              {/if}
              <InstallButton mod={m} />
            </div>
          </li>
        {/each}
      </ul>
      {#if !all && list.length > 8}
        <div class="flex justify-center"><Button variant="outline" onclick={() => (all = true)}>{tr('catalog.showMore', { count: list.length - 8 })}</Button></div>
      {/if}
    {/if}
  </section>
</div>
