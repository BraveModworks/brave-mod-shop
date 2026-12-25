<script lang="ts">
  // One settings row: label and hint on the left, the control on the right.
  import type { Snippet } from 'svelte';
  import type { IssueKey } from '$lib/sample';
  import Pending from '../Pending.svelte';
  let { id, label, hint = '', forId, pending, flash = false, children }: {
    id: string; label: string; hint?: string; forId?: string; pending?: IssueKey; flash?: boolean; children?: Snippet;
  } = $props();
</script>

<div id="row-{id}" data-row class="flex flex-wrap items-center gap-x-6 gap-y-2 border-b border-line px-4 py-3 transition-colors duration-500 last:border-b-0 {flash ? 'bg-accent-soft' : ''}">
  <div class="min-w-0 flex-[1_1_240px]">
    <div class="flex flex-wrap items-center gap-2">
      {#if forId}<label for={forId} class="font-medium">{label}</label>{:else}<span class="font-medium">{label}</span>{/if}
      {#if pending}<Pending issue={pending} kind="off" />{/if}
    </div>
    {#if hint}<p class="text-[12px] text-text-3 [overflow-wrap:anywhere]">{hint}</p>{/if}
  </div>
  {#if children}<div class="flex flex-wrap items-center gap-2">{@render children()}</div>{/if}
</div>
