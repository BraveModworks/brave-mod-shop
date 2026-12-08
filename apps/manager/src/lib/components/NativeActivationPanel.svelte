<script lang="ts">
  import { tr, type Message } from '$lib/i18n.svelte';
  import { activationSteps, type ActivationStep, type NativeActivation } from '$lib/nativeActivation';
  import { Button } from '$lib/components/ui/button';
  import StepIcon from './StepIcon.svelte';

  let { progress, dismiss }: { progress: NativeActivation; dismiss: () => void } = $props();

  const labels: Record<ActivationStep, Message> = {
    checking: 'native.progressChecking',
    restoring: 'native.progressRestoring',
    closing: 'native.progressClosing',
    preparing: 'native.progressPreparing',
    launching: 'native.progressLaunching',
    confirming: 'native.progressConfirming'
  };
  const steps = $derived(activationSteps.filter((step) => step !== 'restoring' || progress.restoring));
  const current = $derived(steps.indexOf(progress.step));
  const pending = $derived(progress.outcome === 'pending');

  function stepState(index: number) {
    if (progress.outcome === 'ready' || index < current) return 'done';
    if (index > current) return 'pending';
    return pending ? 'active' : 'failed';
  }
</script>

<section aria-label={tr('native.progressTitle')} class="shrink-0 border-b border-line bg-raised px-4 py-2.5 text-[13px]">
  <div class="flex items-start gap-3">
    <div role="status" class="min-w-0 flex-1">
      <p class="font-semibold">{tr(pending ? 'native.progressTitle' : progress.outcome === 'ready' ? 'native.running' : 'native.progressFailed')}</p>
      {#if pending}
        <span class="sr-only-x">{tr(labels[progress.step])}</span>
        <p class="text-text-2">{tr(progress.step === 'closing' ? 'native.progressCloseHint' : 'native.progressWait')}</p>
      {:else if progress.error}
        <p class="text-text-2">{progress.error}</p>
      {/if}
    </div>
    {#if !pending}
      <Button variant="ghost" size="sm" onclick={dismiss}>{tr('window.close')}</Button>
    {/if}
  </div>
  <ol class="mt-2 flex flex-wrap gap-x-4 gap-y-1">
    {#each steps as step, index (step)}
      {@const state = stepState(index)}
      <li aria-current={state === 'active' ? 'step' : undefined} class="flex items-center gap-1.5 {state === 'active' ? 'font-medium text-text' : 'text-text-2'}">
        <StepIcon {state} />
        {tr(labels[step])}
      </li>
    {/each}
  </ol>
</section>
