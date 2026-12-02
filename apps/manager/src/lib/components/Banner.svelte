<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import type { Snippet } from 'svelte';
  import { ISSUES, type IssueKey } from '$lib/sample';
  import { FlaskConical } from '@lucide/svelte';
  let { issue, title, children }: { issue: IssueKey; title?: string; children: Snippet } = $props();
</script>

<div class="flex items-start gap-2.5 rounded-md border border-info/40 bg-info-soft px-3 py-2.5 text-[12.5px] text-text-2" role="note">
  <FlaskConical class="mt-0.5 size-4 shrink-0 text-info" aria-hidden="true" />
  <p><strong class="font-semibold text-text">{title ?? tr('pending.sampleData')}</strong> {@render children()} <span class="mono text-text-3">{tr('pending.tracked', { issue: ISSUES[issue] })}</span></p>
</div>
