<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { api, errText, inTauri, type FormCheck } from '$lib/api';
  import { Button } from '$lib/components/ui/button';

  let text = $state('');
  let checked = $state<FormCheck | null>(null);
  let busy = $state(false);

  async function lint() {
    busy = true;
    checked = null;
    try {
      checked = await api.formCheck(text);
    } catch (error) {
      checked = { ok: false, fieldCount: 0, error: errText(error) };
    } finally {
      busy = false;
    }
  }
</script>

<details class="rounded-lg border border-line bg-raised p-4">
  <summary class="cursor-pointer text-[13px] font-semibold">{tr('studio.schemaCheck')}</summary>
  <p class="my-2 text-[12.5px] text-text-2">{tr('studio.schemaHelp')}</p>
  <label class="flex flex-col gap-1 text-[12px]">
    {tr('studio.schemaJson')}
    <textarea bind:value={text} oninput={() => (checked = null)} disabled={busy} rows="8" spellcheck="false" class="mono w-full rounded-sm border border-line-2 bg-sunken p-2 outline-none focus:border-accent-text"></textarea>
  </label>
  <Button size="sm" class="my-2" disabled={busy || !inTauri() || !text.trim()} onclick={lint}>{tr('studio.validateSchema')}</Button>
  {#if checked}
    {#if checked.ok}
      <p role="status" class="text-[12.5px] text-ok">{tr('studio.validSchema', { count: checked.fieldCount })}</p>
    {:else}
      <p role="alert" class="break-words text-[12.5px] text-err">{checked.error}</p>
    {/if}
  {/if}
</details>
