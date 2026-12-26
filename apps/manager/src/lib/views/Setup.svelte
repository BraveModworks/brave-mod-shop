<script lang="ts">
  import { getLocale, LANGUAGE_NAMES, tr } from '$lib/i18n.svelte';
  import { formatCopy } from '$lib/ui-copy';
  // First-run setup wizard, shown once before the main window. Each task calls the manager.
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { app } from '$lib/app.svelte';
  import { desktopUpdate } from '$lib/desktopUpdate.svelte';
  import { setup, SETUP_STEPS } from '$lib/setup.svelte';
  import { braveShort, inTauri } from '$lib/api';
  import { desktopUpdateMode } from '$lib/preferences';
  import Pending from '$lib/components/Pending.svelte';
  import StepIcon from '$lib/components/StepIcon.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Select from '$lib/components/ui/select';
  import { ShieldCheck, Crosshair, LockKeyhole, ArrowRight, ArrowLeft, LoaderCircle, CircleCheck, TriangleAlert, RefreshCw, Package, Download, ChevronDown } from '@lucide/svelte';
  import symbol from '../../assets/symbol-256.png';

  const desktop = inTauri();
  const win = () => (desktop ? getCurrentWindow() : null);
  const MODES = $derived<[mode: string, label: string, hint: string][]>([
    ...(desktop ? [] : [
      ['installCompatible', tr('settings.installCompatible'), tr('settings.updateModeHint')],
      ['downloadThenAsk', tr('settings.downloadAsk'), '']
    ] as [string, string, string][]),
    ['notifyOnly', tr('settings.notifyOnly'), desktop ? tr('modUpdates.modeHint') : ''],
    ['disabled', tr('settings.noCheck'), tr('setup.manualUpdate')]
  ]);
  const mode = $derived(desktop ? desktopUpdateMode(app.prefs.updMode) : app.prefs.updMode);
  const FREQ = $derived({ daily: tr('settings.daily'), sixHours: tr('settings.sixHours'), onOpen: tr('settings.onOpen') });
  const THEMES = $derived([['system', tr('appearance.system')], ['dark', tr('appearance.dark')], ['light', tr('appearance.light')]] as const);
  const FEATURES = $derived<{ icon: typeof ShieldCheck; tone: string; title: string; body: string }[]>([
    { icon: ShieldCheck, tone: 'text-ok', title: tr('setup.intact'), body: tr('setup.intactHelp') },
    { icon: Crosshair, tone: 'text-info', title: tr('setup.match'), body: tr('setup.matchHelp') },
    { icon: LockKeyhole, tone: 'text-accent-text', title: tr('setup.verified'), body: tr('setup.verifiedHelp') }
  ]);

  let showLog = $state(true);
  const s = $derived(setup.step);
  const stepState = (i: number) => (i < s || (i === 3 && s === 3 && setup.complete) ? 'done' : i === s ? 'active' : 'pending');

  $effect(() => { if (s === 1 && setup.brave === null && !setup.detecting) setup.detect(); });
  const modeLabel = $derived(MODES.find(([v]) => v === mode)?.[1] ?? mode);
  const otherBrave = $derived(setup.brave?.filter((b) => b.channel !== 'Release' && b.build) ?? []);
  const summary = $derived([
    [tr('setup.store'), setup.usage?.path ?? tr('setup.storeReady')],
    ['Brave', setup.release?.build ? `Release ${setup.release.build}` : tr('setup.notFoundYet')],
    [tr('settings.modUpdates'), modeLabel],
    [tr('appearance.theme'), THEMES.find(([v]) => v === app.prefs.theme)?.[1] ?? app.prefs.theme]
  ]);
</script>

