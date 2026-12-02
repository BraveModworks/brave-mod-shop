<script lang="ts">
  import { tr } from '$lib/i18n.svelte';
  import { api, errText, type DocumentSnapshot, type ProjectDocument, type ProjectInfo } from '$lib/api';
  import { Button } from '$lib/components/ui/button';

  let { project, onSaved }: { project: ProjectInfo; onSaved: () => Promise<void> } = $props();
  let kind = $state<ProjectDocument>('manifest');
  let snapshot = $state<DocumentSnapshot | null>(null);
  let text = $state('');
  let feedback = $state('');
  let failed = $state(false);
  let busy = $state(true);

  async function load(document: ProjectDocument) {
    busy = true;
    feedback = '';
    snapshot = null;
    kind = document;
    try {
      snapshot = await api.projectDocument(project.index, document);
      text = snapshot.text;
    } catch (error) {
      feedback = errText(error);
      failed = true;
    } finally {
      busy = false;
    }
  }

  async function save() {
    if (!snapshot) return;
    busy = true;
    feedback = '';
    try {
      snapshot = await api.saveProjectDocument(project.index, kind, snapshot.revision, text);
      text = snapshot.text;
      feedback = tr('studio.saved');
      failed = false;
      await onSaved();
    } catch (error) {
      feedback = errText(error);
      failed = true;
    } finally {
      busy = false;
    }
  }

  const changed = $derived(snapshot !== null && text !== snapshot.text);
  void load('manifest');
</script>

<div class="flex flex-col gap-2">
  <fieldset class="flex flex-wrap gap-1" disabled={busy || changed}>
    <legend class="mb-1 text-[13px] font-semibold">{tr('studio.projectFiles')}</legend>
    <Button size="sm" variant={kind === 'manifest' ? 'default' : 'outline'} aria-pressed={kind === 'manifest'} onclick={() => load('manifest')}>{tr('studio.manifest')}</Button>
    {#if project.hasSettings}
      <Button size="sm" variant={kind === 'settings' ? 'default' : 'outline'} aria-pressed={kind === 'settings'} onclick={() => load('settings')}>{tr('studio.settingsSchema')}</Button>
    {/if}
  </fieldset>
  {#if snapshot}
    <label class="flex min-w-0 flex-col gap-1 text-[12px]">
      {kind === 'manifest' ? 'manifest.json' : 'settings.schema.json'}
      <textarea bind:value={text} disabled={busy} rows="12" spellcheck="false" class="mono w-full rounded-sm border border-line-2 bg-sunken p-2 text-[12px] outline-none focus:border-accent-text"></textarea>
    </label>
    <div class="flex flex-wrap gap-2">
      <Button size="sm" disabled={busy || !changed} onclick={save}>{tr('studio.validateSave')}</Button>
      <Button variant="outline" size="sm" disabled={busy} onclick={() => load(kind)}>{changed ? tr('studio.discardReload') : tr('studio.reloadDisk')}</Button>
    </div>
  {:else if busy}
    <p role="status" class="text-[12px] text-text-2">{tr('studio.loadingFile')}</p>
  {:else}
    <Button variant="outline" size="sm" class="w-fit" onclick={() => load(kind)}>{tr('marketplace.retry')}</Button>
  {/if}
  {#if feedback}
    <p role={failed ? 'alert' : 'status'} class="break-words text-[12.5px] {failed ? 'text-err' : 'text-ok'}">{feedback}</p>
  {/if}
</div>
