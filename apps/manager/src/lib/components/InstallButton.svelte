<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  // Install state for a sample catalog mod. Installing is simulated until #47 and #49.
  import { app, compatible } from '$lib/app.svelte';
  import type { CatalogMod } from '$lib/sample';
  import { Button } from '$lib/components/ui/button';
  import { Check, LoaderCircle, RefreshCw } from '@lucide/svelte';
  let { mod, size = 'sm' }: { mod: CatalogMod; size?: 'sm' | 'default' } = $props();
  const local = $derived(app.sample[mod.id]);
  const busy = $derived(app.installing[mod.id]);
  const stop = (f: () => void) => (e: MouseEvent) => { e.stopPropagation(); f(); };
</script>

{#if busy}
  <Button {size} disabled><LoaderCircle class="animate-spin" aria-hidden="true" />{tr(busy)}</Button>
{:else if local?.update}
  <Button {size} variant="outline" onclick={stop(() => app.sampleUpdate(mod.id))} aria-label={tr('install.updateLabel', { name: mod.name, version: local.update })}><RefreshCw aria-hidden="true" />{tr('common.update')}</Button>
{:else if local}
  <Button {size} variant="ghost" onclick={stop(() => app.go({ name: 'installed', id: mod.id }))} aria-label={tr('install.installedLabel', { name: mod.name })}><Check aria-hidden="true" />{tr('nav.installed')}</Button>
{:else if !compatible(mod)}
  <Button {size} variant="outline" disabled>{mod.needsBrave ? tr('install.needs', { version: mod.needsBrave }) : tr('install.notTested')}</Button>
{:else}
  <Button {size} onclick={stop(() => app.sampleInstall(mod.id))} aria-label={tr('install.installLabel', { name: mod.name })}>{tr('common.install')}</Button>
{/if}
