// One field model for every settings form. SDK settings schema v1 (boolean, integer)
// maps onto it alongside grouped settings schema v2 and the sample forms.
import { humanize, type Setting } from './api';
import { tr, type Locale, type Message } from './i18n.svelte';

export type FieldType = 'boolean' | 'range' | 'number' | 'select' | 'choice' | 'multi' | 'text' | 'textarea' | 'color' | 'shortcut' | 'list' | 'image';
export type FieldDef = {
  key: string; type: FieldType; label: string; hint?: string; showIf?: string; default: unknown;
  min?: number; max?: number; step?: number; unit?: string;
  options?: string[]; optionLabels?: string[]; source?: 'fonts'; minPick?: number; placeholder?: string; code?: 'css';
  presets?: { label: string; value: string }[]; allowTheme?: boolean;
  item?: 'site' | 'text'; maxItems?: number; maxMb?: number;
};
export type FieldGroup = { label: string; fields: FieldDef[] };
type RawGroupedField = Omit<FieldDef, 'presets' | 'optionLabels'> & {
  presets?: (string | { label: string; value: string })[];
};
type FieldTranslation = {
  key: string; label?: string; hint?: string; placeholder?: string; unit?: string;
  optionLabels?: string[]; presetLabels?: string[];
};
export type GroupedSchema = {
  schemaVersion: 2;
  groups: { label: string; fields: RawGroupedField[] }[];
  translations?: { locale: Locale; groupLabels?: string[]; fields?: FieldTranslation[] }[];
};

/** Presentation-only catalog projection. Persist and validate the original field values. */
export function fromGrouped(schema: GroupedSchema, locale?: Locale, fonts?: string[]): FieldGroup[] {
  const catalog = schema.translations?.find(entry => entry.locale === locale);
  const translations = new Map(catalog?.fields?.map(field => [field.key, field]));
  return schema.groups.map((group, index) => ({
    label: catalog?.groupLabels?.[index] ?? group.label,
    fields: group.fields.map(field => {
      const translated = translations.get(field.key);
      return {
        ...field,
        options: field.source === 'fonts' && fonts !== undefined
          ? [...new Set([String(field.default), ...fonts])]
          : field.options,
        label: translated?.label ?? field.label,
        hint: translated?.hint ?? field.hint,
        placeholder: translated?.placeholder ?? field.placeholder,
        unit: translated?.unit ?? field.unit,
        optionLabels: translated?.optionLabels,
        presets: field.presets?.map((preset, i) => {
          const original = typeof preset === 'string' ? { label: preset, value: preset } : preset;
          return { label: translated?.presetLabels?.[i] ?? original.label, value: original.value };
        })
      };
    })
  }));
}

export function optionLabel(field: FieldDef, value: string): string {
  return field.optionLabels?.[field.options?.indexOf(value) ?? -1] ?? value;
}

/** SDK v1 fields carry only an ID: show it as a label, and use a slider for small ranges. */
export function fromSdk(s: Setting): FieldDef {
  if (s.type === 'boolean') return { key: s.id, type: 'boolean', label: humanize(s.id), hint: s.id, default: s.default };
  return { key: s.id, type: s.max - s.min <= 100 ? 'range' : 'number', label: humanize(s.id), hint: tr('validation.scalarHint', { id: s.id, min: s.min, max: s.max }), min: s.min, max: s.max, step: 1, default: s.default };
}

/** Sample-only font choices. Real bundle forms use the native host inventory. */
export const FONTS = ['Inter', 'Segoe UI', 'Georgia', 'JetBrains Mono'];

export const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

const RESERVED: Record<string, Message> = {
  'Ctrl+T': 'validation.shortcut.newTab', 'Ctrl+W': 'validation.shortcut.closeTab', 'Ctrl+L': 'validation.shortcut.address', 'Ctrl+N': 'validation.shortcut.newWindow',
  'Ctrl+Shift+N': 'validation.shortcut.private', 'Ctrl+R': 'validation.shortcut.reload', 'Ctrl+F': 'validation.shortcut.find', 'Ctrl+D': 'validation.shortcut.bookmark', 'Ctrl+H': 'validation.shortcut.history'
};
const SITE = /^([a-z0-9-]+\.)+[a-z]{2,}$/;
const HEX = /^#[0-9a-f]{6}$/i;
const UNSAFE_CSS = /<\s*\/?\s*(script|style)|@import|url\(\s*['"]?\s*(https?:|\/\/)/i;

/**
 * Checks a value for a placeholder field and returns it in stored form, or a message.
 * shortcut: client-side only for placeholder mods; real values are checked by the engine once #51 lands.
 */
export function check(f: FieldDef, v: unknown): { ok: true; value: unknown } | { ok: false; error: string } {
  const bad = (error: string) => ({ ok: false as const, error });
  switch (f.type) {
    case 'boolean': return typeof v === 'boolean' ? { ok: true, value: v } : bad(tr('validation.boolean'));
    case 'range': {
      const n = Number(v);
      if (!Number.isFinite(n) || n < f.min! || n > f.max!) return bad(tr('validation.range', { min: f.min!, max: f.max! }));
      return { ok: true, value: Math.min(f.max!, f.min! + Math.round((n - f.min!) / (f.step ?? 1)) * (f.step ?? 1)) };
    }
    case 'number':
      return Number.isInteger(v) && (v as number) >= f.min! && (v as number) <= f.max! ? { ok: true, value: v } : bad(tr('validation.integer', { min: f.min!, max: f.max! }));
    case 'select': case 'choice':
      return (f.options ?? FONTS).includes(v as string) ? { ok: true, value: v } : bad(tr('validation.option'));
    case 'multi': {
      const a = v as string[];
      if ((f.minPick ?? 0) > a.length) return bad(tr('validation.minPick', { count: f.minPick! }));
      return { ok: true, value: a };
    }
    case 'text': case 'textarea': {
      const s = String(v);
      if (f.max && [...s].length > f.max) return bad(tr('validation.maxChars', { count: f.max }));
      if (f.code === 'css' && UNSAFE_CSS.test(s)) return bad(tr('validation.unsafeCss'));
      return { ok: true, value: s };
    }
    case 'color':
      return typeof v === 'string' && HEX.test(v.trim()) ? { ok: true, value: v.trim().toUpperCase() } : bad(tr('validation.color'));
    case 'shortcut': {
      if (v === null) return { ok: true, value: null };
      const keys = v as string[];
      if (keys.length < 2) return bad(tr('validation.modifier'));
      const shortcut = keys.join('+');
      const what = Object.hasOwn(RESERVED, shortcut) ? RESERVED[shortcut] : undefined;
      return what ? bad(tr('validation.reserved', { shortcut: keys.join(' + '), reason: tr(what) })) : { ok: true, value: keys };
    }
    case 'list': {
      const out: string[] = [];
      for (const raw of v as string[]) {
        const x = f.item === 'site' ? raw.trim().toLowerCase() : raw.trim();
        if (f.item === 'site' && !SITE.test(x)) return bad(tr('validation.site'));
        if (out.includes(x)) return bad(tr('validation.duplicate', { value: x }));
        out.push(x);
      }
      if (f.maxItems && out.length > f.maxItems) return bad(tr(f.item === 'site' ? 'validation.maxSites' : 'validation.maxEntries', { count: f.maxItems }));
      return { ok: true, value: out };
    }
    case 'image': return { ok: true, value: v };
  }
}

/** Every field key (and label) for settings search. */
export const countFields = (groups: FieldGroup[]) => groups.reduce((n, g) => n + g.fields.length, 0);
