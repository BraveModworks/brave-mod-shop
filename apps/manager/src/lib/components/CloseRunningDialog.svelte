<script lang="ts">
  import * as Dialog from '$lib/components/ui/dialog';
  import { Button } from '$lib/components/ui/button';
  import { tr } from '$lib/i18n.svelte';
  import type { Installer } from '$lib/installer.svelte';

  let { installer }: { installer: Installer } = $props();
</script>

<Dialog.Root open={installer.closePrompt !== null} onOpenChange={(open: boolean) => { if (!open) installer.closePrompt = null; }}>
  <Dialog.Content class="sm:max-w-lg">
    <Dialog.Header>
      <Dialog.Title>{tr('installer.closePromptTitle')}</Dialog.Title>
      <Dialog.Description>{tr(installer.closePrompt ?? 'installer.running', installer.values)}</Dialog.Description>
    </Dialog.Header>
    <p class="text-sm text-text-2">{tr(installer.closePrompt === 'installer.forceCloseRequired' ? 'installer.forceCloseHelp' : 'installer.closePromptHelp')}</p>
    <div class="flex flex-col items-stretch gap-2">
      {#if installer.closePrompt === 'installer.forceCloseRequired'}
        <Button onclick={() => installer.resolveRunning(true, true)}>{tr('installer.forceClose')}</Button>
      {:else}
        <Button onclick={() => installer.resolveRunning(true)}>{tr('installer.tryCloseAutomatically')}</Button>
      {/if}
      <Button variant="outline" onclick={() => installer.resolveRunning(false)}>{tr('installer.closedRetry')}</Button>
      <Button variant="ghost" onclick={() => (installer.closePrompt = null)}>{tr('common.cancel')}</Button>
    </div>
  </Dialog.Content>
</Dialog.Root>
