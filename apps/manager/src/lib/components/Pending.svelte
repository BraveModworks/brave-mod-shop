<script lang="ts">
  // Marks UI that runs on placeholder data or has no backend yet, and names the tracking issue.
  import { tr } from '$lib/i18n.svelte';
  import { ISSUES, type IssueKey } from '$lib/sample';
  let { issue, kind = 'sample' }: { issue: IssueKey; kind?: 'sample' | 'off' } = $props();
  const text = $derived(kind === 'sample' ? tr('pending.sample') : tr('pending.off'));
  const tip = $derived(kind === 'sample'
    ? tr('pending.sampleDetail', { issue: ISSUES[issue] })
    : tr('pending.offDetail', { issue: ISSUES[issue] }));
</script>

<span title={tip} class="inline-flex shrink-0 items-center gap-1 rounded-xs border border-info/40 px-1.5 text-[11px] leading-[18px] font-medium text-info">
  {text}<span class="mono font-normal text-text-3">#{ISSUES[issue]}</span><span class="sr-only-x">. {tip}</span>
</span>