<div class="flex h-full flex-col bg-bg">
  <header data-tauri-drag-region class="flex h-10 shrink-0 items-center gap-3 border-b border-line bg-sunken pl-3 select-none">
    <img src={symbol} alt="" class="pointer-events-none size-5" />
    <span data-tauri-drag-region class="flex-1 text-[13px] font-semibold">Brave<span class="text-accent-text">Mod</span>works <span class="font-normal text-text-3">{tr('setup.title')}</span></span>
    <div class="flex h-full">
      <button aria-label={tr('window.minimize')} onclick={() => void win()?.minimize()} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-hover hover:text-text">
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10" stroke="currentColor" /></svg>
      </button>
      <button aria-label={tr('window.close')} onclick={() => void win()?.close()} class="grid w-[46px] place-items-center text-text-2 transition-colors duration-[var(--dur-fast)] hover:bg-[#C42B1C] hover:text-white">
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M.5.5l9 9M9.5.5l-9 9" stroke="currentColor" /></svg>
      </button>
    </div>
  </header>

  <div class="flex min-h-0 flex-1">
    <nav aria-label={tr('setup.steps')} class="relative flex w-[236px] shrink-0 flex-col justify-between overflow-hidden border-r border-line bg-sunken px-4 pt-6 pb-4">
      <div aria-hidden="true" class="setup-rail-glow pointer-events-none absolute inset-0"></div>
      <div class="relative">
        <p class="px-2 pb-4 text-[11px] font-semibold tracking-[0.08em] text-text-3 uppercase">{tr('setup.title')}</p>
        <ol class="flex flex-col">
          {#each SETUP_STEPS as label, i (label)}
            {@const st = stepState(i)}
            <li aria-current={st === 'active' ? 'step' : undefined} class="relative flex items-start gap-3 rounded-md px-2 py-2 {st === 'active' ? 'bg-active/70' : ''}">
              {#if i < SETUP_STEPS.length - 1}
                <span aria-hidden="true" class="absolute top-[36px] bottom-[-6px] left-[19px] w-0.5 rounded-full {st === 'done' ? 'bg-ok/50' : 'bg-line-2/60'}"></span>
              {/if}
              {#if st === 'done'}
                <span class="relative grid size-6 shrink-0 place-items-center rounded-full bg-ok-soft ring-1 ring-ok/30"><CircleCheck class="size-4 text-ok" aria-hidden="true" /></span>
              {:else}
                <span class="mono relative grid size-6 shrink-0 place-items-center rounded-full border text-[12px] {st === 'active' ? 'border-2 border-[var(--accent)] bg-bg font-semibold text-accent-text shadow-[0_0_0_4px_var(--accent-soft)]' : 'border-line-2 bg-sunken text-text-3'}">{i + 1}</span>
              {/if}
              <span class="pt-0.5 text-[13.5px] {st === 'active' ? 'font-semibold text-text' : st === 'done' ? 'text-text-2' : 'text-text-3'}"><span aria-hidden="true">{tr(label)}</span><span class="sr-only-x">{st === 'done' ? tr('setup.stepDone', { label: tr(label) }) : st === 'active' ? tr('setup.stepActive', { label: tr(label) }) : tr(label)}</span></span>
            </li>
          {/each}
        </ol>
      </div>
      <div class="relative flex flex-col gap-2">
        <span id="setup-lang-label" class="text-[12px] text-text-3">{tr('appearance.language')}</span>
        <Select.Root type="single" value={app.prefs.lang} onValueChange={(v: string) => app.setPref('lang', v)}>
          <Select.Trigger aria-labelledby="setup-lang-label" class="min-h-9 py-1.5 data-[size=default]:h-auto whitespace-normal text-left">{LANGUAGE_NAMES[app.prefs.lang as keyof typeof LANGUAGE_NAMES] ?? LANGUAGE_NAMES['en-US']}</Select.Trigger>
          <Select.Content>{#each Object.entries(LANGUAGE_NAMES) as [v, name] (v)}<Select.Item value={v} label={name} />{/each}</Select.Content>
        </Select.Root>
        <p class="mono px-2.5 text-[11.5px] text-text-3">{tr('setup.versionPlatform', { version: desktopUpdate.current, platform: app.linux ? 'Linux x64' : 'Windows x64' })}</p>
      </div>
    </nav>

    <main class="flex min-w-0 flex-1 flex-col">
      <div class="min-h-0 flex-1 overflow-auto">
        <div class="mx-auto flex max-w-[720px] flex-col gap-6 px-10 py-9">

          {#if s === 0}
            <div class="flex flex-col gap-3">
              <div class="flex items-center gap-3">
                <img src={symbol} alt="" class="size-12 rounded-lg" />
                <span class="text-[12px] font-semibold tracking-[0.06em] text-accent-text uppercase">{tr('setup.welcomeTitle')}</span>
              </div>
              <h1 class="text-[32px] leading-[1.15] font-semibold tracking-[-0.02em]">{tr('setup.headline')}<br />{tr('setup.headline2')}</h1>
              <p class="max-w-[560px] text-[14px] leading-6 text-text-2">{tr('setup.intro')}</p>
            </div>
            <ul class="grid grid-cols-[repeat(auto-fit,minmax(180px,1fr))] gap-3">
              {#each FEATURES as { icon: Icon, tone, title, body } (title)}
                <li class="flex flex-col gap-2 rounded-lg border border-line bg-raised p-4">
                  <Icon class="size-5 {tone}" aria-hidden="true" />
                  <span class="font-semibold">{title}</span>
                  <span class="text-[12.5px] leading-5 text-text-2">{body}</span>
                </li>
              {/each}
            </ul>
            {#if desktop && app.regular.available}
              <p class="flex flex-wrap items-center gap-2 rounded-md bg-sunken px-3 py-2.5 text-[12.5px] text-text-2">{tr('setup.betaNotice')}</p>
            {:else if desktop && app.linux}
              <p class="flex items-start gap-2 rounded-md bg-warn-soft px-3 py-2.5 text-[12.5px] text-text-2"><TriangleAlert class="mt-0.5 size-4 shrink-0 text-warn" aria-hidden="true" />{app.runtimeUnavailableText}</p>
            {:else}
              <p class="flex flex-wrap items-center gap-2 rounded-md bg-sunken px-3 py-2.5 text-[12.5px] text-text-2">{tr('setup.previewNotice')} <Pending issue="service" kind="off" /></p>
            {/if}

          {:else if s === 1}
            <div class="flex flex-col gap-1.5">
              <h1 class="text-[24px] leading-8 font-semibold tracking-[-0.015em]">{tr('setup.braveCheck')}</h1>
              <p class="text-text-2">{tr('setup.detectHelp')}</p>
            </div>
            {#if setup.detecting || setup.brave === null}
              <p class="flex items-center gap-2 text-text-2"><LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{tr('settings.lookingBrave')}</p>
            {:else if setup.release}
              <section aria-label="Brave Release" class="flex items-center gap-4 rounded-lg border border-ok/40 bg-ok-soft p-4">
                <CircleCheck class="size-6 shrink-0 text-ok" aria-hidden="true" />
                <div class="min-w-0 flex-1">
                  <p class="flex flex-wrap items-center gap-2 font-semibold">{tr('setup.releaseFound')} <span class="rounded-full bg-ok-soft px-2 text-[11px] leading-5 font-semibold text-ok">Brave {braveShort(setup.release.build ?? '')}</span></p>
                  <p class="mono truncate text-[12px] text-text-2" title={setup.release.path ?? ''}>{setup.release.build} · {setup.release.path ?? tr('setup.pathMissing')}</p>
                </div>
                <span class="text-[12px] text-text-2">{tr('setup.unchanged')}</span>
              </section>
            {:else}
              <section aria-label={tr('setup.braveMissing')} class="flex items-start gap-4 rounded-lg border border-warn/40 bg-warn-soft p-4">
                <TriangleAlert class="mt-0.5 size-5 shrink-0 text-warn" aria-hidden="true" />
                <div class="flex-1">
                  <p class="font-semibold">{tr('setup.releaseMissing')}</p>
                  <p class="text-[12.5px] text-text-2">{tr(app.linux ? 'setup.finishWithoutBraveLinux' : 'setup.finishWithoutBrave')}</p>
                </div>
              </section>
            {/if}
            {#if otherBrave.length}
              <ul aria-label={tr('setup.otherChannels')} class="overflow-hidden rounded-lg border border-line bg-raised">
                {#each otherBrave as b (b.channel)}
                  <li class="flex items-center gap-3 border-b border-line px-4 py-2.5 last:border-b-0"><span class="w-16 font-medium">{b.channel}</span><span class="mono flex-1 truncate text-[12px] text-text-3">{b.build ?? tr('setup.unknownVersion')}</span><span class="text-[12px] text-text-3">{tr('setup.offDefault')}</span></li>
                {/each}
              </ul>
            {/if}
            <div><Button variant="outline" size="sm" onclick={() => setup.detect()} disabled={setup.detecting}><RefreshCw aria-hidden="true" />{tr('setup.lookAgain')}</Button></div>

          {:else if s === 2}
            <div class="flex flex-col gap-1.5">
              <h1 class="text-[24px] leading-8 font-semibold tracking-[-0.015em]">{tr('setup.options')}</h1>
              <p class="text-text-2">{tr('setup.optionsHelp')}</p>
            </div>
            <fieldset class="flex flex-col gap-2">
              <legend class="mb-2 font-medium">{tr('appearance.theme')}</legend>
              <div class="flex w-fit gap-1 rounded-md border border-line-2 bg-sunken p-1">
                {#each THEMES as [v, l] (v)}
                  <label class="cursor-default rounded-sm px-4 py-1.5 text-[13px] {app.prefs.theme === v ? 'bg-active font-semibold text-text' : 'text-text-2 hover:text-text'}">
                    <input type="radio" name="setup-theme" value={v} checked={app.prefs.theme === v} onchange={() => app.setPref('theme', v)} class="sr-only-x" />{l}
                  </label>
                {/each}
              </div>
            </fieldset>
            <fieldset class="flex flex-col gap-1">
              <legend class="mb-2 flex items-center gap-2 font-medium">{tr('settings.updateMode')} {#if !desktop}<Pending issue="updates" kind="off" />{/if}</legend>
              {#each MODES as [v, l, hint] (v)}
                <label class="flex items-start gap-2.5 rounded-md p-2 {mode === v ? 'bg-hover' : ''}">
                  <input type="radio" name="setup-updmode" checked={mode === v} onchange={() => app.setPref('updMode', v)} class="mt-1 accent-[var(--accent)]" />
                  <span><span class="block">{l}</span>{#if hint}<span class="text-[12px] text-text-3">{hint}</span>{/if}</span>
                </label>
              {/each}
            </fieldset>
            <div class="flex flex-wrap items-center gap-4">
              <label for="setup-freq" class="flex-1 font-medium">{tr('settings.checkUpdates')}</label>
              <Select.Root type="single" value={app.prefs.freq} disabled={mode === 'disabled'} onValueChange={(v: string) => app.setPref('freq', v)}>
                <Select.Trigger id="setup-freq" class="min-h-9 py-1.5 data-[size=default]:h-auto w-64 max-w-full whitespace-normal text-left">{FREQ[app.prefs.freq as keyof typeof FREQ]}</Select.Trigger>
                <Select.Content>{#each Object.entries(FREQ) as [v, l] (v)}<Select.Item value={v} label={l} />{/each}</Select.Content>
              </Select.Root>
            </div>

          {:else if s === 3}
            <div class="flex items-end justify-between gap-4">
              <div class="flex min-w-0 flex-col gap-1.5">
                <h1 class="text-[24px] leading-8 font-semibold tracking-[-0.015em]">{setup.complete ? tr('setup.complete') : setup.failed ? tr('setup.stopped') : tr('setup.settingUp')}</h1>
                <p aria-live="polite" class="text-text-2">{setup.complete ? tr('setup.completeHelp') : setup.failed ? tr('setup.stoppedHelp') : tr('setup.currentTask', { task: setup.current ? tr(setup.current.label) : tr('setup.starting') })}</p>
              </div>
              <span class="text-[40px] leading-none font-semibold tabular-nums {setup.complete ? 'text-ok' : setup.failed ? 'text-err' : 'text-accent-text'}">{tr('setup.percent', { fraction: setup.progress / 100 })}</span>
            </div>
            <div class="flex flex-col gap-2">
              <div role="progressbar" aria-label={tr('setup.progress')} aria-valuemin={0} aria-valuemax={100} aria-valuenow={setup.progress} class="h-2.5 overflow-hidden rounded-full bg-active">
                <div class="h-full rounded-full transition-[width] duration-300 ease-out {setup.complete ? 'bg-ok' : setup.failed ? 'bg-err' : 'bg-[var(--accent)]'}" style:width="{setup.progress}%"></div>
              </div>
              <p class="mono flex justify-between text-[11.5px] text-text-3">
                <span>{tr('setup.stepCount', { count: setup.tasks.filter(t => t.state === 'done' || t.state === 'warn').length, total: setup.tasks.length })}</span>
                <span>{setup.complete ? tr('setup.doneIn', { seconds: setup.seconds }) : setup.running ? tr('setup.working') : ''}</span>
              </p>
            </div>
            <ul aria-label={tr('setup.runningSteps')} class="flex flex-col gap-0.5 rounded-lg border border-line bg-raised p-1.5">
              {#each setup.tasks as t (t.id)}
                <li class="flex flex-col gap-1 rounded-md px-2.5 py-2 {t.state === 'active' ? 'bg-hover' : t.state === 'failed' ? 'bg-err-soft/50' : ''}">
                  <div class="flex items-center gap-3">
                    <StepIcon state={t.state} />
                    <span class="flex-1 {t.state === 'active' ? 'font-semibold' : t.state === 'pending' ? 'text-text-3' : 'text-text-2'}">{tr(t.label)}</span>
                    {#if t.state !== 'failed'}
                      <span class="mono max-w-[55%] truncate text-[11.5px] {t.state === 'done' ? 'text-ok' : t.state === 'warn' ? 'text-warn' : t.state === 'active' ? 'text-accent-text' : 'text-text-3'}" title={formatCopy(t.detail)}>{formatCopy(t.detail)}</span>
                    {/if}
                  </div>
                  {#if t.state === 'failed'}
                    <p class="mono pl-7 text-[11.5px] leading-4 break-words text-err">{formatCopy(t.detail)}</p>
                  {/if}
                </li>
              {/each}
            </ul>
            <section aria-label={tr('setup.log')} class="overflow-hidden rounded-lg border border-line bg-sunken">
              <div class="flex h-9 items-center justify-between border-b border-line pr-1 pl-3.5">
                <span class="text-[12px] font-semibold text-text-2">{tr('setup.details')}</span>
                <Button size="xs" variant="ghost" aria-expanded={showLog} onclick={() => (showLog = !showLog)}>{showLog ? tr('common.hide') : tr('common.show')}<ChevronDown class="transition-transform {showLog ? 'rotate-180' : ''}" aria-hidden="true" /></Button>
              </div>
              {#if showLog}
                <ol class="mono flex max-h-32 flex-col gap-0.5 overflow-auto px-3.5 py-2 text-[11.5px] leading-[18px]">
                  {#each setup.log as l, i (i)}
                    <li class="flex gap-3"><span class="text-text-3">{new Intl.DateTimeFormat(getLocale(), { hour: '2-digit', minute: '2-digit', second: '2-digit' }).format(l.at)}</span><span class={l.tone === 'ok' ? 'text-text-2' : l.tone === 'warn' ? 'text-warn' : 'text-err'}>{tr('setup.logEntry', { label: tr(l.label), detail: formatCopy(l.detail) })}</span></li>
                  {:else}
                    <li class="text-text-3">{tr('setup.emptyLog')}</li>
                  {/each}
                </ol>
              {/if}
            </section>

          {:else}
            <div class="flex items-center gap-4">
              <span class="grid size-14 shrink-0 place-items-center rounded-full border border-ok/40 bg-ok-soft"><CircleCheck class="size-7 text-ok" aria-hidden="true" /></span>
              <div class="flex flex-col gap-1">
                <h1 class="text-[26px] leading-8 font-semibold tracking-[-0.015em]">{tr('setup.ready')}</h1>
                <p class="text-text-2">{tr('setup.readyHelp', { seconds: setup.seconds })}</p>
              </div>
            </div>
            <dl class="grid grid-cols-1 overflow-hidden rounded-lg border border-line bg-raised sm:grid-cols-2">
              {#each summary as [k, v], i (i)}
                {@const fullRow = summary.length % 2 === 1 && i === 0}
                {@const lastRow = fullRow ? summary.length === 1 : i >= summary.length - 2}
                {@const leftCol = !fullRow && (summary.length % 2 === 1 ? i % 2 === 1 : i % 2 === 0)}
                <div class="flex min-w-0 flex-col gap-0.5 px-4 py-3 {fullRow ? 'sm:col-span-2' : ''} {lastRow ? '' : 'border-b border-line'} {leftCol ? 'sm:border-r sm:border-line' : ''}">
                  <dt class="text-[12px] text-text-3">{k}</dt><dd class="truncate {i === 0 ? 'mono text-[12px]' : ''}" title={v}>{v}</dd>
                </div>
              {/each}
            </dl>
            <p class="flex items-start gap-2.5 rounded-lg border border-line bg-sunken p-3.5 text-[12.5px] leading-5 text-text-2"><Package class="mt-0.5 size-4 shrink-0 text-accent-text" aria-hidden="true" />{app.linux ? app.runtimeUnavailableText : tr('setup.noPreinstalled')}</p>
          {/if}
        </div>
      </div>

      <footer class="flex min-h-[68px] shrink-0 flex-wrap items-center justify-between gap-3 border-t border-line px-6 py-3">
        {#if s === 1 || s === 2}
          <Button variant="outline" onclick={() => setup.go(s - 1)}><ArrowLeft aria-hidden="true" />{tr('common.back')}</Button>
        {:else if s === 3 && setup.failed}
          <div class="flex flex-wrap items-center gap-3">
            <Button variant="outline" onclick={() => setup.go(2)}><ArrowLeft aria-hidden="true" />{tr('common.back')}</Button>
            <span class="text-[12.5px] text-text-3">{tr('setup.retryHelp')}</span>
          </div>
        {:else}<span></span>{/if}

        {#if s === 0 || s === 1}
          <Button onclick={() => setup.go(s + 1)} disabled={s === 1 && setup.detecting}>{tr('common.next')}<ArrowRight aria-hidden="true" /></Button>
        {:else if s === 2}
          <Button onclick={() => setup.run()}><Download aria-hidden="true" />{tr('setup.setUp')}</Button>
        {:else if s === 3}
          {#if setup.failed}
            <div class="flex gap-2">
              <Button variant="outline" onclick={() => (setup.open = false)}>{tr('window.close')}</Button>
              <Button onclick={() => setup.run()}><RefreshCw aria-hidden="true" />{tr('marketplace.retry')}</Button>
            </div>
          {:else}<Button onclick={() => setup.go(4)} disabled={!setup.complete}>{tr('common.next')}<ArrowRight aria-hidden="true" /></Button>{/if}
        {:else}
          <Button onclick={() => setup.finish()}>{tr('setup.open')}<ArrowRight aria-hidden="true" /></Button>
        {/if}
      </footer>
    </main>
  </div>
</div>

<style>
  .setup-rail-glow { background: radial-gradient(140% 50% at 0% 0%, var(--accent-soft), transparent 70%); }
</style>
