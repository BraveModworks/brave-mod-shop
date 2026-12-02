<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { app, PREF_DEFAULTS, type PrefKey } from '$lib/app.svelte';
  import type { IssueKey } from '$lib/sample';
  import * as Select from '$lib/components/ui/select';
  import Row from './Row.svelte';
  let { k, id, label, hint = '', options, pending, flash = false, width = 'w-64', disabledValues = [] }: {
    k: PrefKey; id: string; label: string; hint?: string; options: Record<string, string>; pending?: IssueKey; flash?: boolean; width?: string; disabledValues?: string[];
  } = $props();
</script>

<Row {id} {label} {hint} forId="pref-{k}" {pending} {flash}>
  {#if app.prefs[k] !== PREF_DEFAULTS[k]}<span class="rounded-xs bg-accent-soft px-1.5 text-[11px] text-accent-text">{tr('settings.changed')}</span>{/if}
  <Select.Root type="single" value={app.prefs[k]} onValueChange={(v: string) => app.setPref(k, v)}>
    <Select.Trigger id="pref-{k}" class="h-auto min-h-8 max-w-full whitespace-normal text-left {width}"><span class="min-w-0 break-words">{options[app.prefs[k]] ?? app.prefs[k]}</span></Select.Trigger>
    <Select.Content>{#each Object.entries(options) as [v, l] (v)}<Select.Item value={v} label={l} disabled={disabledValues.includes(v)} />{/each}</Select.Content>
  </Select.Root>
</Row>
