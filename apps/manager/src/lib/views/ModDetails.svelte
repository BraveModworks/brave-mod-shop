<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { app, ago, compatible } from '$lib/app.svelte';
  import { SAMPLE_BRAVE } from '$lib/sample';
  import { categoryLabel, regionLabel, levelLabel, authorLabel } from '$lib/catalog-labels';
  import { describeCapability } from '$lib/api';
  import ModThumb from '$lib/components/ModThumb.svelte';
  import InstallButton from '$lib/components/InstallButton.svelte';
  import Banner from '$lib/components/Banner.svelte';
  import { Button } from '$lib/components/ui/button';
  import { ShieldQuestion, TriangleAlert, CircleCheck, KeyRound, Info, ChevronRight } from '@lucide/svelte';

  let { id }: { id: string } = $props();
  const m = $derived(app.mod(id));
  const local = $derived(app.sample[id]);
  const busy = $derived(app.installing[id]);
  let tab = $state<'overview' | 'changelog' | 'versions' | 'deps'>('overview');
  let shot = $state(0);
  let confirm = $state(false);

  const shots = $derived(m?.shots ?? [{ label: tr('catalog.changesRegion', { region: regionLabel(m?.region ?? 'toolbar') }), rect: undefined }]);
  const tabs = $derived([
    ['overview', tr('mod.overview'), ''], ['changelog', tr('mod.changelog'), ''],
    ['versions', tr('mod.versions'), String(m?.versions?.length ?? 1)], ['deps', tr('mod.dependencies'), m?.requires ? String(m.requires.length) : '']
  ] as const);
  const SCALE = ['1.80', '1.81', '1.82', '1.83', '1.84', '1.85', '1.86'];
  const inRange = (v: string) => !!m && Number(v.split('.')[1]) >= Number(m.brave[0].split('.')[1]) && Number(v.split('.')[1]) <= Number(m.brave[1].split('.')[1]);
  const statusLabel = $derived({ active: tr('common.active'), disabled: tr('common.disabled'), incompat: tr('mod.pausedNotTested', { build: SAMPLE_BRAVE.short }), failed: tr('sample.applyFailed') });
  const levelFg = { Standard: 'text-text-3', Sensitive: 'text-warn', 'High risk': 'text-err' } as const;
  const versions = $derived(m?.versions ?? (m ? [{ version: m.version, date: ago(m.updatedDaysAgo), brave: `${m.brave[0]} – ${m.brave[1]}`, size: m.size, works: compatible(m) }] : []));
</script>

