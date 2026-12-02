<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { app, PREF_DEFAULTS, type PrefKey } from '$lib/app.svelte';
  import type { IssueKey } from '$lib/sample';
  import { Switch } from '$lib/components/ui/switch';
  import Row from './Row.svelte';
  let { k, id, label, hint = '', pending, flash = false, disabled = false }: { k: PrefKey; id: string; label: string; hint?: string; pending?: IssueKey; flash?: boolean; disabled?: boolean } = $props();
</script>

<Row {id} {label} {hint} forId="pref-{k}" {pending} {flash}>
  {#if app.prefs[k] !== PREF_DEFAULTS[k]}<span class="rounded-xs bg-accent-soft px-1.5 text-[11px] text-accent-text">{tr('settings.changed')}</span>{/if}
  <Switch id="pref-{k}" checked={app.on(k)} {disabled} onCheckedChange={(c: boolean) => app.setPref(k, String(c))} />
</Row>
