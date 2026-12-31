<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import { SAMPLE_UPDATES, SAMPLE_BRAVE } from '$lib/sample';
  import ModThumb from '$lib/components/ModThumb.svelte';
  import Banner from '$lib/components/Banner.svelte';
  import Pending from '$lib/components/Pending.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Switch } from '$lib/components/ui/switch';
  import * as Select from '$lib/components/ui/select';
  import * as Dialog from '$lib/components/ui/dialog';
  import { CircleCheck, TriangleAlert, LoaderCircle, ChevronDown, KeyRound, RefreshCw } from '@lucide/svelte';

  let checked = $state(new Date());
  let checking = $state(false);
  let open = $state<Record<string, boolean>>({});
  let skipped = $state(false);
  let dialog = $state(false);
  let agree = $state(false);

  const ready = $derived(SAMPLE_UPDATES.ready.filter((u) => app.sample[u.id]));
  const pendingReady = $derived(ready.filter((u) => app.sample[u.id]?.update));
  const d = SAMPLE_UPDATES.decide;
  const dState = $derived(app.installing[d.id] ? 'busy' : !app.sample[d.id] ? 'gone' : app.sample[d.id].update ? (skipped ? 'skipped' : 'idle') : 'done');
  const w = SAMPLE_UPDATES.waiting;
  const name = (id: string) => app.mod(id)?.name ?? id;

  function check() {
    checking = true;
    setTimeout(() => { checking = false; checked = new Date(); app.notify(tr('updates.checkedSample')); }, 1200);
  }
  const MODES = $derived([
    ['installCompatible', tr('settings.installCompatible'), tr('settings.updateModeHint')],
    ['downloadThenAsk', tr('settings.downloadAsk'), ''],
    ['notifyOnly', tr('settings.notifyOnly'), ''],
    ['disabled', tr('settings.noCheck'), tr('updates.manualCheck')]
  ] as const);
  const FREQ = $derived({ daily: tr('settings.daily'), sixHours: tr('settings.sixHours'), onOpen: tr('settings.onOpen') } as const);
</script>

