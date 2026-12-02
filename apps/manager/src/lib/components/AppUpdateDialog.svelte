<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { formatCopy } from '$lib/ui-copy';
  // App update flow: available → updating (download, verify, apply, reload) → done or rolled back.
  // Runs on a placeholder release until the update service exists (#53).
  import { app } from '$lib/app.svelte';
  import { appUpdate, CURRENT_VERSION, SAMPLE_APP_RELEASE as R } from '$lib/appUpdate.svelte';
  import Banner from './Banner.svelte';
  import StepIcon from './StepIcon.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';
  import { ArrowRight, CircleCheck, Download, LoaderCircle, RefreshCw, RotateCcw, TriangleAlert } from '@lucide/svelte';

  const busy = $derived(appUpdate.phase === 'updating');
  const C = 2 * Math.PI * 52;
  const brave = $derived(app.releaseBrave);
</script>

<Dialog.Root open={appUpdate.open} onOpenChange={(o: boolean) => { if (!o) appUpdate.close(); }}>
  <Dialog.Content class="gap-5 sm:max-w-[600px]" showCloseButton={!busy} escapeKeydownBehavior={busy ? 'ignore' : 'close'} interactOutsideBehavior={busy ? 'ignore' : 'close'}>
    {#if appUpdate.phase === 'checking' || appUpdate.phase === 'idle'}
      <Dialog.Header>
        <Dialog.Title>{tr('appUpdate.checking')}</Dialog.Title>
        <Dialog.Description class="flex items-center gap-2"><LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{tr('appUpdate.looking')}</Dialog.Description>
      </Dialog.Header>

    {:else if appUpdate.phase === 'available'}
      <div class="flex flex-wrap items-end justify-between gap-3 pr-8">
        <Dialog.Header class="gap-1">
          <p class="text-[11.5px] font-semibold tracking-[0.06em] text-accent-text uppercase">{tr('appUpdate.available')}</p>
          <Dialog.Title class="text-[22px] leading-7 font-semibold">BraveModworks {R.version}</Dialog.Title>
          <Dialog.Description class="sr-only-x">{tr('appUpdate.availableDescription', { version: R.version, current: CURRENT_VERSION })}</Dialog.Description>
        </Dialog.Header>
        <p class="mono flex items-center gap-2 text-[12.5px]" aria-hidden="true">
          <span class="rounded-sm bg-hover px-2 py-1 text-text-2">{CURRENT_VERSION}</span><ArrowRight class="size-3.5 text-text-3" />
          <span class="rounded-sm bg-accent-soft px-2 py-1 font-medium text-accent-text">{R.version}</span>
        </p>
      </div>
      <Banner issue="service" title={tr('appUpdate.sampleTitle')}>{tr('appUpdate.sampleHelp')}</Banner>
      <section aria-labelledby="au-new">
        <h3 id="au-new" class="mb-1.5 font-semibold">{tr('common.whatsNew')}</h3>
        <ul class="flex list-disc flex-col gap-1 pl-5 text-text-2">{#each R.notes as n (n)}<li>{tr(n)}</li>{/each}</ul>
      </section>
      <ul aria-label={tr('appUpdate.before')} class="grid grid-cols-1 gap-2 sm:grid-cols-3">
        {#each [[!!brave, brave ? `Brave ${brave.short}` : tr('setup.braveMissing'), brave ? tr('appUpdate.buildSupported') : tr('appUpdate.modsOff')], [true, tr('installed.mods'), tr('appUpdate.stayEnabled')], [true, tr('appUpdate.downloadSize', { size: R.size }), tr('appUpdate.signed')]] as [ok, title, sub] (title)}
          <li class="flex flex-col gap-1 rounded-md border border-line bg-sunken p-2.5">
            {#if ok}<CircleCheck class="size-4 text-ok" aria-hidden="true" />{:else}<TriangleAlert class="size-4 text-warn" aria-hidden="true" />{/if}
            <span class="text-[12.5px] font-semibold">{title}</span><span class="text-[12px] text-text-3">{sub}</span>
          </li>
        {/each}
      </ul>
      <label class="flex items-center gap-2 text-[12.5px] text-text-2"><input type="checkbox" bind:checked={appUpdate.simulateFailure} class="accent-[var(--accent)]" />{tr('appUpdate.simulateFailure')}</label>
      <Dialog.Footer>
        <Button variant="ghost" onclick={() => appUpdate.close()}>{tr('appUpdate.later')}</Button>
        <Button onclick={() => appUpdate.start()}><Download aria-hidden="true" />{tr('appUpdate.now')}</Button>
      </Dialog.Footer>

    {:else if appUpdate.phase === 'updating'}
      <Dialog.Header>
        <Dialog.Title class="text-[20px] leading-7">{tr('appUpdate.updating', { version: R.version })}</Dialog.Title>
        <Dialog.Description>{tr('appUpdate.updatingHelp')}</Dialog.Description>
      </Dialog.Header>
      <ol aria-label={tr('appUpdate.steps')} class="grid grid-cols-2 gap-2 sm:grid-cols-4">
        {#each appUpdate.steps as st, i (st.id)}
          <li class="flex flex-col gap-1.5">
            <div class="flex items-center">
              <StepIcon state={st.state} />
              {#if i < appUpdate.steps.length - 1}<span class="mx-2 h-0.5 flex-1 rounded-full {st.state === 'done' ? 'bg-ok/60' : 'bg-line-2'}" aria-hidden="true"></span>{/if}
            </div>
            <span class="text-[12.5px] {st.state === 'active' ? 'font-semibold' : st.state === 'pending' ? 'text-text-3' : 'text-text-2'}">{tr(st.label)}</span>
            <span class="mono truncate text-[11px] {st.state === 'active' ? 'text-accent-text' : st.state === 'done' ? 'text-ok' : 'text-text-3'}">{formatCopy(st.detail)}</span>
          </li>
        {/each}
      </ol>
      <div class="flex items-center gap-5 rounded-lg border border-line bg-sunken p-4">
        <div class="relative size-[96px] shrink-0">
          <svg viewBox="0 0 120 120" class="size-full -rotate-90" role="img" aria-label={tr('appUpdate.progress', { fraction: appUpdate.progress / 100 })}>
            <circle cx="60" cy="60" r="52" fill="none" stroke="var(--active)" stroke-width="9" />
            <circle cx="60" cy="60" r="52" fill="none" stroke="var(--accent)" stroke-width="9" stroke-linecap="round" stroke-dasharray={C} stroke-dashoffset={C * (1 - appUpdate.progress / 100)} class="transition-[stroke-dashoffset] duration-150" />
          </svg>
          <span class="absolute inset-0 grid place-items-center text-[22px] font-semibold tabular-nums">{tr('setup.percent', { fraction: appUpdate.progress / 100 })}</span>
        </div>
        <div class="flex min-w-0 flex-col gap-1">
          <p aria-live="polite" class="flex items-center gap-2 font-semibold"><LoaderCircle class="size-4 animate-spin text-accent-text" aria-hidden="true" />{tr('setup.currentTask', { task: appUpdate.active ? tr(appUpdate.active.label) : tr('setup.starting') })}</p>
          <p class="text-[12.5px] text-text-2">{tr('appUpdate.restoreHelp', { version: CURRENT_VERSION })}</p>
        </div>
      </div>

    {:else if appUpdate.phase === 'done'}
      <Dialog.Header>
        <span class="mb-1 grid size-11 place-items-center rounded-full bg-ok-soft"><CircleCheck class="size-6 text-ok" aria-hidden="true" /></span>
        <Dialog.Title class="text-[20px] leading-7">{tr('appUpdate.onVersion', { version: R.version })}</Dialog.Title>
        <Dialog.Description>{tr('appUpdate.done')}</Dialog.Description>
      </Dialog.Header>
      <Dialog.Footer><Button onclick={() => appUpdate.close()}>{tr('task.done')}</Button></Dialog.Footer>

    {:else}
      <div class="flex items-center gap-3 pr-8">
        <span class="grid size-11 shrink-0 place-items-center rounded-lg border border-err/40 bg-err-soft"><RotateCcw class="size-5 text-err" aria-hidden="true" /></span>
        <Dialog.Header class="gap-0.5">
          <Dialog.Title class="text-[20px] leading-7">{tr('appUpdate.failed')}</Dialog.Title>
          <Dialog.Description>{tr('appUpdate.backOn', { version: CURRENT_VERSION })}</Dialog.Description>
        </Dialog.Header>
      </div>
      <ol aria-label={tr('appUpdate.whatHappened')} class="flex flex-col gap-0.5 rounded-lg border border-line bg-sunken p-1.5">
        {#each appUpdate.steps as st (st.id)}
          <li class="flex items-center gap-3 rounded-md px-2.5 py-2">
            <StepIcon state={st.state} />
            <span class="w-28 {st.state === 'failed' ? 'font-semibold text-err' : 'text-text-2'}">{st.id === 'reload' ? tr('appUpdate.restore') : tr(st.label)}</span>
            <span class="mono min-w-0 flex-1 truncate text-[11.5px] text-text-3">{formatCopy(st.detail)}</span>
          </li>
        {/each}
      </ol>
      <p class="text-[12.5px] text-text-2">{appUpdate.failure ? formatCopy(appUpdate.failure) : tr('common.unknownError')} {tr('appUpdate.closeOther')}</p>
      <Dialog.Footer>
        <Button variant="ghost" onclick={() => appUpdate.close()}>{tr('window.close')}</Button>
        <Button onclick={() => { appUpdate.simulateFailure = false; appUpdate.start(); }}><RefreshCw aria-hidden="true" />{tr('common.tryAgain')}</Button>
      </Dialog.Footer>
    {/if}
  </Dialog.Content>
</Dialog.Root>
