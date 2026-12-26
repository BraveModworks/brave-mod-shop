<script lang="ts">
  import { app } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { api, bundleSettingCount, errText, inTauri, describeCapability, type Bundle, type ProjectInfo, type ProjectKind } from '$lib/api';
  import * as Dialog from '$lib/components/ui/dialog';
  import { localizedTemplates } from '$lib/studio-templates';
  import ProjectEditor from '$lib/components/ProjectEditor.svelte';
  import GroupedSchemaCheck from '$lib/components/GroupedSchemaCheck.svelte';
  import ModThumb from '$lib/components/ModThumb.svelte';
  import Banner from '$lib/components/Banner.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Select from '$lib/components/ui/select';
  import { CircleCheck, CircleX, FileSearch, FolderInput, Plus, Package } from '@lucide/svelte';

  const templates = $derived(localizedTemplates());
  let result = $state<{ ok: true; bundle: Bundle } | { ok: false; error: string } | null>(null);
  let checking = $state(false);
  let exporting = $state(false);
  async function check() {
    checking = true;
    try { const b = await api.inspectBundle(); if (b) result = { ok: true, bundle: b }; } catch (e) { result = { ok: false, error: errText(e) }; }
    checking = false;
  }

  let projects = $state<ProjectInfo[]>([]);
  let realSel = $state<number | null>(null);
  let newOpen = $state(false);
  let nKind = $state<ProjectKind>('tab-strip');
  let nRepo = $state('');
  let nCreating = $state(false);
  let nName = $state('My Mod');
  let nLicense = $state('MIT');
  let nErr = $state('');
  const real = $derived(realSel === null ? null : (projects.find((p) => p.index === realSel) ?? null));
  async function loadProjects() {
    if (!inTauri()) return;
    try {
      projects = await api.projects();
      realSel ??= projects[0]?.index ?? null;
    } catch (e) { app.notify(errText(e), true); }
  }
  void loadProjects();
  function startNew(kind: ProjectKind = 'tab-strip') { nKind = kind; nErr = ''; newOpen = true; }
  async function create() {
    if (!inTauri() || nCreating) return;
    nCreating = true;
    nErr = '';
    try {
      const p = await api.createProject(nKind, nRepo.trim(), nName.trim(), nLicense.trim());
      if (p) { newOpen = false; await loadProjects(); realSel = p.index; app.notify(tr('studio.created', { name: p.name ?? p.id ?? '', path: p.path })); }
    } catch (e) {
      const error = errText(e);
      if (error === 'studio.repositoryInvalid' || error === 'studio.repositoryHttpUnavailable' || error === 'studio.repositoryNotPublic' || error === 'studio.repositoryRequestLimited' || error === 'studio.repositoryLookupFailed') nErr = tr(error);
      else nErr = error;
    } finally { nCreating = false; }
  }
  async function importFolder() {
    if (!inTauri()) { app.notify(tr('studio.desktopOnly'), true); return; }
    try { const p = await api.importProject(); if (p) { await loadProjects(); realSel = p.index; } } catch (e) { app.notify(errText(e), true); }
  }
  async function previewReal(p: ProjectInfo) {
    const s = await app.run(() => api.previewProject(p.index), tr('studio.previewImported'));
    if (s && p.id) app.go({ name: 'installed', id: p.id });
  }

  async function exportBundle(p: ProjectInfo) {
    exporting = true;
    try {
      if (await api.exportProject(p.index)) app.notify(tr('studio.exported'));
    } catch (e) {
      app.notify(errText(e), true);
    } finally {
      exporting = false;
    }
  }
</script>

