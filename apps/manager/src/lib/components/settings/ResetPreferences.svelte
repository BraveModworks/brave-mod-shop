<script lang="ts">
  import { inTauri } from '$lib/api';
  import { app } from '$lib/app.svelte';
  import { tr } from '$lib/i18n.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';
  import Row from './Row.svelte';

  let { flash = false }: { flash?: boolean } = $props();
  let open = $state(false);
  let confirmation = $state('');
  let saving = $state(false);

  function show() {
    confirmation = '';
    open = true;
  }

  async function reset() {
    if (saving || confirmation !== 'RESET') return;
    saving = true;
    try {
      if (await app.resetAllPreferences(confirmation)) {
        open = false;
        app.notify(tr('settings.resetDone'));
      }
    } finally {
      saving = false;
    }
  }
</script>

<Row id="reset" label={tr('settings.resetPreferences')} hint={tr('settings.resetHint')} {flash}>
  <Button size="sm" variant="outline" onclick={show} disabled={!inTauri()}>{tr('settings.resetAction')}</Button>
</Row>

<Dialog.Root bind:open>
  <Dialog.Content showCloseButton={!saving}>
    <Dialog.Header>
      <Dialog.Title>{tr('settings.resetQuestion')}</Dialog.Title>
      <Dialog.Description>{tr('settings.resetDescription')}</Dialog.Description>
    </Dialog.Header>
    <label class="flex flex-col gap-2">
      <span>{tr('settings.resetConfirm')}</span>
      <input bind:value={confirmation} disabled={saving} autocomplete="off" spellcheck="false"
        class="h-9 rounded-md border border-line-2 bg-bg px-3 font-mono" />
    </label>
    <Dialog.Footer>
      <Button variant="outline" onclick={() => (open = false)} disabled={saving}>{tr('common.cancel')}</Button>
      <Button variant="destructive" onclick={reset} disabled={saving || confirmation !== 'RESET'}>{tr('settings.resetButton')}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