<div class="mx-auto flex max-w-[900px] flex-col gap-5 p-6">
  <header class="flex flex-wrap items-start justify-between gap-3">
    <div>
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.updates')}</h1>
      <p class="text-text-2">{tr('updates.checkedAgainst', { time: checked, build: SAMPLE_BRAVE.build })}</p>
    </div>
    <Button variant="outline" onclick={check} disabled={checking}>{#if checking}<LoaderCircle class="animate-spin" aria-hidden="true" />{tr('settings.checking')}{:else}<RefreshCw aria-hidden="true" />{tr('updates.checkNow')}{/if}</Button>
  </header>
  <Banner issue="updates" title={tr('updates.sampleTitle')}>{tr('updates.sampleHint')}</Banner>
  <p class="rounded-md bg-sunken px-3 py-2.5 text-[12.5px] text-text-2">{tr('updates.braveExample', { build: SAMPLE_BRAVE.build, short: SAMPLE_BRAVE.short })}</p>

  <section aria-labelledby="ready-h">
    <div class="mb-2 flex items-center justify-between">
      <h2 id="ready-h" class="text-[15px] font-semibold">{tr('updates.ready')} <span class="mono text-[12px] font-normal text-text-3">{pendingReady.length}</span></h2>
      {#if pendingReady.length > 1}<Button size="sm" onclick={() => pendingReady.forEach((u) => app.sampleUpdate(u.id))}>{tr('updates.updateCompatible', { count: pendingReady.length })}</Button>{/if}
    </div>
    {#if ready.length && !pendingReady.length}
      <p class="mb-2 flex items-center gap-1.5 rounded-md border border-ok/40 bg-ok-soft px-3 py-2 text-[12.5px]"><CircleCheck class="size-4 text-ok" aria-hidden="true" />{tr('updates.installedCompatible')}</p>
    {/if}
    <ul class="flex flex-col gap-2">
      {#each ready as u (u.id)}
        {@const m = app.mod(u.id)!}
        {@const st = app.sample[u.id]}
        <li class="rounded-lg border border-line bg-raised p-3">
          <div class="flex flex-wrap items-center gap-3">
            <div class="w-12 shrink-0"><ModThumb region={m.region} tint={m.tint} height={34} /></div>
            <div class="min-w-0 flex-1">
              <p class="font-medium">{m.name} <span class="mono text-[12px] font-normal text-text-3">{u.from} → {u.to}</span></p>
              <p class="flex flex-wrap gap-x-3 text-[12px] text-text-3"><span class="text-ok">{tr('updates.testedOn', { version: SAMPLE_BRAVE.short })}</span><span>{tr('updates.noNewPermissions')}</span><span>{u.size}</span></p>
            </div>
            <Button size="sm" variant="ghost" aria-expanded={!!open[u.id]} onclick={() => (open[u.id] = !open[u.id])}>{tr('common.whatsNew')} <ChevronDown class="transition-transform {open[u.id] ? 'rotate-180' : ''}" aria-hidden="true" /></Button>
            {#if app.installing[u.id]}<span class="flex items-center gap-1 text-[12.5px] text-text-2"><LoaderCircle class="size-3.5 animate-spin" aria-hidden="true" />{tr('common.updating')}</span>
            {:else if st?.update}<Button size="sm" onclick={() => app.sampleUpdate(u.id)}>{tr('common.update')}</Button>
            {:else}<span class="flex items-center gap-1 text-[12.5px] text-ok"><CircleCheck class="size-3.5" aria-hidden="true" />{tr('common.updated')}</span>{/if}
          </div>
          {#if open[u.id]}<ul class="mt-2 list-disc border-t border-line pt-2 pl-5 text-[12.5px] text-text-2">{#each u.notes as n (n)}<li>{n}</li>{/each}</ul>{/if}
        </li>
      {:else}
        <li class="text-text-3">{tr('updates.noCompatible')}</li>
      {/each}
    </ul>
  </section>

  {#if dState !== 'gone'}
    <section aria-labelledby="decide-h">
      <h2 id="decide-h" class="mb-2 text-[15px] font-semibold">{tr('updates.decision')} <span class="mono text-[12px] font-normal text-text-3">{dState === 'idle' ? 1 : 0}</span></h2>
      <div class="rounded-lg border border-warn/40 bg-raised p-3.5">
        <div class="flex flex-wrap items-center gap-3">
          <div class="min-w-0 flex-1">
            <p class="font-medium">{name(d.id)} <span class="mono text-[12px] font-normal text-text-3">{d.from} → {d.to}</span></p>
            <p class="text-[12px] text-text-3">{tr('palette.by', { name: app.mod(d.id)?.authors[0].name ?? '' })} · {d.size}</p>
          </div>
          {#if dState === 'idle'}
            <Button size="sm" variant="outline" onclick={() => (skipped = true)}>{tr('updates.skip')}</Button>
            <Button size="sm" variant="outline" onclick={() => { agree = false; dialog = true; }}>{tr('updates.anywayAction')}</Button>
          {:else if dState === 'busy'}<span class="flex items-center gap-1 text-[12.5px]"><LoaderCircle class="size-3.5 animate-spin" aria-hidden="true" />{tr('common.updating')}</span>
          {:else if dState === 'done'}<span class="text-[12.5px] text-warn">{tr('updates.untestedUpdated')}</span>
          {:else}<span class="text-[12.5px] text-text-3">{tr('updates.skipped', { version: d.to })}</span><Button size="sm" variant="ghost" onclick={() => (skipped = false)}>{tr('common.undo')}</Button>{/if}
        </div>
        <ul class="mt-2 flex flex-col gap-1 text-[12.5px] text-text-2">
          <li class="flex gap-1.5"><TriangleAlert class="mt-0.5 size-3.5 shrink-0 text-warn" aria-hidden="true" />{tr('updates.untestedWarning', { version: SAMPLE_BRAVE.short })}</li>
          <li class="flex gap-1.5"><KeyRound class="mt-0.5 size-3.5 shrink-0 text-warn" aria-hidden="true" />{tr('updates.newPermission', { permission: d.permission.label })} <span class="mono text-text-3">{d.permission.id}</span></li>
        </ul>
      </div>
    </section>
  {/if}

  {#if app.sample[w.id]}
    <section aria-labelledby="wait-h">
      <h2 id="wait-h" class="mb-2 text-[15px] font-semibold">{tr('updates.waiting')} <span class="mono text-[12px] font-normal text-text-3">1</span></h2>
      <div class="rounded-lg border border-line bg-raised p-3.5">
        <p class="font-medium">{name(w.id)} <span class="mono text-[12px] font-normal text-text-3">{w.from} → {w.to}</span></p>
        <p class="text-[12.5px] text-text-2">{tr('updates.requiresBrave', { needed: w.needs, current: SAMPLE_BRAVE.build, version: w.from })}</p>
      </div>
    </section>
  {/if}

  <section aria-labelledby="auto-h" class="rounded-lg border border-line bg-raised p-4">
    <div class="mb-1 flex items-center gap-2"><h2 id="auto-h" class="text-[15px] font-semibold">{tr('updates.automatic')}</h2><Pending issue="updates" kind="off" /></div>
    <p class="mb-3 text-[12.5px] text-text-3">{tr('updates.backgroundHint')}</p>
    <fieldset class="flex flex-col gap-1">
      <legend class="mb-1 font-medium">{tr('settings.updateMode')}</legend>
      {#each MODES as [v, l, hint] (v)}
        <label class="flex items-start gap-2 rounded-md p-2 {app.prefs.updMode === v ? 'bg-hover' : ''}">
          <input type="radio" name="updmode" checked={app.prefs.updMode === v} onchange={() => app.setPref('updMode', v)} class="mt-1 accent-[var(--accent)]" />
          <span><span class="block">{l}</span>{#if hint}<span class="text-[12px] text-text-3">{hint}</span>{/if}</span>
        </label>
      {/each}
    </fieldset>
    {#each [['pause', tr('settings.pauseBroken'), tr('settings.pauseBrokenHint')], ['backup', tr('settings.backupBefore'), tr('updates.keepVersions', { count: Number(app.prefs.keep) })]] as [k, l, hint] (k)}
      <div data-row class="mt-2 flex items-center gap-4 border-t border-line pt-3">
        <div class="flex-1"><label for="u-{k}" class="font-medium">{l}</label><p class="text-[12px] text-text-3">{hint}</p></div>
        <Switch id="u-{k}" checked={app.on(k as 'pause' | 'backup')} onCheckedChange={(c: boolean) => app.setPref(k as 'pause' | 'backup', String(c))} />
      </div>
    {/each}
    <div data-row class="mt-2 flex flex-wrap items-center gap-4 border-t border-line pt-3">
      <label for="u-freq" class="flex-1 font-medium">{tr('settings.checkUpdates')}</label>
      <Select.Root type="single" value={app.prefs.freq} onValueChange={(v: string) => app.setPref('freq', v)}>
        <Select.Trigger id="u-freq" class="min-h-9 py-1.5 data-[size=default]:h-auto w-64 max-w-full whitespace-normal text-left">{FREQ[app.prefs.freq as keyof typeof FREQ]}</Select.Trigger>
        <Select.Content>{#each Object.entries(FREQ) as [v, l] (v)}<Select.Item value={v} label={l} />{/each}</Select.Content>
      </Select.Root>
    </div>
    <p class="mt-2 text-[12px] text-text-3">{tr('updates.manualCount')}</p>
  </section>
</div>

<Dialog.Root open={dialog} onOpenChange={(o: boolean) => (dialog = o)}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>{tr('updates.confirmTitle', { name: name(d.id), version: d.to })}</Dialog.Title>
      <Dialog.Description>{tr('updates.confirmDescription', { build: SAMPLE_BRAVE.build })}</Dialog.Description>
    </Dialog.Header>
    <p class="text-[12.5px] text-text-2">{tr('updates.backedUp', { version: d.from })}</p>
    <label class="flex items-start gap-2 text-[12.5px]"><input type="checkbox" bind:checked={agree} class="mt-0.5 accent-[var(--accent)]" />{tr('updates.acceptRisk')}</label>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => (dialog = false)}>{tr('updates.keepVersion', { version: d.from })}</Button>
      <Button disabled={!agree} onclick={() => { dialog = false; app.sampleUpdate(d.id); }}>{tr('updates.anyway')}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
