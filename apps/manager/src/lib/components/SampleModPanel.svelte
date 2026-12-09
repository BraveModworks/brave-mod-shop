<script lang="ts">
  // Detail panel for a placeholder installed mod: every status, action and setting from the design.
  // Actions change local state only until the installed-mod lifecycle exists (#49).
  import { tr } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import { SAMPLE_INSTALLED, SAMPLE_BRAVE } from '$lib/sample';
  import { countFields, same } from '$lib/fields';
  import SettingsCard from './SettingsCard.svelte';
  import Pending from './Pending.svelte';
  import { Switch } from '$lib/components/ui/switch';
  import { Button } from '$lib/components/ui/button';
  import { CircleAlert, TriangleAlert, RotateCcw, LoaderCircle } from '@lucide/svelte';

  let { id }: { id: string } = $props();
  const m = $derived(app.mod(id)!);
  const s = $derived(app.sample[id]);
  const def = $derived(SAMPLE_INSTALLED.find((x) => x.id === id));
  const busy = $derived(app.installing[id]);
  const other = $derived(def?.conflict ? app.mod(def.conflict) : undefined);
  const winner = $derived(app.loadOrder.at(-1));
  const changedCount = $derived(def && s ? def.groups.flatMap((g) => g.fields).filter((f) => (f.key in s.values && !same(s.values[f.key], f.default)) || s.matchTheme.includes(f.key)).length : 0);
  let retrying = $state(false);
  let confirmUninstall = $state(false);

  const statusText = $derived({ active: tr('common.active'), disabled: tr('common.disabled'), incompat: tr('common.incompatible'), failed: tr('common.failed') });
  const statusTone = { active: 'text-ok', disabled: 'text-text-3', incompat: 'text-warn', failed: 'text-err' } as const;
  function setWinner(w: string) {
    app.loadOrder = [...app.loadOrder.filter((x) => x !== w), w];
    app.conflictReviewed = true;
  }
  function retry() {
    retrying = true;
    setTimeout(() => { retrying = false; app.notify(tr('sample.retryFailed'), true); }, 1200);
  }
  const resetSettings = () => { app.sample[id].values = {}; app.sample[id].matchTheme = []; app.notify(tr('mod.form.resetNotice', { name: m.name })); };
</script>

