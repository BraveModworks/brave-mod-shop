<script lang="ts">
  // Windows setup and uninstall window. Replaces the stock NSIS wizard.
  // Every page is laid out to fit the fixed 880 × 640 window, so nothing scrolls
  // except the setup log.
  import { untrack } from 'svelte';
  import { fly, slide } from 'svelte/transition';
  import { cubicOut } from 'svelte/easing';
  import { getLocale, LANGUAGE_NAMES, setLocale, tr, type Locale, type Message } from '$lib/i18n.svelte';
  import { Installer, type InstallerMode } from '$lib/installer.svelte';
  import StepIcon from '$lib/components/StepIcon.svelte';
  import CloseRunningDialog from '$lib/components/CloseRunningDialog.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Switch } from '$lib/components/ui/switch';
  import * as Select from '$lib/components/ui/select';
  import * as Tabs from '$lib/components/ui/tabs';
  import { ShieldCheck, UserRound, Undo2, ArrowRight, ArrowLeft, Check, FolderOpen, RefreshCw, Trash2, TriangleAlert, CircleX, Info as InfoIcon, LoaderCircle, Rocket, Globe, LayoutGrid, Monitor, PackageOpen } from '@lucide/svelte';
  import wordDark from '../../assets/wordmark-on-dark.png';
  import wordLight from '../../assets/wordmark-on-light.png';

  let { mode }: { mode: InstallerMode } = $props();
  const inst = new Installer(untrack(() => mode));

  // Follow the Windows display language and theme; setup has no saved preferences yet.
  const pickLocale = (tags: readonly string[]): Locale => {
    for (const tag of tags) {
      const t = tag.toLowerCase();
      if (t.startsWith('pt')) return 'pt-PT';
      if (t.startsWith('es')) return 'es';
      if (t.startsWith('de')) return 'de';
      if (t.startsWith('en')) return 'en-US';
    }
    return 'en-US';
  };
  let lang = $state<Locale>(pickLocale(navigator.languages));
  const light = window.matchMedia('(prefers-color-scheme: light)');
  let isLight = $state(light.matches);
  $effect(() => {
    const on = (e: MediaQueryListEvent) => (isLight = e.matches);
    light.addEventListener('change', on);
    return () => light.removeEventListener('change', on);
  });
  $effect(() => {
    void setLocale(lang).then((loaded) => (document.documentElement.lang = loaded)).catch(() => {});
    document.documentElement.classList.toggle('light', isLight);
  });
  const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const enter = { y: 10, duration: calm ? 0 : 220, easing: cubicOut };

  let loadError = $state('');
  inst.load().catch((e) => (loadError = String(e)));

  // The run page shows either the step list or the log, in the same space.
  let view = $state<'steps' | 'log'>('steps');
  let logBox = $state<HTMLOListElement | null>(null);
  $effect(() => {
    void inst.log.length;
    if (logBox) logBox.scrollTop = logBox.scrollHeight;
  });

  const s = $derived(inst.step);
  const v = $derived(inst.values);
  const t = (key: Message, extra: Record<string, string | number> = {}) => tr(key, { ...v, ...extra });
  const stepState = (i: number) => (i < s || (i === s && s === inst.steps.length - 1) ? 'done' : i === s ? 'active' : 'pending');
  const mb = $derived(Math.round(((inst.info?.bytes ?? 0) / 1048576) * 10) / 10);
  const time = (d: Date) => new Intl.DateTimeFormat(getLocale(), { hour: '2-digit', minute: '2-digit', second: '2-digit' }).format(d);
  const tone = $derived(inst.complete ? 'ok' : inst.failure ? 'err' : 'accent');
  const FEATURES = $derived<{ icon: typeof ShieldCheck; tone: string; title: string; body: string }[]>([
    { icon: UserRound, tone: 'bg-info-soft text-info', title: t('installer.featureUser'), body: t('installer.featureUserHelp') },
    { icon: ShieldCheck, tone: 'bg-ok-soft text-ok', title: tr('setup.intact'), body: tr('setup.intactHelp') },
    { icon: Undo2, tone: 'bg-accent-soft text-accent-text', title: t('installer.featureRemove'), body: t('installer.featureRemoveHelp') }
  ]);
  const heading = $derived.by(() => {
    if (inst.mode === 'install') return inst.complete ? t('installer.installComplete') : inst.failure ? t('installer.installStopped') : t(inst.updating ? 'installer.updatingTitle' : 'installer.installing');
    return inst.complete ? t('installer.removeComplete') : inst.failure ? t('installer.uninstallStopped') : t('installer.removing');
  });
  const subheading = $derived.by(() => {
    if (inst.failure?.task === 'check' && ['installer.running', 'installer.closeFailed', 'installer.closeCheckFailed', 'installer.fileBusy', 'installer.forceCloseRequired'].includes(inst.failure.key)) return t('installer.retryHelp');
    if (inst.failure) return inst.mode === 'install' ? t(inst.failure.rolledBack ? 'installer.rolledBack' : 'installer.rollbackFailed') : t('installer.uninstallStoppedHelp');
    if (inst.complete) return t(inst.mode === 'install' ? 'installer.installCompleteHelp' : 'installer.removeCompleteHelp');
    if (inst.closingAutomatically) return t('installer.waitingForClose');
    return tr('setup.currentTask', { task: inst.current ? t(inst.current.label) : tr('setup.starting') });
  });
