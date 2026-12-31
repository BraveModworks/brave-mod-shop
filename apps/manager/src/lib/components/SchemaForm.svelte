<script lang="ts">
  // Draws a settings form from field definitions. The owner decides where values go:
  // the engine for real bundles, local state for placeholder mods. `onchange` returns an
  // error message to show, or null when the value was stored.
  import { tr } from '$lib/i18n.svelte';
  import { same, FONTS, optionLabel, type FieldDef, type FieldGroup } from '$lib/fields';
  import { Switch } from '$lib/components/ui/switch';
  import * as Select from '$lib/components/ui/select';
  import { Button } from '$lib/components/ui/button';
  import { Minus, Plus, X, RotateCcw, ImagePlus, Keyboard } from '@lucide/svelte';

  let {
    groups, values, matchTheme = [], disabled = false, idPrefix,
    onchange, onreset, ontheme, onimage, unavailable
  }: {
    groups: FieldGroup[]; values: Record<string, unknown>; matchTheme?: string[]; disabled?: boolean; idPrefix: string;
    onchange: (f: FieldDef, v: unknown) => Promise<string | null>;
    onreset: (f: FieldDef) => Promise<string | null> | void;
    unavailable?: (f: FieldDef) => string | undefined;
    ontheme?: (f: FieldDef, on: boolean) => void;
    onimage?: (f: FieldDef) => void;
  } = $props();

  let errors = $state<Record<string, string>>({});
  let drafts = $state<Record<string, string>>({});
  let recording = $state<string | null>(null);

  const byKey = $derived(new Map(groups.flatMap((g) => g.fields.map((f) => [f.key, f] as const))));
  const val = (f: FieldDef): any => (f.key in values ? values[f.key] : f.default);
  function blockingField(field: FieldDef): FieldDef | undefined {
    let key = field.showIf;
    while (key) {
      const dependency = byKey.get(key);
      if (!dependency || val(dependency) !== true) return dependency ?? field;
      key = dependency.showIf;
    }
  }
  const selectOptions = (field: FieldDef) => field.options ?? (unavailable?.(field) ? [String(val(field))] : FONTS);
  const themed = (f: FieldDef) => matchTheme.includes(f.key);
  const changed = (f: FieldDef) => !same(val(f), f.default) || themed(f);
  const uid = (f: FieldDef) => `${idPrefix}-${f.key}`.replace(/[^A-Za-z0-9_-]/g, '-');
  const block = (f: FieldDef) => ['color', 'list', 'image', 'textarea', 'multi'].includes(f.type);

  async function commit(f: FieldDef, v: unknown) {
    const err = await onchange(f, v);
    errors[f.key] = err ?? '';
    if (!err) delete drafts[f.key];
    return !err;
  }
  async function reset(f: FieldDef) {
    const error = await onreset(f);
    errors[f.key] = error ?? '';
    if (!error) delete drafts[f.key];
  }

  function record(f: FieldDef, e: KeyboardEvent) {
    if (recording !== f.key || e.key === 'Tab') return;
    e.preventDefault();
    if (e.key === 'Escape') { recording = null; return; }
    if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
    const combo = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift'].filter(Boolean) as string[];
    combo.push(e.key.length === 1 ? e.key.toUpperCase() : e.key);
    commit(f, combo).then((ok) => { if (ok) recording = null; });
  }
  async function addItem(f: FieldDef) {
    const x = (drafts[f.key] ?? '').trim();
    if (x && (await commit(f, [...val(f), x]))) drafts[f.key] = '';
  }
  function typedNumber(f: FieldDef, raw: string) {
    drafts[f.key] = raw;
    const t = raw.trim();
    commit(f, /^-?\d+$/.test(t) ? Number(t) : NaN);
  }
</script>

