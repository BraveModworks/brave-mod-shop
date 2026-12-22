<script lang="ts">
  // A confirmation drawn over the manager in its own window (src-tauri/src/prompt.rs).
  // The window covers the manager exactly, dims it and centres this card, so the
  // prompt reads as part of the app. Only this window can send the answer.
  import { onMount, tick, untrack } from 'svelte';
  import { setLocale, tr } from '$lib/i18n.svelte';
  import { answerPrompt, promptReady, type PromptRequest } from '$lib/prompt';
  import { Button } from '$lib/components/ui/button';
  import { Info, TriangleAlert } from '@lucide/svelte';

  let { request }: { request: PromptRequest } = $props();
  const { prompt: p, appearance: a, rounded } = untrack(() => request);
  const warning = p.tone === 'warning';

  const root = document.documentElement;
  root.lang = setLocale(a.locale);
  const media = (query: string) => window.matchMedia(query).matches;
  root.classList.toggle('light', a.theme === 'light' || (a.theme === 'system' && media('(prefers-color-scheme: light)')));
  root.classList.toggle('reduce-motion', a.reducedMotion === 'always' || (a.reducedMotion === 'system' && media('(prefers-reduced-motion: reduce)')));
  root.classList.add('prompt-window');

  let card = $state<HTMLElement | null>(null);
  let cancelButton = $state<HTMLButtonElement | null>(null);
  let confirmButton = $state<HTMLButtonElement | null>(null);
  let answered = $state(false);

  function answer(accepted: boolean) {
    if (answered) return;
    answered = true;
    void answerPrompt(accepted);
  }

  // A click on the dimmed manager doesn't dismiss the prompt; the card nudges instead.
  function onBackdrop(e: PointerEvent) {
    if (!card || card.contains(e.target as Node) || root.classList.contains('reduce-motion')) return;
    card.animate([{ transform: 'scale(1)' }, { transform: 'scale(1.018)' }, { transform: 'scale(1)' }], { duration: 220, easing: 'cubic-bezier(.2, 0, 0, 1)' });
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      answer(false);
    } else if (e.key === 'PageDown' || e.key === 'PageUp') {
      e.preventDefault();
      const body = card?.firstElementChild;
      if (body) body.scrollBy(0, body.clientHeight * (e.key === 'PageDown' ? 0.9 : -0.9));
    } else if (e.key === 'Tab') {
      // Keep focus on the two buttons.
      e.preventDefault();
      (document.activeElement === cancelButton ? confirmButton : cancelButton)?.focus();
    }
  }

  onMount(async () => {
    await tick();
    // Show the window only after the first frame is painted, so it never flashes empty.
    requestAnimationFrame(() => requestAnimationFrame(async () => {
      await promptReady();
      // A risky change starts on Cancel, like a native warning.
      (warning ? cancelButton : confirmButton)?.focus();
    }));
  });
</script>

<svelte:window onkeydown={onKey} />

<div
  class="backdrop fixed inset-0 grid place-items-center overflow-auto p-6"
  class:rounded-[8px]={rounded}
  role="presentation"
  onpointerdown={onBackdrop}
>
  <div
    bind:this={card}
    role="alertdialog"
    tabindex="-1"
    aria-modal="true"
    aria-labelledby="prompt-title"
    aria-describedby="prompt-body"
    class="card flex w-full max-w-[540px] flex-col overflow-hidden rounded-xl border border-line-2 bg-raised text-text shadow-pop"
  >
    <div class="max-h-[calc(100dvh-9rem)] overflow-y-auto pb-5">
      <div class="flex gap-4 px-6 pt-6">
        <span
          class="grid size-10 shrink-0 place-items-center rounded-lg ring-1 ring-inset {warning ? 'bg-warn-soft text-warn ring-warn/25' : 'bg-accent-soft text-accent-text ring-accent-text/25'}"
          aria-hidden="true"
        >
          {#if warning}<TriangleAlert class="size-5" />{:else}<Info class="size-5" />{/if}
        </span>
        <div class="flex min-w-0 flex-col gap-1.5 pt-0.5">
          <h1 id="prompt-title" class="text-[17px] leading-6 font-semibold text-balance">{tr(p.title)}</h1>
          <p id="prompt-body" class="text-[13px] leading-5 text-text-2">{tr(p.body)}</p>
        </div>
      </div>

      {#if p.facts.length || p.tags}
        <div class="mx-6 mt-5 flex flex-col rounded-lg border border-line bg-sunken">
          {#if p.facts.length}
            <dl class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-5 gap-y-2.5 px-4 py-3.5">
              {#each p.facts as fact}
                <dt class="text-[12px] leading-5 text-text-3">{tr(fact.label)}</dt>
                <dd class="mono text-[12.5px] leading-5 break-all whitespace-pre-wrap text-text select-text">{fact.value}</dd>
              {/each}
            </dl>
          {/if}
          {#if p.tags}
            <div class="flex flex-col gap-2 px-4 py-3.5 {p.facts.length ? 'border-t border-line' : ''}">
              <p class="text-[12px] leading-5 text-text-3">{tr(p.tags.label)}</p>
              <ul class="flex flex-wrap gap-1.5">
                {#each p.tags.items as item (item)}
                  <li class="mono rounded-sm border border-line-2 bg-hover px-2 py-0.5 text-[11.5px] leading-5 text-text-2">{item}</li>
                {/each}
              </ul>
            </div>
          {/if}
        </div>
      {/if}
    </div>
    <div class="flex flex-wrap justify-end gap-2 border-t border-line bg-sunken/60 px-6 py-4">
      <Button bind:ref={cancelButton} variant="ghost" disabled={answered} onclick={() => answer(false)}>{tr('common.cancel')}</Button>
      <Button bind:ref={confirmButton} disabled={answered} onclick={() => answer(true)}>{tr(p.confirm)}</Button>
    </div>
  </div>
</div>

<style>
  /* The prompt window is transparent; only the dim layer and the card are drawn. */
  :global(html.prompt-window), :global(html.prompt-window body) { background: transparent; overflow: hidden; }

  .backdrop {
    background: rgb(8 10 12 / 0.55);
    animation: dim var(--dur-fast) var(--ease-out) both;
  }
  :global(html.light) .backdrop { background: rgb(31 35 41 / 0.32); }
  .card { animation: rise var(--dur-base) var(--ease-emph) both; }

  @keyframes dim { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translateY(6px) scale(0.97); } }
</style>