</script>

{#snippet header(title: string, help: string)}
  <div class="flex flex-col gap-1.5">
    <h1 class="text-[26px] leading-8 font-semibold tracking-[-0.018em]">{title}</h1>
    <p class="text-[14px] leading-[21px] text-text-2">{help}</p>
  </div>
{/snippet}

{#snippet chip(Icon: typeof ShieldCheck, colors: string)}
  <span class="grid size-9 shrink-0 place-items-center rounded-[10px] {colors}"><Icon class="size-[18px]" aria-hidden="true" /></span>
{/snippet}

{#snippet success(title: string, help: string)}
  <div class="flex flex-col items-start gap-5">
    <span class="grid size-14 place-items-center rounded-2xl bg-ok-soft text-ok ring-1 ring-ok/30"><Check class="size-7" strokeWidth={2.5} aria-hidden="true" /></span>
    {@render header(title, help)}
  </div>
{/snippet}

{#snippet note(Icon: typeof ShieldCheck, colors: string, text: string)}
  <p class="flex items-start gap-2.5 text-[12.5px] leading-[19px] text-text-3"><Icon class="mt-px size-4 shrink-0 {colors}" aria-hidden="true" /><span>{text}</span></p>
{/snippet}

<div class="flex h-full overflow-hidden bg-bg text-text">
  <aside class="relative flex w-[248px] shrink-0 flex-col overflow-hidden border-r border-line bg-sunken select-none">
    <div aria-hidden="true" class="rail-glow pointer-events-none absolute inset-0"></div>

    <div data-tauri-drag-region class="relative flex h-[76px] shrink-0 items-end px-6">
      <img src={isLight ? wordLight : wordDark} alt={inst.info?.product ?? ''} class="pointer-events-none h-9 w-auto" />
    </div>

    <div data-tauri-drag-region class="relative flex-1 px-6 pt-10">
      <p class="mb-5 text-[11px] font-semibold tracking-[0.1em] text-text-3 uppercase">{inst.mode === 'install' ? t('installer.setupTitle') : t('installer.uninstallTitle')}</p>
      <ol aria-label={t('installer.steps')} class="flex flex-col">
        {#each inst.steps as label, i (label)}
          {@const st = stepState(i)}
          <li aria-current={st === 'active' ? 'step' : undefined} class="relative flex gap-3.5 pb-7 last:pb-0">
            {#if i < inst.steps.length - 1}
              <span aria-hidden="true" class="absolute top-[34px] bottom-[6px] left-[13px] w-0.5 rounded-full transition-colors duration-300 {st === 'done' ? 'bg-[var(--accent)]' : 'bg-line-2/60'}"></span>
            {/if}
            <span aria-hidden="true" class="grid size-7 shrink-0 place-items-center rounded-full text-[12px] font-semibold transition-all duration-300
              {st === 'done' ? 'bg-[var(--accent)] text-on-accent' : st === 'active' ? 'border-2 border-[var(--accent)] bg-bg text-accent-text shadow-[0_0_0_5px_var(--accent-soft)]' : 'border border-line-2 text-text-3'}">
              {#if st === 'done'}<Check class="size-4" strokeWidth={3} />{:else}{i + 1}{/if}
            </span>
            <span class="pt-[5px] text-[14px] leading-[18px] {st === 'active' ? 'font-semibold text-text' : st === 'done' ? 'text-text-2' : 'text-text-3'}">
              <span aria-hidden="true">{t(label)}</span><span class="sr-only-x">{st === 'done' ? tr('setup.stepDone', { label: t(label) }) : st === 'active' ? tr('setup.stepActive', { label: t(label) }) : t(label)}</span>
            </span>
          </li>
        {/each}
      </ol>
    </div>

    <div class="relative flex flex-col gap-1 px-4 pb-4">
      <Select.Root type="single" value={lang} onValueChange={(value: string) => (lang = value as Locale)}>
        <Select.Trigger aria-label={tr('appearance.language')} class="h-8 w-full border-transparent bg-transparent px-2 text-[12.5px] text-text-2 shadow-none hover:bg-hover hover:text-text dark:bg-transparent dark:hover:bg-hover">
          <span class="flex items-center gap-2"><Globe class="size-4 text-text-3" aria-hidden="true" />{LANGUAGE_NAMES[lang]}</span>
        </Select.Trigger>
        <Select.Content>{#each Object.entries(LANGUAGE_NAMES) as [code, name] (code)}<Select.Item value={code} label={name} />{/each}</Select.Content>
      </Select.Root>
      <p class="px-2 text-[11.5px] text-text-3">{t('installer.platform')}</p>
    </div>
  </aside>

  <main class="relative flex min-w-0 flex-1 flex-col">
    {#if s === 0 && inst.mode === 'install'}<div aria-hidden="true" class="hero-glow pointer-events-none absolute inset-0"></div>{/if}
    <div data-tauri-drag-region class="relative flex h-10 shrink-0 justify-end">
      <button aria-label={tr('window.minimize')} onclick={() => inst.minimize()} class="grid w-[46px] place-items-center text-text-3 transition-colors duration-[var(--dur-fast)] hover:bg-hover hover:text-text">
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M0 5.5h10" stroke="currentColor" /></svg>
      </button>
      <button aria-label={tr('window.close')} disabled={inst.running} onclick={() => inst.close()} class="grid w-[46px] place-items-center text-text-3 transition-colors duration-[var(--dur-fast)] hover:bg-[#C42B1C] hover:text-white disabled:pointer-events-none disabled:opacity-40">
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true"><path d="M.5.5l9 9M9.5.5l-9 9" stroke="currentColor" /></svg>
      </button>
    </div>

    <div class="relative min-h-0 flex-1 overflow-y-auto">
      {#key `${s}:${!!inst.info}:${!!loadError}`}
        <div in:fly={enter} class="flex min-h-full flex-col gap-6 px-12 pt-4 pb-2">

          {#if loadError}
            <div class="flex items-start gap-3 rounded-xl border border-err/40 bg-err-soft p-4">
              <CircleX class="mt-0.5 size-5 shrink-0 text-err" aria-hidden="true" />
              <div class="flex min-w-0 flex-col gap-1"><p class="font-semibold">{t('installer.unexpected')}</p><p class="mono text-[12px] break-words text-text-2">{loadError}</p></div>
            </div>

          {:else if !inst.info}
            <p class="flex flex-1 items-center justify-center gap-2 text-text-2"><LoaderCircle class="size-4 animate-spin" aria-hidden="true" />{tr('setup.starting')}</p>

          {:else if inst.mode === 'install' && s === 0}
            <div class="flex flex-col gap-3.5 pt-4">
              <span class="text-[11.5px] font-semibold tracking-[0.08em] text-accent-text uppercase">{t('installer.eyebrow')}</span>
              <h1 class="text-[36px] leading-[42px] font-semibold tracking-[-0.025em]">{tr('setup.headline')}<br /><span class="text-text-2">{tr('setup.headline2')}</span></h1>
              <p class="max-w-[500px] text-[14px] leading-[22px] text-text-2">{t('installer.intro')}</p>
            </div>
            {#if inst.info.existing}
              <p class="flex items-start gap-2.5 rounded-lg bg-info-soft px-3.5 py-2.5 text-[12.5px] leading-[19px]">
                <RefreshCw class="mt-px size-4 shrink-0 text-info" aria-hidden="true" />
                <span>{inst.info.existing.version === inst.info.version ? t('installer.repairNotice') : t('installer.updateNotice', { old: inst.info.existing.version ?? '?' })}</span>
              </p>
            {/if}
            <ul class="mt-2 flex flex-col gap-5">
              {#each FEATURES as { icon, tone: colors, title, body } (title)}
                <li class="flex items-start gap-3.5">
                  {@render chip(icon, colors)}
                  <span class="flex min-w-0 flex-col gap-0.5 pt-px"><span class="text-[13.5px] font-semibold">{title}</span><span class="text-[12.5px] leading-[18px] text-text-2">{body}</span></span>
                </li>
              {/each}
            </ul>
            <p class="mt-auto text-[11.5px] text-text-3">{t('installer.license')}</p>

          {:else if inst.mode === 'install' && s === 1}
            {@render header(t('installer.optionsTitle'), t('installer.optionsHelp'))}
            <div class="flex flex-col gap-2">
              <label for="installer-location" class="text-[13px] font-medium">{t('installer.location')}</label>
              <div class="flex h-11 items-center gap-2.5 rounded-lg border bg-sunken pr-1.5 pl-3 transition-colors focus-within:border-accent-text {inst.locationError ? 'border-err' : 'border-line-2'}">
                <FolderOpen class="size-4 shrink-0 text-text-3" aria-hidden="true" />
                <input id="installer-location" bind:value={inst.location} onblur={() => inst.validate()} spellcheck="false" aria-invalid={!!inst.locationError} aria-describedby="installer-location-help"
                  class="mono h-full min-w-0 flex-1 bg-transparent text-[12.5px] outline-none" />
                <Button size="sm" variant="secondary" onclick={() => inst.browse()}>{t('installer.change')}</Button>
              </div>
              <p id="installer-location-help" class="flex justify-between gap-4 text-[12px] {inst.locationError ? 'text-err' : 'text-text-3'}">
                <span>{inst.locationError ? t(inst.locationError) : t('installer.locationHelp')}</span>
                <span class="mono shrink-0 text-text-3">{t('installer.space', { mb })}</span>
              </p>
            </div>
            <div class="flex flex-col gap-2">
              <span id="installer-shortcuts" class="text-[13px] font-medium">{t('installer.shortcuts')}</span>
              <div role="group" aria-labelledby="installer-shortcuts" class="overflow-hidden rounded-xl border border-line bg-raised">
                <label class="flex items-center gap-3.5 border-b border-line px-4 py-3">
                  {@render chip(LayoutGrid, 'bg-hover text-text-2')}
                  <span class="flex min-w-0 flex-1 flex-col"><span class="font-medium">{t('installer.startMenuShortcut')}</span><span class="text-[12px] text-text-3">{t('installer.startMenuHelp')}</span></span>
                  <Switch checked disabled />
                </label>
                <label class="flex items-center gap-3.5 px-4 py-3 transition-colors hover:bg-hover/50">
                  {@render chip(Monitor, 'bg-hover text-text-2')}
                  <span class="flex-1 font-medium">{t('installer.desktopShortcut')}</span>
                  <Switch bind:checked={inst.desktop} />
                </label>
              </div>
            </div>
            <div class="mt-auto">{@render note(ShieldCheck, 'text-ok', t('installer.noAdmin'))}</div>

          {:else if inst.mode === 'uninstall' && s === 0}
            {@render header(t('installer.confirmTitle'), t('installer.confirmHelp'))}
            <dl class="grid grid-cols-[max-content_minmax(0,1fr)] items-baseline gap-x-8 gap-y-2.5 rounded-xl border border-line bg-raised px-4 py-3.5">
              <dt class="text-[12.5px] text-text-3">{t('installer.summaryLocation')}</dt><dd class="mono truncate text-[12px]" title={inst.location}>{inst.location}</dd>
              <dt class="text-[12.5px] text-text-3">{t('installer.summaryVersion')}</dt><dd>{inst.info.existing?.version ?? inst.info.version}</dd>
            </dl>
            <div class="overflow-hidden rounded-xl border transition-colors {inst.removeData ? 'border-warn/40 bg-warn-soft' : 'border-line bg-raised'}">
              <label class="flex items-center gap-3.5 px-4 py-3">
                {@render chip(PackageOpen, inst.removeData ? 'bg-warn-soft text-warn' : 'bg-hover text-text-2')}
                <span class="flex min-w-0 flex-1 flex-col"><span class="font-medium">{t('installer.removeData')}</span><span class="text-[12px] text-text-3">{t('installer.removeDataHelp')}</span></span>
                <Switch bind:checked={inst.removeData} />
              </label>
              {#if inst.removeData}
                <div transition:slide={{ duration: calm ? 0 : 180 }} class="flex flex-col gap-1.5 border-t border-warn/30 px-4 py-3">
                  <p class="flex items-center gap-2 text-[12.5px] text-warn"><TriangleAlert class="size-4 shrink-0" aria-hidden="true" />{t('installer.removeDataWarn')}</p>
                  <ul class="mono flex flex-col gap-0.5 pl-6 text-[11.5px] text-text-2">{#each inst.info.data as folder (folder)}<li class="truncate" title={folder}>{folder}</li>{/each}</ul>
                </div>
              {/if}
            </div>
            <div class="mt-auto">{@render note(ShieldCheck, 'text-ok', t('installer.braveUntouched'))}</div>

          {:else if s === inst.runStep}
            <div class="flex items-end justify-between gap-6">
              <div class="flex min-w-0 flex-col gap-1.5">
                <h1 class="text-[24px] leading-[30px] font-semibold tracking-[-0.015em]">{heading}</h1>
                <p aria-live="polite" class="line-clamp-2 text-[13.5px] leading-5 text-text-2">{subheading}</p>
              </div>
              <span class="text-[44px] leading-none font-semibold tracking-[-0.03em] tabular-nums {tone === 'ok' ? 'text-ok' : tone === 'err' ? 'text-err' : 'text-accent-text'}">{tr('setup.percent', { fraction: inst.progress / 100 })}</span>
            </div>
            <div class="flex flex-col gap-2">
              <div role="progressbar" aria-label={t('installer.progress')} aria-valuemin={0} aria-valuemax={100} aria-valuenow={inst.progress} class="h-2 overflow-hidden rounded-full bg-active">
                <div class="relative h-full overflow-hidden rounded-full transition-[width] duration-300 ease-out {tone === 'ok' ? 'bg-ok' : tone === 'err' ? 'bg-err' : 'bg-[var(--accent)]'}" style:width="{Math.max(inst.progress, 2)}%">
                  {#if inst.running}<span aria-hidden="true" class="sheen absolute inset-0"></span>{/if}
                </div>
              </div>
              <p class="mono flex justify-between text-[11.5px] text-text-3">
                <span>{tr('setup.stepCount', { count: inst.tasks.filter((task) => task.state === 'done').length, total: inst.tasks.length })}</span>
                <span>{inst.complete ? tr('setup.doneIn', { seconds: inst.seconds }) : inst.running ? tr('setup.working') : ''}</span>
              </p>
            </div>

            <Tabs.Root bind:value={view} class="flex min-h-0 flex-1 flex-col gap-0 overflow-hidden rounded-xl border border-line bg-raised">
              <div class="flex h-11 shrink-0 items-center border-b border-line px-2">
                <Tabs.List class="h-8">
                  <Tabs.Trigger value="steps" class="px-3 text-[12.5px]">{t('installer.viewSteps')}</Tabs.Trigger>
                  <Tabs.Trigger value="log" class="px-3 text-[12.5px]">{tr('setup.details')}{#if inst.log.length}<span class="mono ml-1 text-[11px] text-text-3">{inst.log.length}</span>{/if}</Tabs.Trigger>
                </Tabs.List>
              </div>
              <Tabs.Content value="steps" class="min-h-0 flex-1">
                <ul aria-label={t('installer.steps')} class="flex flex-col gap-0.5 p-1.5">
                  {#each inst.tasks as task (task.id)}
                    <li class="flex h-[34px] items-center gap-3 rounded-lg px-2.5 transition-colors {task.state === 'active' ? 'bg-hover' : ''}">
                      <StepIcon state={task.state} />
                      <span class="min-w-0 flex-1 truncate {task.state === 'active' ? 'font-semibold' : task.state === 'pending' ? 'text-text-3' : 'text-text-2'}">{t(task.label)}</span>
                      {#if task.state === 'active' && task.fraction > 0 && task.fraction < 1}
                        <span class="mono text-[11.5px] text-accent-text">{tr('setup.percent', { fraction: task.fraction })}</span>
                      {:else if task.state === 'failed'}
                        <span class="mono text-[11.5px] text-err">{tr('task.failed')}</span>
                      {:else if task.detail}
                        {@const detail = t(task.detail, task.values)}
                        <span class="mono max-w-[55%] truncate text-[11.5px] text-ok" title={detail}>{detail}</span>
                      {/if}
                    </li>
                  {/each}
                </ul>
              </Tabs.Content>
              <Tabs.Content value="log" class="flex min-h-0 flex-1 flex-col">
                <ol bind:this={logBox} aria-label={tr('setup.log')} class="log-scroll mono flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto bg-sunken/60 px-4 py-3 text-[11.5px] leading-[18px]">
                  {#each inst.log as line, i (i)}
                    <li class="flex gap-3"><span class="shrink-0 text-text-3">{time(line.at)}</span><span class={line.tone === 'ok' ? 'text-text-2' : 'text-err'}>{tr('setup.logEntry', { label: t(line.label), detail: t(line.detail, line.values) })}{#if line.error}<span class="text-text-3"> · {line.error}</span>{/if}</span></li>
                  {:else}
                    <li class="text-text-3">{tr('setup.emptyLog')}</li>
                  {/each}
                </ol>
              </Tabs.Content>
            </Tabs.Root>

            {#if inst.failure}
              {@const rolled = inst.mode === 'install' && inst.failure.rolledBack}
              <p class="-mt-2 flex shrink-0 items-start gap-2.5 rounded-lg px-3.5 py-2.5 text-[12.5px] leading-[19px] {rolled ? 'bg-ok-soft' : inst.mode === 'install' ? 'bg-warn-soft' : 'bg-err-soft'}">
                {#if rolled}<Undo2 class="mt-px size-4 shrink-0 text-ok" aria-hidden="true" />{:else if inst.mode === 'install'}<TriangleAlert class="mt-px size-4 shrink-0 text-warn" aria-hidden="true" />{:else}<CircleX class="mt-px size-4 shrink-0 text-err" aria-hidden="true" />{/if}
                <span>{t(inst.failure.key)}</span>
              </p>
            {/if}

          {:else if inst.mode === 'install'}
            {@render success(t('installer.doneTitle'), t('installer.doneHelp', { seconds: inst.seconds }))}
            <dl class="grid grid-cols-[max-content_minmax(0,1fr)] items-baseline gap-x-8 gap-y-2.5 rounded-xl border border-line bg-raised px-4 py-3.5">
              <dt class="text-[12.5px] text-text-3">{t('installer.summaryLocation')}</dt><dd class="mono truncate text-[12px]" title={inst.location}>{inst.location}</dd>
              <dt class="text-[12.5px] text-text-3">{t('installer.summaryVersion')}</dt><dd>{inst.info.version}</dd>
              <dt class="text-[12.5px] text-text-3">{t('installer.shortcuts')}</dt><dd>{inst.desktop ? t('installer.shortcutsBoth') : t('installer.shortcutsStart')}</dd>
            </dl>
            <label class="flex items-center gap-3.5 rounded-xl border border-line bg-raised px-4 py-3 transition-colors hover:bg-hover/50">
              {@render chip(Rocket, 'bg-accent-soft text-accent-text')}
              <span class="flex min-w-0 flex-1 flex-col"><span class="font-medium">{t('installer.launch')}</span><span class="text-[12px] text-text-3">{t('installer.firstRun')}</span></span>
              <Switch bind:checked={inst.launch} />
            </label>

          {:else}
            {@render success(t('installer.removedTitle'), t('installer.removedHelp', { seconds: inst.seconds }))}
            <div class="flex flex-col gap-3 rounded-xl border border-line bg-raised px-4 py-3.5">
              {#if inst.kept > 0}{@render note(InfoIcon, 'text-info', t('installer.keptFiles', { count: inst.kept }))}{/if}
              {@render note(inst.removeData ? Trash2 : ShieldCheck, inst.removeData ? 'text-text-3' : 'text-ok', t(inst.removeData ? 'installer.dataGone' : 'installer.dataKept'))}
            </div>
          {/if}
        </div>
      {/key}
    </div>

    <footer class="relative flex h-[76px] shrink-0 items-center justify-between gap-3 px-12">
      {#if inst.mode === 'install' && s === 1}
        <Button variant="ghost" size="lg" class="-ml-3" onclick={() => inst.go(0)}><ArrowLeft aria-hidden="true" />{tr('common.back')}</Button>
      {:else if s === inst.runStep && inst.failure}
        <span class="text-[12px] text-text-3">{t('installer.retryHelp')}</span>
      {:else if s < inst.runStep}
        <Button variant="ghost" size="lg" class="-ml-3" onclick={() => inst.close()}>{tr('common.cancel')}</Button>
      {:else}<span></span>{/if}

      {#if !inst.info}
        <Button variant="outline" size="lg" onclick={() => inst.close()}>{t('installer.close')}</Button>
      {:else if inst.mode === 'install' && s === 0}
        <Button size="lg" class="min-w-28 px-4" onclick={() => inst.next()}>{tr('common.next')}<ArrowRight aria-hidden="true" /></Button>
      {:else if inst.mode === 'install' && s === 1}
        <Button size="lg" class="min-w-28 px-4" onclick={() => inst.next()} disabled={!inst.location.trim()}>{inst.updating ? t('installer.update') : t('installer.install')}<ArrowRight aria-hidden="true" /></Button>
      {:else if inst.mode === 'uninstall' && s === 0}
        <Button variant="destructive" size="lg" class="min-w-28 px-4" onclick={() => inst.next()}><Trash2 aria-hidden="true" />{t('installer.uninstall')}</Button>
      {:else if s === inst.runStep}
        {#if inst.failure}
          <div class="flex gap-2"><Button variant="ghost" size="lg" onclick={() => inst.close()}>{t('installer.close')}</Button><Button size="lg" class="px-4" onclick={() => inst.run()}><RefreshCw aria-hidden="true" />{tr('marketplace.retry')}</Button></div>
        {:else}<Button size="lg" class="min-w-28 px-4" onclick={() => inst.go(inst.runStep + 1)} disabled={!inst.complete}>{tr('common.next')}<ArrowRight aria-hidden="true" /></Button>{/if}
      {:else if inst.mode === 'install'}
        <Button size="lg" class="min-w-28 px-4" onclick={() => inst.finish()}>{#if inst.launch}<Rocket aria-hidden="true" />{/if}{inst.launch ? t('installer.openNow') : t('installer.finish')}</Button>
      {:else}
        <Button size="lg" class="min-w-28 px-4" onclick={() => inst.close()}>{t('installer.close')}</Button>
      {/if}
    </footer>
  </main>
</div>

<CloseRunningDialog installer={inst} />

<style>
  .rail-glow { background: radial-gradient(140% 55% at 0% 0%, var(--accent-soft), transparent 70%); }
  .hero-glow { background: radial-gradient(70% 55% at 100% 0%, var(--accent-soft), transparent 70%); opacity: 0.7; }
  .sheen {
    background: linear-gradient(90deg, transparent, rgb(255 255 255 / 0.35), transparent) no-repeat;
    background-size: 120px 100%;
    animation: sheen 1.3s linear infinite;
  }
  @keyframes sheen { from { background-position: -120px 0; } to { background-position: calc(100% + 120px) 0; } }
  @media (prefers-reduced-motion: reduce) { .sheen { animation: none; } }
  /* The log is the one place that scrolls: a thin thumb that shows on hover, no arrows. */
  .log-scroll::-webkit-scrollbar { width: 10px; }
  .log-scroll::-webkit-scrollbar-track, .log-scroll::-webkit-scrollbar-corner { background: transparent; }
  .log-scroll::-webkit-scrollbar-button { display: none; }
  .log-scroll::-webkit-scrollbar-thumb { border: 3px solid transparent; border-radius: 999px; background: transparent padding-box; }
  .log-scroll:hover::-webkit-scrollbar-thumb { background-color: var(--line-2); }
</style>