<div class="flex flex-col gap-4">
  {#each groups as g, gi (gi)}
    <section aria-label={g.label || tr('nav.settings')} class="overflow-hidden rounded-lg border border-line bg-raised">
      {#if g.label}<h3 class="border-b border-line px-4 py-2.5 text-[13px] font-semibold">{g.label}</h3>{/if}
      {#each g.fields as f (f.key)}
        {@const v = val(f)}
        {@const blocker = blockingField(f)}
        {@const hostLimit = unavailable?.(f)}
        {@const off = disabled || !!blocker || !!hostLimit}
        {@const err = errors[f.key]}
        <div data-row class="flex gap-x-6 gap-y-2.5 border-b border-line px-4 py-3 last:border-b-0 {block(f) ? 'flex-col' : 'flex-wrap items-center'}" class:opacity-55={off}>
          <div class="min-w-0 {block(f) ? '' : 'flex-[1_1_220px]'}">
            <div class="flex items-center gap-2">
              <label for={uid(f)} id="{uid(f)}-l" class="font-medium">{f.label}</label>
              {#if changed(f)}
                <span class="rounded-xs bg-accent-soft px-1.5 text-[11px] text-accent-text">{tr('mod.form.changed')}</span>
                <button onclick={() => reset(f)} disabled={disabled} class="flex items-center gap-1 rounded-xs px-1 text-[11.5px] text-text-3 hover:bg-hover hover:text-text" aria-label={tr('mod.form.resetField', { name: f.label })}>
                  <RotateCcw class="size-3" aria-hidden="true" />{tr('mod.form.reset')}
                </button>
              {/if}
            </div>
            {#if hostLimit}
              <p id="{uid(f)}-h" class="text-[12px] text-text-3">{hostLimit}</p>
            {:else if blocker}
              <p id="{uid(f)}-h" class="text-[12px] text-text-3">{tr('mod.form.dependency', { name: blocker.label })}</p>
            {:else if f.hint}
              <p id="{uid(f)}-h" class="text-[12px] text-text-3">{f.hint}</p>
            {/if}
          </div>

          <div class="flex min-w-0 flex-wrap items-center gap-2">
            {#if f.type === 'boolean'}
              <Switch id={uid(f)} checked={v} disabled={off} onCheckedChange={(c: boolean) => commit(f, c)} aria-describedby="{uid(f)}-h" />

            {:else if f.type === 'range'}
              <input id={uid(f)} type="range" min={f.min} max={f.max} step={f.step} value={drafts[f.key] ?? v} disabled={off}
                oninput={(e) => (drafts[f.key] = e.currentTarget.value)} onchange={(e) => commit(f, Number(e.currentTarget.value))}
                class="w-48 accent-[var(--accent)]" aria-describedby="{uid(f)}-h" />
              <span class="mono w-16 text-right text-[12px] text-text-2">{drafts[f.key] ?? v}{f.unit ? ` ${f.unit}` : ''}</span>

            {:else if f.type === 'number'}
              <div class="flex h-8 items-center rounded-sm border {err ? 'border-err' : 'border-line-2'}">
                <button class="grid h-full w-8 place-items-center text-text-2 hover:bg-hover disabled:opacity-40" aria-label={tr('mod.form.decrease', { name: f.label })} disabled={off || v <= f.min!} onclick={() => commit(f, Math.max(f.min!, v - (f.step ?? 1)))}><Minus class="size-3.5" aria-hidden="true" /></button>
                <input id={uid(f)} inputmode="numeric" value={drafts[f.key] ?? v} disabled={off} aria-invalid={!!err} aria-describedby="{uid(f)}-h {uid(f)}-e"
                  oninput={(e) => (drafts[f.key] = e.currentTarget.value)} onchange={(e) => typedNumber(f, e.currentTarget.value)}
                  class="mono h-full w-14 bg-transparent text-center outline-none" />
                <button class="grid h-full w-8 place-items-center text-text-2 hover:bg-hover disabled:opacity-40" aria-label={tr('mod.form.increase', { name: f.label })} disabled={off || v >= f.max!} onclick={() => commit(f, Math.min(f.max!, v + (f.step ?? 1)))}><Plus class="size-3.5" aria-hidden="true" /></button>
              </div>
              {#if f.unit}<span class="text-[12px] text-text-3">{f.unit}</span>{/if}

            {:else if f.type === 'select'}
              <Select.Root type="single" value={v} disabled={off} onValueChange={(x: string) => commit(f, x)}>
                <Select.Trigger id={uid(f)} class="min-h-9 py-1.5 data-[size=default]:h-auto w-56 max-w-full whitespace-normal text-left" aria-describedby="{uid(f)}-h">{optionLabel(f, v)}</Select.Trigger>
                <Select.Content>{#each selectOptions(f) as o (o)}<Select.Item value={o} label={optionLabel(f, o)} />{/each}</Select.Content>
              </Select.Root>

            {:else if f.type === 'choice'}
              <div id={uid(f)} role="group" aria-labelledby="{uid(f)}-l" class="flex max-w-full flex-wrap rounded-sm bg-sunken p-0.5">
                {#each f.options ?? [] as o (o)}
                  <button aria-pressed={v === o} disabled={off} onclick={() => commit(f, o)}
                    class="min-h-7 max-w-full rounded-xs px-3 text-left text-[12.5px] break-words {v === o ? 'bg-active font-medium text-text ring-1 ring-line-2' : 'text-text-2 hover:text-text'}">{optionLabel(f, o)}</button>
                {/each}
              </div>

            {:else if f.type === 'multi'}
              <div id={uid(f)} role="group" aria-labelledby="{uid(f)}-l" class="flex flex-wrap gap-1.5">
                {#each f.options ?? [] as o (o)}
                  {@const on = v.includes(o)}
                  <button aria-pressed={on} disabled={off} onclick={() => commit(f, on ? v.filter((x: string) => x !== o) : [...v, o])}
                    class="min-h-7 max-w-full rounded-full border px-3 text-left text-[12.5px] break-words {on ? 'border-accent-text bg-accent-soft text-text' : 'border-line-2 text-text-2 hover:bg-hover'}">{optionLabel(f, o)}</button>
                {/each}
              </div>

            {:else if f.type === 'text'}
              <input id={uid(f)} value={drafts[f.key] ?? v} maxlength={f.max} placeholder={f.placeholder ?? ''} disabled={off} aria-invalid={!!err} aria-describedby="{uid(f)}-h {uid(f)}-e"
                oninput={(e) => (drafts[f.key] = e.currentTarget.value)} onchange={(e) => commit(f, e.currentTarget.value)}
                class="h-8 w-64 rounded-sm border bg-bg px-2 outline-none focus:border-accent-text {err ? 'border-err' : 'border-line-2'}" />
              <span class="mono text-[11.5px] text-text-3">{[...(drafts[f.key] ?? v)].length} / {f.max}</span>

            {:else if f.type === 'textarea'}
              <textarea id={uid(f)} rows="5" value={drafts[f.key] ?? v} maxlength={f.max} placeholder={f.placeholder ?? ''} disabled={off} aria-invalid={!!err} aria-describedby="{uid(f)}-h {uid(f)}-e"
                oninput={(e) => (drafts[f.key] = e.currentTarget.value)} onchange={(e) => commit(f, e.currentTarget.value)}
                class="w-full rounded-sm border bg-bg p-2 outline-none focus:border-accent-text {f.code ? 'mono text-[12px]' : ''} {err ? 'border-err' : 'border-line-2'}"></textarea>
              <span class="mono text-[11.5px] text-text-3">{[...(drafts[f.key] ?? v)].length} / {f.max}</span>

            {:else if f.type === 'color'}
              {@const auto = themed(f)}
              <input type="color" value={v} disabled={off || auto} onchange={(e) => commit(f, e.currentTarget.value)} aria-label={tr('mod.form.pickColor', { name: f.label })} class="h-8 w-10 rounded-sm border border-line-2 bg-bg" />
              <input id={uid(f)} value={drafts[f.key] ?? v} disabled={off || auto} aria-label={tr('mod.form.hex', { name: f.label })} aria-invalid={!!err} aria-describedby="{uid(f)}-h {uid(f)}-e"
                oninput={(e) => (drafts[f.key] = e.currentTarget.value)} onchange={(e) => commit(f, e.currentTarget.value)}
                class="mono h-8 w-24 rounded-sm border bg-bg px-2 text-[12px] uppercase outline-none focus:border-accent-text {err ? 'border-err' : 'border-line-2'}" />
              <div class="flex gap-1.5" role="group" aria-label={tr('mod.form.presets', { name: f.label })}>
                {#each f.presets ?? [] as p (p.value)}
                  {@const on = !auto && String(v).toUpperCase() === p.value.toUpperCase()}
                  <button aria-label={p.label} title={p.label} aria-pressed={on} disabled={off || auto} onclick={() => commit(f, p.value)}
                    class="size-6 rounded-full border border-line-2 {on ? 'ring-2 ring-accent-text ring-offset-2 ring-offset-raised' : ''}" style="background: {p.value}"></button>
                {/each}
              </div>
              {#if f.allowTheme && ontheme}
                <label class="flex items-center gap-1.5 text-[12.5px] text-text-2">
                  <input type="checkbox" checked={auto} disabled={off} onchange={(e) => ontheme(f, e.currentTarget.checked)} class="accent-[var(--accent)]" />{tr('mod.form.matchTheme')}
                </label>
              {/if}

            {:else if f.type === 'shortcut'}
              <button id={uid(f)} disabled={off} aria-describedby="{uid(f)}-h {uid(f)}-e"
                onclick={() => { errors[f.key] = ''; recording = recording === f.key ? null : f.key; }}
                onkeydown={(e) => record(f, e)} onblur={() => { if (recording === f.key) recording = null; }}
                class="flex h-8 items-center gap-2 rounded-sm border px-2.5 {recording === f.key ? 'border-accent-text' : err ? 'border-err' : 'border-line-2'}">
                <Keyboard class="size-3.5 text-text-3" aria-hidden="true" />
                {#if recording === f.key}<span class="text-accent-text">{tr('mod.form.record')}</span>
                {:else if v}{#each v as k, i (i)}{#if i}<span class="text-text-3">+</span>{/if}<kbd class="mono rounded-xs border border-line-2 px-1.5 text-[11.5px]">{k}</kbd>{/each}
                {:else}<span class="text-text-3">{tr('mod.form.notSet')}</span>{/if}
              </button>
              {#if v && recording !== f.key}<button class="text-[12px] text-text-3 hover:text-text" disabled={off} onclick={() => commit(f, null)}>{tr('mod.form.clear')}</button>{/if}

            {:else if f.type === 'list'}
              <ul class="flex w-full flex-wrap gap-1.5" aria-labelledby="{uid(f)}-l">
                {#each v as item (item)}
                  <li class="flex h-7 items-center gap-1 rounded-sm border border-line-2 bg-bg pr-0.5 pl-2 text-[12.5px]">
                    <span class="mono">{item}</span>
                    <button aria-label={tr('mod.form.removeItem', { item })} disabled={off} onclick={() => commit(f, v.filter((x: string) => x !== item))} class="grid size-6 place-items-center rounded-xs text-text-3 hover:bg-hover hover:text-text"><X class="size-3" aria-hidden="true" /></button>
                  </li>
                {:else}<li class="text-[12.5px] text-text-3">{tr('mod.form.emptyList')}</li>{/each}
              </ul>
              <div class="flex items-center gap-2">
                <input id={uid(f)} value={drafts[f.key] ?? ''} placeholder={f.placeholder ?? ''} disabled={off} aria-label={tr('mod.form.addTo', { name: f.label })} aria-invalid={!!err} aria-describedby="{uid(f)}-h {uid(f)}-e"
                  oninput={(e) => { drafts[f.key] = e.currentTarget.value; errors[f.key] = ''; }} onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); addItem(f); } }}
                  class="mono h-8 w-64 rounded-sm border bg-bg px-2 text-[12px] outline-none focus:border-accent-text {err ? 'border-err' : 'border-line-2'}" />
                <Button size="sm" variant="outline" disabled={off || !(drafts[f.key] ?? '').trim()} onclick={() => addItem(f)}>{tr('mod.form.add')}</Button>
                <span class="mono text-[11.5px] text-text-3">{tr('mod.form.listCount', { count: v.length, max: f.maxItems ?? 0 })}</span>
              </div>

            {:else if f.type === 'image'}
              <span class="text-[12.5px] {v ? '' : 'text-text-3'}">{v ? tr('modSettings.imageSelected') : tr('mod.form.noImage')}</span>
              <Button id={uid(f)} size="sm" variant="outline" disabled={off || !onimage} onclick={() => onimage?.(f)}><ImagePlus aria-hidden="true" />{tr(v ? 'mod.form.changeImage' : 'mod.form.chooseImage')}</Button>
              {#if v}<Button size="sm" variant="ghost" disabled={off} onclick={() => commit(f, null)}>{tr('mod.form.remove')}</Button>{/if}
              {#if onimage}<span class="w-full text-[12px] text-text-3">{tr('modSettings.imageHint', {limit: f.maxMb ?? 5})}</span>{/if}
            {/if}
          </div>
          {#if err}<p id="{uid(f)}-e" role="alert" class="w-full text-[12px] text-err">{err}</p>{/if}
        </div>
      {/each}
    </section>
  {/each}
</div>