{#if s && m}
  <div class="mx-auto flex max-w-[820px] flex-col gap-5 p-6">
    <header class="flex flex-wrap items-start gap-4">
      <div class="min-w-0 flex-1">
        <div class="flex items-center gap-2"><h2 class="text-[20px] leading-7 font-semibold">{m.name}</h2><Pending issue="lifecycle" /></div>
        <p class="text-[12.5px] text-text-3"><span class="mono">{s.version}</span> · {m.authors[0].name}</p>
        <p class="mt-0.5 text-[12.5px] font-medium {statusTone[s.status]}">{statusText[s.status]}{s.forced ? ' · ' + tr('sample.forced') : ''}</p>
      </div>
      <label class="flex items-center gap-2 text-[13px]">
        <Switch checked={s.status === 'active'} disabled={!!busy || s.status === 'failed' || (s.status === 'incompat' && !s.forced)} aria-label={tr('sample.toggle', { name: m.name })}
          onCheckedChange={(c: boolean) => (app.sample[id].status = c ? 'active' : 'disabled')} />
        {s.status === 'active' ? tr('common.on') : tr('common.off')}
      </label>
    </header>

    {#if s.status === 'failed'}
      <section role="alert" class="rounded-lg border border-err/40 bg-err-soft p-3.5">
        <p class="flex items-center gap-1.5 font-medium"><CircleAlert class="size-4 text-err" aria-hidden="true" />{tr('sample.applyFailed')}</p>
        <p class="mt-1 text-text-2">{tr('sample.failedDescription', { build: SAMPLE_BRAVE.build })}</p>
        <p class="mono mt-1 text-[11.5px] text-text-3">{tr('sample.failedDetail', { minutes: 2 })}</p>
        <div class="mt-2 flex flex-wrap gap-2">
          {#if s.prev}<Button size="sm" onclick={() => app.sampleRollback(id)} disabled={!!busy}>{tr('sample.rollbackTo', { version: s.prev })}</Button>{/if}
          <Button size="sm" variant="outline" onclick={retry} disabled={retrying}>{#if retrying}<LoaderCircle class="animate-spin" aria-hidden="true" />{tr('sample.retrying')}{:else}{tr('common.tryAgain')}{/if}</Button>
          <Button size="sm" variant="ghost" onclick={() => app.notify(tr('sample.logPending'))}>{tr('sample.viewLog')}</Button>
        </div>
      </section>
    {:else if s.status === 'incompat' || s.forced}
      <section class="rounded-lg border border-warn/40 bg-warn-soft p-3.5">
        <p class="flex items-center gap-1.5 font-medium"><TriangleAlert class="size-4 text-warn" aria-hidden="true" />{tr('sample.paused', { build: SAMPLE_BRAVE.short })}</p>
        <p class="mt-1 text-text-2">{tr('sample.pausedDescription', { version: s.update ?? m.version, build: SAMPLE_BRAVE.short })}</p>
        <div class="mt-2 flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onclick={() => app.go({ name: 'updates' })}>{tr('sample.reviewUpdate')}</Button>
          {#if !s.forced}<Button size="sm" variant="ghost" onclick={() => { app.sample[id].forced = true; app.sample[id].status = 'active'; }}>{tr('sample.force')}</Button>{/if}
        </div>
        {#if s.forced}<p class="mt-2 text-[12.5px] text-text-2">{tr('sample.forceWarning')}</p>{/if}
      </section>
    {/if}

    {#if other && app.sample[other.id]}
      <fieldset class="rounded-lg border border-line bg-raised p-3.5">
        <legend class="px-1 font-medium">{tr('sample.conflictsWith', { name: other.name })}</legend>
        <p class="text-[12.5px] text-text-2">{tr('sample.conflictHelp')}</p>
        <div class="mt-2 flex flex-col gap-1">
          {#each [m, other] as x (x.id)}
            <label class="flex items-center gap-2"><input type="radio" name="win-{id}" checked={winner === x.id} onchange={() => setWinner(x.id)} class="accent-[var(--accent)]" />{tr('sample.winner', { name: x.name })}</label>
          {/each}
        </div>
        {#if app.conflictReviewed}<p class="mt-2 text-[12px] text-text-3">{tr('sample.conflictResolved', { name: app.mod(winner!)?.name ?? winner ?? '' })}</p>{/if}
      </fieldset>
    {/if}

    {#if s.update}
      <div class="flex flex-wrap items-center gap-3 rounded-lg border border-line bg-raised p-3.5">
        <div class="min-w-0 flex-1">
          <p class="font-medium">{tr('sample.updateAvailable', { version: s.update })}</p>
          <p class="text-[12.5px] {s.status === 'incompat' ? 'text-warn' : 'text-ok'}">{s.status === 'incompat' ? tr('sample.untested', { build: SAMPLE_BRAVE.short }) : tr('sample.compatible', { build: SAMPLE_BRAVE.build })}</p>
        </div>
        {#if s.status === 'incompat'}<Button size="sm" variant="outline" onclick={() => app.go({ name: 'updates' })}>{tr('common.review')}</Button>
        {:else}<Button size="sm" disabled={!!busy} onclick={() => app.sampleUpdate(id)}>{busy ? tr(busy) : tr('common.update')}</Button>{/if}
      </div>
    {/if}

    <SettingsCard {id} count={def ? countFields(def.groups) : 0} changed={changedCount} />

    <section>
      <h3 class="mb-2 text-[15px] font-semibold">{tr('common.version')}</h3>
      <ul class="overflow-hidden rounded-lg border border-line bg-raised">
        <li class="flex items-center gap-3 border-b border-line px-3.5 py-2.5 last:border-b-0"><span class="mono flex-1">{s.version}</span><span class="text-[12px] text-ok">{tr('sample.current')}</span>
          {#if s.rolledFrom}<Button size="sm" variant="ghost" disabled={!!busy} onclick={() => app.sampleUndoRollback(id)}>{tr('sample.undoRollback')}</Button>{/if}</li>
        {#if s.prev}
          <li class="flex items-center gap-3 px-3.5 py-2.5"><span class="mono">{s.prev}</span><span class="flex-1 text-[12px] text-text-3">{tr('sample.backup', { build: SAMPLE_BRAVE.short })}</span>
            <Button size="sm" variant="outline" disabled={!!busy} onclick={() => app.sampleRollback(id)}><RotateCcw aria-hidden="true" />{tr('sample.rollback')}</Button></li>
        {:else if !s.rolledFrom}
          <li class="px-3.5 py-2.5 text-[12.5px] text-text-3">{def?.noPrevBrave ? tr('sample.noCompatibleBackup', { build: def.noPrevBrave }) : tr('sample.noBackup')}</li>
        {/if}
      </ul>
    </section>

    <div class="flex flex-wrap gap-2 border-t border-line pt-4">
      <Button variant="outline" size="sm" onclick={() => app.go({ name: 'mod', id })}>{tr('sample.modPage')}</Button>
      <Button variant="outline" size="sm" onclick={resetSettings}>{tr('mod.form.resetAll')}</Button>
      {#if confirmUninstall}
        <span class="self-center text-[12.5px] text-text-2">{tr('sample.confirmUninstall', { name: m.name })}</span>
        <Button variant="outline" size="sm" onclick={() => (confirmUninstall = false)}>{tr('sample.keep')}</Button>
        <Button variant="destructive" size="sm" onclick={() => { confirmUninstall = false; app.sampleUninstall(id); }}>{tr('sample.uninstall')}</Button>
      {:else}
        <Button variant="outline" size="sm" class="text-err hover:border-err/40 hover:bg-err-soft hover:text-err" disabled={!!busy} onclick={() => (confirmUninstall = true)}>{tr('sample.uninstall')}</Button>
      {/if}
    </div>
  </div>
{/if}
