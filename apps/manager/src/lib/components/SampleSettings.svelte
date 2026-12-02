<script lang="ts">
  // Settings of a placeholder installed mod. The schema is a real SDK grouped schema
  // (sample-settings.json), and every value is normalized by the SDK in Rust.
  // Values stay in memory: bundles can't carry grouped schemas yet (#51).
  import { app } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { api, errText, inTauri } from '$lib/api';
  import { SAMPLE_INSTALLED, SAMPLE_SCHEMAS } from '$lib/sample';
  import { check, type FieldDef } from '$lib/fields';
  import SchemaForm from './SchemaForm.svelte';

  let { id }: { id: string } = $props();
  const def = $derived(SAMPLE_INSTALLED.find((s) => s.id === id)!);
  const st = $derived(app.sample[id]);
  const schemaText = $derived(JSON.stringify(SAMPLE_SCHEMAS[id]));

  /** SDK refusals that need a host capability get a plain explanation. */
  function explain(f: FieldDef, e: unknown) {
    const m = errText(e);
    if (f.source === 'fonts') return tr('validation.sampleFont');
    if (f.code === 'css') return tr('validation.sampleCss');
    return tr('validation.rejected', { detail: m });
  }

  async function change(f: FieldDef, v: unknown) {
    // A friendly message for the common mistakes first, then the SDK decides.
    const r = check(f, v);
    if (!r.ok) return r.error;
    let value = r.value;
    if (f.type !== 'image' && inTauri()) {
      try { value = await api.formNormalize(schemaText, f.key, value); } catch (e) { return explain(f, e); }
    }
    app.sample[id].values[f.key] = value;
    return null;
  }
  function reset(f: FieldDef) {
    delete app.sample[id].values[f.key];
    app.sample[id].matchTheme = st.matchTheme.filter((k) => k !== f.key);
  }
  function theme(f: FieldDef, on: boolean) {
    app.sample[id].matchTheme = on ? [...st.matchTheme, f.key] : st.matchTheme.filter((k) => k !== f.key);
  }
</script>

{#if st}
  <SchemaForm groups={def.groups} values={st.values} matchTheme={st.matchTheme} idPrefix="s-{id}"
    onchange={change} onreset={reset} ontheme={theme} onimage={(f) => change(f, 'forest-dawn.jpg · 1.4 MB (sample)')} />
{/if}
