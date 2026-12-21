<script lang="ts">
  // Detail panel for a real developer preview, backed by bms-manager.
  import { tr } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import { api, bundleSettingCount, bytes, describeCapability, errText, type Bundle } from '$lib/api';
  import { knownIconFor } from '$lib/marketplace';
  import ModIcon from './ModIcon.svelte';
  import SettingsCard from './SettingsCard.svelte';
  import { Switch } from '$lib/components/ui/switch';
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';

  let { bundle: b }: { bundle: Bundle } = $props();
  const icon = $derived(knownIconFor(b.id));
  const nativeMode = $derived(app.regular.available && b.nativeTabPolicy === true);
  const nativeSelected = $derived(app.regular.id === b.id);
  const active = $derived(app.activePreviewId === b.id);
  const missingCapabilities = $derived(app.missingRuntimeCapabilities(b));
  const wanted = $derived(nativeMode ? app.desiredMod === b.id : active);
  const groupBorder = $derived(nativeSelected ? app.regular.sessionGroupBorder : app.regular.groupBorder);
  const nativeStatus = $derived(nativeSelected && app.regular.phase === 'running' ? tr('native.running')
    : nativeSelected && app.regular.phase === 'starting' ? tr('native.starting')
    : nativeSelected && app.regular.phase === 'stopping' ? tr('native.stopping') : tr('common.off'));
  let consent = $state(false);
  let confirmRemove = $state(false);
  let savingReport = $state(false);

  async function saveReport() {
    savingReport = true;
    try {
      if (await api.exportDiagnostics(b.id)) app.notify(tr('settings.reportSaved'));
    } catch (error) {
      app.notify(errText(error), true);
    } finally {
      savingReport = false;
    }
  }

  function toggle(on: boolean) {
    if (app.busy || on === wanted) return;
    if (nativeMode) app.stage(b, on);
    else if (on) consent = true;
    else app.run(() => api.disable(), tr('preview.offNotice'));
  }
  async function start() {
    consent = false;
    await app.run(() => api.enable(b.id, b.sha256), tr('preview.startNotice', { name: b.name }));
  }
  async function remove() {
    confirmRemove = false;
    await app.run(() => api.remove(b.id), tr('preview.removed', { name: b.name }));
  }
</script>