<div class="mx-auto flex max-w-[1180px] flex-col gap-5 p-6">
  <header class="flex flex-wrap items-start gap-3">
    <div class="min-w-0 flex-1">
      <h1 class="text-[20px] leading-7 font-semibold tracking-[-0.015em]">{tr('nav.studio')}</h1>
      <p class="text-text-2">{tr('studio.intro')}</p>
    </div>
    <Button variant="outline" onclick={importFolder} disabled={!inTauri()}><FolderInput aria-hidden="true" />{tr('studio.importFolder')}</Button>
    <Button onclick={() => startNew()} disabled={!inTauri()}><Plus aria-hidden="true" />{tr('studio.newMod')}</Button>
  </header>

  <section aria-labelledby="check-h" class="flex flex-col gap-3 rounded-lg border border-line bg-raised p-4">
    <h2 id="check-h" class="text-[15px] font-semibold">{tr('studio.checkBundle')}</h2>
    <p class="text-text-2">{tr('studio.checkHelp')}</p>
    <pre class="mono select-all overflow-x-auto rounded-md border border-line bg-sunken p-3 text-[12px]">cargo run --locked --manifest-path sdk/Cargo.toml -- pack sdk/examples/compact-layout compact-layout.bmsdev</pre>
    <div class="flex flex-wrap gap-2">
      <Button onclick={check} disabled={checking}><FileSearch aria-hidden="true" />{tr('studio.chooseBundle')}</Button>
      <Button variant="outline" onclick={() => app.go({ name: 'installed' })}>{tr('studio.importInstalled')}</Button>
    </div>
    {#if result?.ok}
      {@const b = result.bundle}
      <div role="status" class="flex flex-col gap-1 rounded-md border border-ok/40 bg-ok-soft p-3">
        <p class="flex items-center gap-1.5 font-medium text-ok"><CircleCheck class="size-4" aria-hidden="true" />{tr('studio.validBundle', { name: b.name, version: b.version })}</p>
        <p class="mono text-[11.5px] text-text-3">{b.id} · SHA-256 {b.sha256}</p>
        <p class="text-text-2">{tr('studio.declares', { capabilities: b.capabilities.map(describeCapability).join(', '), settings: bundleSettingCount(b) ? tr('mod.settingsCount', { count: bundleSettingCount(b) }) : tr('mod.noSettings') })}</p>
        <p class="text-[12px] text-text-3">{tr('studio.notApproved')}</p>
      </div>
    {:else if result}
      <div role="alert" class="rounded-md border border-err/40 bg-err-soft p-3">
        <p class="flex items-center gap-1.5 font-medium text-err"><CircleX class="size-4" aria-hidden="true" />{tr('studio.rejectedBundle')}</p>
        <p class="text-text-2">{result.error}</p>
      </div>
    {/if}
  </section>

  <Banner issue="studio" title={tr('studio.previewTitle')}>{tr('studio.previewHelp')}</Banner>

  <section aria-labelledby="tpl-h">
    <h2 id="tpl-h" class="mb-2 text-[13px] font-semibold">{tr('studio.templates')}</h2>
    <ul class="grid gap-2 sm:grid-cols-3 xl:grid-cols-6">
      {#each templates as t (t.kind)}
        <li class="h-full"><button onclick={() => startNew(t.kind)} disabled={!inTauri()} class="flex h-full w-full flex-col gap-1.5 rounded-md border border-line bg-raised p-2.5 text-left transition-colors duration-[var(--dur-fast)] hover:border-line-2 hover:bg-hover disabled:cursor-not-allowed disabled:opacity-55 disabled:hover:border-line disabled:hover:bg-raised">
          <ModThumb region="tabs" tint="#2F343C" height={52} rect={t.rect} label={tr('studio.templateLabel', { name: t.name })} />
          <span class="font-medium">{t.name}</span><span class="text-[12px] text-text-3">{t.hint}</span>
        </button></li>
      {/each}
    </ul>
  </section>

  <div class="grid gap-5 lg:grid-cols-[220px_minmax(0,1fr)]">
    <nav aria-label={tr('studio.localProjects')}>
      <p class="mb-1 text-[11.5px] font-medium text-text-3">{tr('studio.yourProjects')}</p>
      <ul class="mb-3 flex flex-col gap-0.5">
        {#each projects as p (p.index)}
          <li><button onclick={() => (realSel = p.index)} aria-current={realSel === p.index ? 'true' : undefined} class="flex w-full flex-col rounded-md p-2 text-left {realSel === p.index ? 'bg-active' : 'hover:bg-hover'}">
            <span class="mono truncate text-[12.5px]">{p.name ?? p.path.split(/[\\/]/).at(-1)}</span>
            <span class="text-[12px] {p.error ? 'text-err' : 'text-ok'}">{p.error ? tr('studio.manifestError') : tr('studio.valid')}</span>
          </button></li>
        {:else}
          <li class="px-2 text-[12px] text-text-3">{tr('studio.empty')}</li>
        {/each}
      </ul>
    </nav>

    {#if real}
      <section aria-labelledby="real-h" class="flex min-w-0 flex-col gap-3 rounded-lg border border-line bg-raised p-4">
        <div>
          <h2 id="real-h" class="font-semibold">{real.name ?? tr('studio.unreadable')}</h2>
          <p class="mono text-[12px] text-text-3">{real.id ?? ''} {real.version ?? ''}</p>
          <p class="mono truncate text-[11.5px] text-text-3" title={real.path}>{real.path}</p>
        </div>
        {#if real.error}
          <p role="alert" class="flex gap-1.5 rounded-md bg-err-soft p-2.5 text-[12.5px]"><CircleX class="mt-0.5 size-4 shrink-0 text-err" aria-hidden="true" />{tr('studio.rejectedProject', { error: real.error })}</p>
        {:else}
          <p role="status" class="flex gap-1.5 rounded-md bg-ok-soft p-2.5 text-[12.5px]"><CircleCheck class="mt-0.5 size-4 shrink-0 text-ok" aria-hidden="true" />{tr('studio.validProject', { capabilities: real.capabilities.map(describeCapability).join(', ') })}</p>
        {/if}
        <p class="text-[12.5px] text-text-2">{tr('studio.previewPack')}</p>
        <div class="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onclick={loadProjects}>{tr('studio.checkAgain')}</Button>
          <Button size="sm" variant="outline" disabled={!!real.error || exporting} onclick={() => exportBundle(real!)}>
            <Package aria-hidden="true" />{tr('studio.export')}
          </Button>
          <Button size="sm" disabled={!!real.error || app.busy} onclick={() => previewReal(real!)}>{tr('studio.previewInstalled')}</Button>
        </div>
        {#key real.index}
          <ProjectEditor project={real} onSaved={loadProjects} />
        {/key}
      </section>
    {:else}
      <p class="flex items-center rounded-lg border border-dashed border-line-2 bg-sunken/50 p-6 text-text-2">{tr('studio.selectProject')}</p>
    {/if}
  </div>
  <GroupedSchemaCheck />
</div>

<Dialog.Root open={newOpen} onOpenChange={(o: boolean) => { if (!nCreating) newOpen = o; }}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>{tr('studio.newMod')}</Dialog.Title>
      <Dialog.Description>{tr('studio.createHelp')}</Dialog.Description>
    </Dialog.Header>
    <div class="flex flex-col gap-3">
      <div class="flex flex-col gap-1"><span id="nk-l" class="text-[12.5px] font-medium">{tr('studio.template')}</span>
        <Select.Root type="single" bind:value={nKind}>
          <Select.Trigger class="min-h-9 py-1.5 data-[size=default]:h-auto whitespace-normal text-left" aria-labelledby="nk-l">{templates.find((t) => t.kind === nKind)?.name}</Select.Trigger>
          <Select.Content>{#each templates as t (t.kind)}<Select.Item value={t.kind} label={t.name} />{/each}</Select.Content>
        </Select.Root></div>
      <label class="flex flex-col gap-1"><span class="text-[12.5px] font-medium">{tr('studio.repository')}</span><input bind:value={nRepo} type="url" placeholder="https://github.com/owner/my-mod" maxlength="164" disabled={nCreating} class="mono h-8 rounded-sm border border-line-2 bg-bg px-2 text-[12px] outline-none focus:border-accent-text" />
        <span class="text-[11.5px] text-text-3">{tr('studio.repositoryHint')}</span></label>
      <label class="flex flex-col gap-1"><span class="text-[12.5px] font-medium">{tr('studio.displayName')}</span><input bind:value={nName} maxlength="96" class="h-8 rounded-sm border border-line-2 bg-bg px-2 outline-none focus:border-accent-text" /></label>
      <label class="flex flex-col gap-1"><span class="text-[12.5px] font-medium">{tr('marketplace.license')}</span><input bind:value={nLicense} class="mono h-8 rounded-sm border border-line-2 bg-bg px-2 text-[12px] outline-none focus:border-accent-text" />
        <span class="text-[11.5px] text-text-3">{tr('studio.licenseHelp')}</span></label>
      {#if nErr}<p role="alert" class="text-[12.5px] text-err">{nErr}</p>{/if}
    </div>
    <Dialog.Footer>
      <Button variant="ghost" disabled={nCreating} onclick={() => (newOpen = false)}>{tr('common.cancel')}</Button>
      <Button onclick={create} disabled={nCreating || !nRepo.trim()}>{tr(nCreating ? 'studio.repositoryCreating' : 'studio.repositoryCreate')}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>