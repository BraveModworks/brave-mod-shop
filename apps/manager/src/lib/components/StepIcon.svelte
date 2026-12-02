<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  // Status mark for one step of a setup or update run. The state is also spoken.
  import { CircleCheck, TriangleAlert, CircleX, LoaderCircle, Circle } from '@lucide/svelte';
  let { state }: { state: 'pending' | 'active' | 'done' | 'warn' | 'failed' } = $props();
  const SPOKEN = $derived({ pending: tr('task.waiting'), active: tr('task.active'), done: tr('task.done'), warn: tr('task.warning'), failed: tr('task.failed') });
</script>

<span class="grid size-5 shrink-0 place-items-center">
  {#if state === 'done'}<CircleCheck class="size-[18px] text-ok" aria-hidden="true" />
  {:else if state === 'warn'}<TriangleAlert class="size-[18px] text-warn" aria-hidden="true" />
  {:else if state === 'failed'}<CircleX class="size-[18px] text-err" aria-hidden="true" />
  {:else if state === 'active'}<LoaderCircle class="size-[18px] animate-spin text-accent-text" aria-hidden="true" />
  {:else}<Circle class="size-[18px] text-line-2" aria-hidden="true" />{/if}
  <span class="sr-only-x">{SPOKEN[state]}</span>
</span>
