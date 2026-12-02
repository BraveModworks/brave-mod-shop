<script lang="ts">
  // The settings page of one installed mod or developer preview, opened from Installed.
  import { tr } from '$lib/i18n.svelte';
  import { app } from '$lib/app.svelte';
  import { bundleSettingCount } from '$lib/api';
  import { SAMPLE_INSTALLED } from '$lib/sample';
  import { countFields, same } from '$lib/fields';
  import ModSettingsForm from '$lib/components/ModSettingsForm.svelte';
  import SampleSettings from '$lib/components/SampleSettings.svelte';
  import Pending from '$lib/components/Pending.svelte';
  import { Button } from '$lib/components/ui/button';
  import { ArrowLeft, RotateCcw } from '@lucide/svelte';

  let { id }: { id: string } = $props();
  const preview = $derived(app.preview(id));
  const def = $derived(SAMPLE_INSTALLED.find((s) => s.id === id));
  const st = $derived(app.sample[id]);
  const name = $derived(preview?.name ?? app.mod(id)?.name ?? id);
  const changed = $derived(!!def && !!st && (st.matchTheme.length > 0 || def.groups.some((g) => g.fields.some((f) => f.key in st.values && !same(st.values[f.key], f.default)))));
  const reset = () => { app.sample[id].values = {}; app.sample[id].matchTheme = []; app.notify(tr('mod.form.resetNotice', { name })); };
</script>

<div class="mx-auto flex max-w-[820px] flex-col gap-4 p-6">
  <button onclick={() => app.go({ name: 'installed', id })} class="flex w-fit items-center gap-1.5 rounded-sm px-1.5 py-1 text-[12.5px] text-text-2 hover:bg-hover hover:text-text">
    <ArrowLeft class="size-3.5" aria-hidden="true" />{tr('nav.installed')}
  </button>
  {#if preview || (def && st)}
    <header class="flex flex-wrap items-start gap-3">
      <div class="min-w-0 flex-1">
        <p class="text-[12px] text-text-3">{tr('mod.form.title')}</p>
        <div class="flex items-center gap-2"><h1 class="text-[20px] leading-7 font-semibold">{name}</h1>{#if !preview}<Pending issue="settings" />{/if}</div>
        <p class="text-[12.5px] text-text-3"><span class="mono">{preview?.version ?? st?.version}</span> · {tr('mod.settingsDefined', { count: preview ? bundleSettingCount(preview) : countFields(def!.groups) })}</p>
      </div>
      {#if !preview && changed}<Button variant="outline" size="sm" onclick={reset}><RotateCcw aria-hidden="true" />{tr('mod.form.resetAll')}</Button>{/if}
    </header>
    <p class="rounded-md bg-sunken px-3 py-2 text-[12.5px] text-text-2">{tr('mod.form.schemaHelp')}</p>
    {#if preview}
      <ModSettingsForm bundle={preview} />
    {:else}
      <SampleSettings {id} />
      <p class="text-[12px] text-text-3">{tr('mod.form.sampleHelp')}</p>
    {/if}
  {:else}
    <p class="text-text-2">{tr('mod.form.notInstalled')}</p>
  {/if}
</div>