<div class="mx-auto flex max-w-[820px] flex-col gap-5 p-6">
  <header class="flex flex-wrap items-start gap-4">
    {#if icon}
      <ModIcon name={b.name} iconPath={icon.path} iconAlt={icon.alt} size={44} />
    {/if}
    <div class="min-w-0 flex-1">
      <div class="flex items-center gap-2"><h2 class="text-[20px] leading-7 font-semibold">{b.name}</h2><span class="rounded-xs bg-sunken px-1.5 text-[11px] text-text-2">{tr('common.local')}</span></div>
      <p class="mono text-[12px] text-text-3">{b.id} · {b.version} · {bytes(b.size)}</p>
      <p class="mt-0.5 text-[12.5px] font-medium {active ? 'text-ok' : 'text-text-3'}">{nativeSelected ? nativeStatus : active ? tr('preview.active') : tr('common.off')}</p>
      {#if nativeSelected && app.regular.phase === 'running' && app.regular.runtimeRevision}
        <p class="text-[12.5px] text-text-3">{tr('native.runtimeRevision', { revision: app.regular.runtimeRevision })}</p>
      {/if}
    </div>
    <label class="flex items-center gap-3 text-[13px]">
      <Switch bind:checked={() => wanted, toggle} disabled={nativeMode ? !app.canStage(b) : app.busy || (!active && (!!app.store?.safeMode || app.regularBlocked || !!app.pending))} aria-label={tr(nativeMode ? 'batch.toggle' : 'preview.toggleLabel', { name: b.name })} />
      {tr(nativeMode ? wanted !== active ? (wanted ? 'batch.enable' : 'batch.disable') : 'native.action' : 'preview.action')}
    </label>
    <Button variant="ghost" size="sm" disabled={app.busy || app.regularBlocked} onclick={() => (confirmRemove = true)}>{tr('mod.form.remove')}</Button>
  </header>
  {#if app.store?.safeMode}
    <p class="rounded-md border border-warn/40 bg-warn-soft px-3 py-2 text-[12.5px] text-text-2">{tr('preview.safeMode')}</p>
  {:else if nativeMode && app.pending?.after && app.pending.before.id && (active || wanted)}
    <p class="rounded-md bg-sunken px-3 py-2 text-[12.5px] text-text-2">{tr('batch.replacement', {
      next: app.preview(app.pending.after.id)?.name ?? app.pending.after.id,
      previous: app.preview(app.pending.before.id)?.name ?? app.pending.before.id
    })}</p>
  {:else if nativeMode && !active && app.desiredMod && app.desiredMod !== b.id}
    <p class="rounded-md bg-sunken px-3 py-2 text-[12.5px] text-text-2">{tr('batch.exclusive', { name: app.preview(app.desiredMod)?.name ?? app.desiredMod })}</p>
  {:else if app.activePreviewId && !active && !app.pending}
    <p class="rounded-md bg-sunken px-3 py-2 text-[12.5px] text-text-2">{tr(nativeMode && app.regular.phase === 'running' ? 'native.switchHint' : 'preview.exclusive')}</p>
  {/if}
  {#if nativeMode}
    {#if app.regular.compatibility !== 'compatible'}
      <p class="text-[12.5px] text-text-2" role="status">{app.runtimeCompatibilityText}</p>
    {:else if missingCapabilities.length > 0}
      <div class="text-[12.5px] text-text-2" role="status">
        <p>{tr('native.missingCapabilities')}</p>
        <ul class="list-disc pl-5">{#each missingCapabilities as capability (capability)}<li>{describeCapability(capability)}</li>{/each}</ul>
      </div>
    {:else}
      <p class="text-[12.5px] text-text-2" role="status">{tr('native.hint')}</p>
    {/if}
    {#if groupBorder === false && (nativeSelected || !missingCapabilities.length) && b.capabilities.includes('ui.tab-groups')}
      <p class="text-[12.5px] text-text-2">{tr('native.groupBorderUnavailable')}</p>
    {/if}
  {:else if b.nativeTabPolicy}
    <p class="text-[12.5px] text-text-2">{tr('native.runtimeUnavailable')}</p>
  {/if}

  <div class="grid gap-3 sm:grid-cols-2">
    <section class="rounded-lg border border-line bg-raised p-3.5">
      <h3 class="mb-2 text-[13px] font-semibold">{tr('preview.capabilities')}</h3>
      <ul class="flex flex-col gap-1 text-text-2">{#each b.capabilities as c (c)}<li>{describeCapability(c)} <span class="mono text-[11px] text-text-3">{c}</span></li>{/each}</ul>
    </section>
    <section class="rounded-lg border border-line bg-raised p-3.5">
      <h3 class="mb-2 text-[13px] font-semibold">{tr('common.package')}</h3>
      <p class="text-text-2">{tr('preview.unsigned')}</p>
      <p class="mono mt-1 text-[11px] break-all text-text-3">SHA-256 {b.sha256}</p>
    </section>
  </div>

  <SettingsCard id={b.id} count={bundleSettingCount(b)} />

  <section>
    <h3 class="mb-2 text-[15px] font-semibold">{tr('common.version')}</h3>
    <p class="rounded-lg border border-line bg-raised px-3.5 py-2.5 text-[12.5px] text-text-3"><span class="mono text-text">{b.version}</span> · {tr('preview.noHistory')}</p>
  </section>
  <div class="flex flex-wrap gap-2 border-t border-line pt-4">
    <Button variant="outline" size="sm" onclick={() => app.go({ name: 'studio' })}>{tr('preview.openStudio')}</Button>
    {#if nativeMode && app.regular.crashLogging}
      <Button variant="outline" size="sm" disabled={savingReport} onclick={saveReport}>
        {savingReport ? tr('settings.saving') : tr('settings.saveModReport')}
      </Button>
    {/if}
  </div>
</div>

<Dialog.Root open={consent} onOpenChange={(o: boolean) => (consent = o)}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>{tr('preview.confirmStart', { name: b.name })}</Dialog.Title>
      <Dialog.Description>{tr('preview.consent')}</Dialog.Description>
    </Dialog.Header>
    <div class="flex flex-col gap-2 text-[12.5px]">
      <p class="font-medium">{tr('preview.declares')}</p>
      <ul class="list-disc pl-5 text-text-2">{#each b.capabilities as c (c)}<li>{describeCapability(c)}</li>{/each}</ul>
      <p class="text-text-3">{tr('preview.approveBytes')}</p>
      <p class="mono rounded-sm bg-sunken p-2 text-[11px] break-all">{b.sha256}</p>
    </div>
    <Dialog.Footer>
      <Button variant="ghost" onclick={() => (consent = false)}>{tr('common.cancel')}</Button>
      <Button onclick={start}>{tr('preview.start')}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root open={confirmRemove} onOpenChange={(o: boolean) => (confirmRemove = o)}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>{tr('preview.confirmRemove', { name: b.name })}</Dialog.Title>
      <Dialog.Description>{tr('preview.removeDescription')}</Dialog.Description>
    </Dialog.Header>
    <Dialog.Footer>
      <Button variant="ghost" onclick={() => (confirmRemove = false)}>{tr('common.cancel')}</Button>
      <Button variant="destructive" onclick={remove}>{tr('mod.form.remove')}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
