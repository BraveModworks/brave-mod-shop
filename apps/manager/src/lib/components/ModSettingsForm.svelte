<script lang="ts">
  import { api, bundleSettingCount, errText, type Bundle, type ConfiguredSettings, type PreviewSettingEdit, type Status } from '$lib/api';
  import { getLocale, tr } from '$lib/i18n.svelte';
  import { recoveryCopy } from '$lib/braveChanges';
  import { app } from '$lib/app.svelte';
  import { fromGrouped, fromSdk, same, type FieldDef } from '$lib/fields';
  import SchemaForm from './SchemaForm.svelte';
  import { Button } from '$lib/components/ui/button';
  import { RotateCcw } from '@lucide/svelte';

  let { bundle }: { bundle: Bundle } = $props();
  let loaded = $state<{ digest: string; snapshot: ConfiguredSettings } | null>(null);
  let error = $state('');
  const snapshot = $derived(loaded?.digest === bundle.sha256 ? loaded.snapshot : null);
  const groups = $derived(snapshot?.kind === 'grouped' ?
    fromGrouped(snapshot.schema, getLocale(), snapshot.fonts ?? []) : [{ label: '', fields: bundle.settings.map(fromSdk) }]);
  const values = $derived(snapshot?.kind === 'grouped' ? snapshot.overrides : snapshot?.values ?? {});
  const blocked = $derived(app.busy || app.regularBlocked || !snapshot || snapshot.revision !== app.store?.revision);
  const anyChanged = $derived(groups.some((group) => group.fields.some((f) => f.key in values && !same(values[f.key], f.default))));
  const resourceFields = $derived(groups.flatMap((group) => group.fields).filter((f) => f.source === 'fonts' || f.code === 'css'));
  const missingFont = $derived.by(() => {
    const current = snapshot;
    return current?.kind === 'grouped' && resourceFields.some((f) =>
      f.source === 'fonts' && f.key in current.overrides && !(current.fonts ?? []).includes(String(current.overrides[f.key])));
  });

  $effect(() => {
    const { id, sha256 } = bundle;
    const revision = app.store?.revision;
    let current = true;
    error = '';
    if (revision !== undefined && bundleSettingCount(bundle) > 0) {
      api.settings(id, sha256)
        .then((response) => { if (current) loaded = { digest: sha256, snapshot: response }; })
        .catch((reason) => { if (current) error = errText(reason); });
    }
    return () => { current = false; };
  });

  function unavailable(f: FieldDef): string | undefined {
    if (f.source === 'fonts' && (snapshot?.kind !== 'grouped' || !snapshot.fonts?.length)) return tr('modSettings.fontUnavailable');
    if (f.type === 'shortcut') return tr('mod.form.shortcutUnavailable');
  }

  async function performEdit(run: (revision: number) => Promise<Status | null>) {
    if (!snapshot || blocked) return tr('mod.form.wait');
    app.busy = true;
    try {
      const status = await run(snapshot.revision);
      if (status && (app.store?.revision ?? 0) <= status.revision) app.store = status;
      return null;
    } catch (reason) {
      return errText(reason);
    } finally {
      app.busy = false;
    }
  }

  function save(edit: PreviewSettingEdit) {
    return performEdit((revision) => api.setSetting(bundle.id, bundle.sha256, revision, edit));
  }

  async function chooseImage(field: FieldDef) {
    error = (await performEdit((revision) => api.selectImage(bundle.id, bundle.sha256, revision, field.key))) ?? '';
  }

  function change(f: FieldDef, value: unknown) {
    if (snapshot?.kind === 'grouped') {
      if (f.source === 'fonts' && typeof value === 'string') return save({ action: 'setFont', key: f.key, value });
      return save({ action: 'setGrouped', key: f.key, value });
    }
    if (typeof value !== 'boolean' && (typeof value !== 'number' || !Number.isInteger(value))) {
      return Promise.resolve(tr('mod.form.wholeNumber'));
    }
    return save({ action: 'setScalar', key: f.key, value });
  }

  function reset(f: FieldDef) {
    return snapshot?.kind === 'grouped' ? save({ action: 'resetGrouped', key: f.key }) : change(f, f.default);
  }

  async function resetAll() {
    error = (await save({ action: 'resetAll' })) ?? '';
  }
</script>

{#if !bundleSettingCount(bundle)}
  <p class="text-text-3">{tr('mod.form.noDeclared')}</p>
{:else}
  {#if error}<p role="alert" class="mb-2 text-err">{error}</p>{/if}
  {#if snapshot}
    {#if app.regularBlocked}
      <p role="status" class="mb-3 rounded-md border border-warn/40 bg-warn-soft px-3 py-2 text-[12.5px] text-text-2">{tr(app.regular.phase === 'recovery' ? recoveryCopy(app.regular).text : 'native.busy')}</p>
    {/if}
    <p class="mb-3 text-[12.5px] text-text-2">{tr('mod.form.saved')}</p>
    {#if resourceFields.length}<p class="mb-3 text-[12.5px] text-text-2">{tr('modSettings.resourcePreviewOnly')}</p>{/if}
    {#if missingFont}<p role="status" class="mb-3 text-[12.5px] text-text-2">{tr('modSettings.fontMissing')}</p>{/if}
    <SchemaForm {groups} {values} disabled={blocked} idPrefix="p-{bundle.id}"
      onchange={change} onreset={reset} onimage={snapshot.kind === 'grouped' ? chooseImage : undefined}
      unavailable={snapshot.kind === 'grouped' ? unavailable : undefined} />
    <div class="mt-3">
      <Button variant="outline" size="sm" disabled={blocked || !anyChanged} onclick={resetAll}><RotateCcw aria-hidden="true" />{tr('mod.form.resetAll')}</Button>
    </div>
  {:else if !error}
    <p class="text-text-3" role="status">{tr('mod.form.loading')}</p>
  {/if}
{/if}