{#if !m}
  <p class="p-10 text-text-2">{tr('mod.catalogGone')}</p>
{:else}
  <div class="mx-auto flex max-w-[1180px] flex-col gap-5 p-6">
    <nav aria-label={tr('mod.breadcrumb')} class="flex items-center gap-1 text-[12.5px] text-text-3">
      <button class="rounded-xs px-1 hover:bg-hover hover:text-text" onclick={() => app.go({ name: 'discover' })}>{tr('nav.discover')}</button>
      <ChevronRight class="size-3" aria-hidden="true" /><span>{categoryLabel(m.category)}</span>
      <ChevronRight class="size-3" aria-hidden="true" /><span aria-current="page" class="text-text-2">{m.name}</span>
    </nav>
    <Banner issue="catalog" title={tr('mod.sampleTitle')}>{tr('mod.sampleHelp')}</Banner>

    <header class="flex flex-wrap items-start gap-4">
      <div class="flex min-w-0 flex-1 flex-col gap-1">
        <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{m.name}</h1>
        <p class="flex flex-wrap items-center gap-x-2 gap-y-1 text-[12.5px] text-text-3">
          {tr('catalog.by', { name: m.authors.map(authorLabel).join(', ') })}
          <span class="rounded-xs border border-line-2 px-1.5 text-[11px]" title={tr('mod.publisherClaim')}>{tr('mod.publisherUnverified')}</span>
          · {categoryLabel(m.category)} · <span class="mono">v{m.version}</span>
        </p>
        <p class="text-text-2">{m.summary}</p>
        {#if local}<p class="text-[12.5px] text-ok">{tr('mod.installedStatus', { version: local.version, status: statusLabel[local.status] })}</p>{/if}
      </div>
      <div class="flex flex-wrap items-center gap-2">
        {#if local && !local.update && !busy}
          <Button variant="outline" onclick={() => app.go({ name: 'installed', id })}>{tr('mod.configure')}</Button>
          <Button variant="outline" class="text-err hover:border-err/40 hover:bg-err-soft hover:text-err" onclick={() => (confirm = true)}>{tr('sample.uninstall')}</Button>
        {:else}
          <InstallButton mod={m} size="default" />
          {#if local && !busy}<Button variant="outline" class="text-err hover:border-err/40 hover:bg-err-soft hover:text-err" onclick={() => (confirm = true)}>{tr('sample.uninstall')}</Button>{/if}
        {/if}
      </div>
    </header>

    {#if confirm}
      <div role="alertdialog" aria-labelledby="un-h" aria-describedby="un-d" class="flex flex-wrap items-center gap-3 rounded-lg border border-warn/40 bg-warn-soft p-3">
        <div class="min-w-0 flex-1">
          <p id="un-h" class="font-medium">{tr('mod.uninstallQuestion', { name: m.name })}</p>
          <p id="un-d" class="text-[12.5px] text-text-2">{tr('mod.uninstallHelp', { region: regionLabel(m.region) })}</p>
        </div>
        <Button variant="outline" onclick={() => (confirm = false)}>{tr('sample.keep')}</Button>
        <Button variant="destructive" onclick={() => { confirm = false; app.sampleUninstall(id); }}>{tr('sample.uninstall')}</Button>
      </div>
    {/if}

    <section aria-label={tr('mod.screenshots')} class="flex flex-col gap-2">
      <ModThumb region={m.region} tint={m.tint} height={260} rect={shots[shot].rect} label={shots[shot].label} />
      <p class="text-[12px] text-text-3">{tr('mod.generatedPreview', { label: shots[shot].label })}</p>
      {#if shots.length > 1}
        <div class="flex gap-2" role="group" aria-label={tr('mod.chooseScreenshot')}>
          {#each shots as s, i (s.label)}
            <button onclick={() => (shot = i)} aria-pressed={shot === i} aria-label={s.label} class="w-24 rounded-md border-2 p-0.5 {shot === i ? 'border-accent-text' : 'border-transparent'}">
              <ModThumb region={m.region} tint={m.tint} height={52} rect={s.rect} label={s.label} />
            </button>
          {/each}
        </div>
      {/if}
    </section>

    <div class="grid gap-5 lg:grid-cols-[minmax(0,1fr)_320px]">
      <div class="min-w-0">
        <div role="tablist" aria-label={tr('mod.details')} class="flex flex-wrap gap-1 border-b border-line">
          {#each tabs as [tid, label, count] (tid)}
            <button role="tab" id="t-{tid}" aria-selected={tab === tid} aria-controls="p-{tid}" onclick={() => (tab = tid)}
              class="-mb-px flex items-center gap-1.5 border-b-2 px-3 py-2 text-[13px] {tab === tid ? 'border-primary text-text' : 'border-transparent text-text-2 hover:text-text'}">
              {label}{#if count}<span class="mono text-[11.5px] text-text-3">{count}</span>{/if}
            </button>
          {/each}
        </div>

        <div role="tabpanel" id="p-{tab}" aria-labelledby="t-{tab}" class="pt-4">
          {#if tab === 'overview'}
            <div class="flex flex-col gap-4">
              <p class="max-w-prose text-text-2">{m.description}</p>
              <section><h2 class="mb-1.5 text-[13px] font-semibold">{tr('mod.changes')}</h2>
                <ul class="list-disc pl-5 text-text-2">{#each m.changes ?? m.capabilities.map((c) => describeCapability(c.id)) as c (c)}<li>{c}</li>{/each}</ul></section>
              <section><h2 class="mb-1.5 text-[13px] font-semibold">{tr('mod.unchanged')}</h2>
                <ul class="list-disc pl-5 text-text-2">{#each m.doesnt ?? [tr('mod.noPageAccess'), tr('mod.noNetworkCapability')] as c (c)}<li>{c}</li>{/each}</ul></section>
              <section><h2 class="mb-1.5 text-[13px] font-semibold">{tr('mod.dataUse')}</h2><p class="text-text-2">{m.dataUse}</p>
                <p class="text-[12px] text-text-3">{tr('mod.disclosureReview')}</p></section>
              {#if m.tags.length}<p class="flex flex-wrap gap-1.5">{#each m.tags as t (t)}<span class="mono rounded-xs bg-sunken px-1.5 text-[11.5px] text-text-3">{t}</span>{/each}</p>{/if}
            </div>

          {:else if tab === 'changelog'}
            {#if m.changelog}
              <ol class="flex flex-col gap-4">
                {#each m.changelog as c (c.version)}
                  <li><p><span class="mono font-semibold">{c.version}</span> <span class="text-[12px] text-text-3">· {c.date}</span></p>
                    <ul class="mt-1 list-disc pl-5 text-text-2">{#each c.notes as n (n)}<li>{n}</li>{/each}</ul></li>
                {/each}
              </ol>
            {:else}<p class="text-text-3">{tr('mod.noChangelog')}</p>{/if}

          {:else if tab === 'versions'}
            <div class="overflow-x-auto rounded-lg border border-line">
              <table class="w-full text-[12.5px]">
                <thead class="bg-sunken text-left text-text-3"><tr>{#each [tr('common.version'), tr('mod.released'), 'Brave', tr('mod.size'), tr('mod.supportsBuild', { build: SAMPLE_BRAVE.short }), tr('mod.action')] as h (h)}<th scope="col" class="px-3 py-2 font-medium">{h}</th>{/each}</tr></thead>
                <tbody>
                  {#each versions as v, i (v.version)}
                    {@const cur = local?.version === v.version}
                    <tr class="border-t border-line">
                      <td class="mono px-3 py-2">{v.version}{#if i === 0} <span class="rounded-xs bg-accent-soft px-1 font-sans text-[11px] text-accent-text">{tr('mod.latest')}</span>{/if}</td>
                      <td class="px-3 py-2 text-text-2">{v.date}</td><td class="px-3 py-2 text-text-2">{v.brave}</td><td class="px-3 py-2 text-text-2">{v.size}</td>
                      <td class="px-3 py-2 {v.works ? 'text-text-2' : 'text-text-3'}">{v.works ? tr('mod.supported') : tr('mod.outsideRange')}</td>
                      <td class="px-3 py-2">
                        {#if cur}<span class="text-ok">{tr('nav.installed')}</span>
                        {:else if !v.works}<span class="text-text-3">{tr('mod.notFor', { build: SAMPLE_BRAVE.short })}</span>
                        {:else if !busy}
                          <Button size="sm" variant="outline" onclick={() => (!local ? app.sampleInstall(id) : i === 0 ? app.sampleUpdate(id) : app.sampleRollback(id))}>{!local ? tr('common.install') : i === 0 ? tr('common.update') : tr('sample.rollback')}</Button>
                        {/if}
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>

          {:else}
            {#if m.requires}
              <section class="mb-4"><h2 class="mb-2 text-[13px] font-semibold">{tr('mod.required')}</h2>
                <ul class="flex flex-col gap-2">{#each m.requires as d (d.name)}<li class="flex items-center justify-between gap-3 rounded-md border border-line bg-raised p-2.5"><span><span class="block font-medium">{d.name}</span><span class="text-[12px] text-text-3">{d.detail}</span></span><span class="text-[12px] text-text-2">{d.state}</span></li>{/each}</ul></section>
              <section><h2 class="mb-2 text-[13px] font-semibold">{tr('mod.interactions')}</h2>
                <ul class="flex flex-col gap-2">{#each m.interactions ?? [] as d (d.name)}<li class="flex items-center justify-between gap-3 rounded-md border border-line bg-raised p-2.5"><span><span class="block font-medium">{d.name}</span><span class="text-[12px] text-text-3">{d.detail}</span></span><span class="text-[12px] {d.state === 'Overlap' ? 'text-warn' : 'text-ok'}">{d.state}</span></li>{/each}</ul></section>
            {:else}<p class="text-text-3">{tr('mod.noDependencies')}</p>{/if}
          {/if}
        </div>
      </div>

      <aside class="flex flex-col gap-3" aria-label={tr('mod.about')}>
        <section class="rounded-lg border border-line bg-raised p-3.5">
          <h2 class="mb-2 text-[13px] font-semibold">{tr('mod.compatibility')}</h2>
          {#if compatible(m)}<p class="flex gap-2"><CircleCheck class="mt-0.5 size-4 shrink-0 text-ok" aria-hidden="true" />{tr('catalog.works', { build: SAMPLE_BRAVE.build })}</p>
          {:else}<p class="flex gap-2 text-warn"><TriangleAlert class="mt-0.5 size-4 shrink-0" aria-hidden="true" />{m.needsBrave ? tr('mod.needsBrave', { build: m.needsBrave }) : tr('sample.untested', { build: SAMPLE_BRAVE.short })}</p>{/if}
          <p class="mt-1 text-[12.5px] text-text-2">{tr('mod.supportedRange', { min: m.brave[0], max: m.brave[1] })}</p>
          <div class="mt-2 flex flex-wrap items-start gap-1" aria-label={tr('mod.braveVersions')}>
            {#each SCALE as v (v)}
              <span class="flex flex-col items-center rounded-xs border px-1.5 py-0.5 text-[11px] {inRange(v) ? 'border-ok bg-ok-soft text-ok' : 'border-line text-text-3'}">
                {v}{#if v === SAMPLE_BRAVE.short}<span class="text-[10px] text-text">▲ {tr('mod.you')}</span>{/if}
              </span>
            {/each}
          </div>
          <p class="mt-2 text-[12px] text-text-3">{tr('mod.testedClaim', { builds: m.testedBuilds.length ? m.testedBuilds.join(', ') : tr('mod.noneListed') })}</p>
          <ul class="mt-2 flex flex-col gap-0.5 text-[12.5px]"><li class="flex justify-between"><span>Windows 11</span><span class="text-ok">{tr('mod.supported')}</span></li><li class="flex justify-between"><span>Windows 10</span><span class="text-ok">{tr('mod.supported')}</span></li><li class="flex justify-between"><span>Linux</span><span class="text-ok">{tr('mod.supported')}</span></li><li class="flex justify-between"><span>macOS</span><span class="text-text-3">{tr('mod.unsupported')}</span></li></ul>
        </section>

        <section class="rounded-lg border border-line bg-raised p-3.5">
          <h2 class="mb-2 flex items-center gap-1.5 text-[13px] font-semibold"><KeyRound class="size-3.5" aria-hidden="true" />{tr('mod.permissions')} <span class="font-normal text-text-3">· {tr('mod.capabilityCount', { count: m.capabilities.length })}</span></h2>
          <ul class="flex flex-col gap-2">
            {#each m.capabilities as c (c.id)}
              <li><p class="flex justify-between gap-2"><span>{describeCapability(c.id)}</span><span class="text-[12px] {levelFg[c.level]}">{levelLabel(c.level)}</span></p>
                <p class="mono text-[11px] text-text-3">{c.id}</p>{#if c.note}<p class="text-[12px] text-text-2">{c.note}</p>{/if}</li>
            {/each}
          </ul>
          <p class="mt-2 border-t border-line pt-2 text-[12px] text-text-2">{tr('mod.noAccess')}</p>
          <p class="mt-1 text-[12px] text-text-3">{tr('mod.capabilityReview')}</p>
        </section>

        <section class="rounded-lg border border-line bg-raised p-3.5">
          <h2 class="mb-2 flex items-center gap-1.5 text-[13px] font-semibold"><ShieldQuestion class="size-3.5" aria-hidden="true" />{tr('mod.security')}</h2>
          <dl class="flex flex-col gap-1 text-[12.5px]">
            <div class="flex justify-between gap-2"><dt class="text-text-3">{tr('mod.signature')}</dt><dd>{tr('mod.unsignedSample')}</dd></div>
            <div class="flex justify-between gap-2"><dt class="text-text-3">{tr('mod.publisher')}</dt><dd>{tr('mod.notVerified')}</dd></div>
            <div class="flex justify-between gap-2"><dt class="text-text-3">{tr('mod.humanReview')}</dt><dd>{tr('mod.notReviewed')}</dd></div>
          </dl>
          <p class="mt-2 flex gap-1.5 text-[12px] text-text-3"><Info class="mt-0.5 size-3.5 shrink-0" aria-hidden="true" />{tr('mod.signatureHelp')}</p>
          <button class="mt-2 text-[12px] text-text-3 underline" onclick={() => app.notify(tr('mod.reportPending'))}>{tr('mod.report')}</button>
        </section>

        <section class="rounded-lg border border-line bg-raised p-3.5">
          <h2 class="mb-2 text-[13px] font-semibold">{tr('mod.metadata')}</h2>
          <dl class="grid grid-cols-[minmax(80px,auto)_minmax(0,1fr)] gap-x-2 gap-y-1 text-[12.5px]">
            <dt class="text-text-3">{tr('common.version')}</dt><dd class="mono">{m.version}</dd>
            <dt class="text-text-3">{tr('common.updated')}</dt><dd>{m.changelog?.[0]?.date ?? ago(m.updatedDaysAgo)}</dd>
            <dt class="text-text-3">{tr('mod.size')}</dt><dd>{m.size}</dd>
            <dt class="text-text-3">{tr('marketplace.license')}</dt><dd class="mono">{m.license}</dd>
            <dt class="text-text-3">{tr('mod.source')}</dt><dd class="mono truncate text-[12px]" title={m.repository}>{m.repository}</dd>
          </dl>
        </section>
      </aside>
    </div>
  </div>
{/if}
