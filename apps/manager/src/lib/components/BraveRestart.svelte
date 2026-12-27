<script lang="ts">
  import { app } from '$lib/app.svelte';
  import { tr, type Message } from '$lib/i18n.svelte';
  import type { Progress, Step } from '$lib/braveChanges';
  import { Check, CircleAlert, RotateCw, ShieldCheck } from '@lucide/svelte';
  import * as Dialog from './ui/dialog';
  import { Button } from './ui/button';

  let { progress }: { progress: Progress } = $props();
  const labels: Record<Step, Message> = {
    checking: 'restart.checking', restoring: 'restart.restoring', closing: 'restart.closing',
    preparing: 'restart.preparing', launching: 'restart.launching', confirming: 'restart.confirming'
  };
  const current = $derived(progress.visited.at(-1) ?? 'checking');
  const pending = $derived(progress.outcome === 'pending');
  const ready = $derived(progress.outcome === 'ready');
  const title = $derived(pending ? tr('restart.title') : ready
    ? tr(progress.operation === 'enable' ? 'restart.enabled' : 'restart.restored')
    : tr('restart.failed'));
  function dismiss() {
    if (!pending) app.progress = null;
  }
</script>

<Dialog.Root open onOpenChange={open => { if (!open) dismiss(); }}>
  <Dialog.Content class="max-h-[calc(100dvh-2rem)] gap-4 overflow-y-auto p-5 sm:max-w-[430px]"
    showCloseButton={!pending} escapeKeydownBehavior={pending ? 'ignore' : 'close'}
    interactOutsideBehavior={pending ? 'ignore' : 'close'}>
    <div class="restart-heading flex items-center gap-3 pr-7">
      <div class="grid size-10 shrink-0 place-items-center rounded-full {pending ? 'bg-accent-soft text-accent-text' : ready ? 'bg-ok-soft text-ok' : 'bg-err-soft text-err'}" aria-hidden="true">
        {#if pending}<RotateCw class="size-5 turn" />
        {:else if ready}<ShieldCheck class="size-5 settle" />
        {:else}<CircleAlert class="size-5" />{/if}
      </div>
      <div class="min-w-0">
        <Dialog.Title class="text-[17px] leading-snug font-semibold">{title}</Dialog.Title>
        <Dialog.Description class="mt-1 break-words text-[13px] text-text-2">
          {progress.name ?? tr(progress.operation === 'recover' ? 'native.recover' : 'restart.stock')}
        </Dialog.Description>
      </div>
    </div>
    <ol class="flex flex-col gap-1" aria-label={tr('restart.steps')}>
      {#each progress.visited as step, i (step)}
        {@const done = ready || i < progress.visited.length - 1}
        <li class="step flex min-h-9 items-center gap-3 rounded-md px-3 py-1.5 text-[13px] {done ? 'text-text-2' : pending ? 'bg-accent-soft font-medium text-text' : 'bg-err-soft text-err'}"
          aria-current={!done && pending ? 'step' : undefined}>
          <span class="grid size-5 shrink-0 place-items-center" aria-hidden="true">
            {#if done}<Check class="settle size-4 text-ok" strokeWidth={2.5} />
            {:else if pending}<span class="pulse size-2 rounded-full bg-accent-text"></span>
            {:else}<CircleAlert class="size-4" />{/if}
          </span>
          <span class="sr-only-x">{tr(done ? 'task.done' : pending ? 'task.active' : 'task.failed')}</span>
          {tr(labels[step])}
        </li>
      {/each}
    </ol>
    <div role="status" aria-atomic="true" class="text-[13px] leading-5 text-text-2">
      <span class="sr-only-x">{pending ? tr(labels[current]) : title}</span>
      {#if pending}
        {tr(current === 'closing' && !app.linux ? 'restart.closeHint' : 'restart.wait')}
      {:else if !ready}
        {progress.error}
      {/if}
    </div>
    {#if !pending}
      <div class="flex flex-wrap justify-end gap-2">
        <Button size="sm" onclick={dismiss}>{tr(ready ? 'restart.done' : 'window.close')}</Button>
      </div>
    {/if}
  </Dialog.Content>
</Dialog.Root>

<style>
  .step { animation: reveal 180ms ease-out both; }
  .restart-heading :global(.turn) { animation: rotate 1.8s linear infinite; }
  .restart-heading :global(.settle), .step :global(.settle) { animation: settle 200ms ease-out both; }
  .pulse { animation: pulse 1.3s ease-in-out infinite; }
  @keyframes reveal { from { opacity: 0; transform: translateY(3px); } }
  @keyframes rotate { to { transform: rotate(360deg); } }
  @keyframes settle { from { opacity: 0; transform: scale(.8); } }
  @keyframes pulse { 50% { box-shadow: 0 0 0 5px var(--accent-soft); } }
</style>
