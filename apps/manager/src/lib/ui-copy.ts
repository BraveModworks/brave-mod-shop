import { tr, type Message } from './i18n.svelte';

export type UiCopy =
  | { key: Message; values?: Readonly<Record<string, string | number | Date>> }
  | { literal: string };

export function copy(key: Message, values?: Readonly<Record<string, string | number | Date>>): UiCopy {
  return { key, values };
}

export function formatCopy(value: UiCopy): string {
  return 'key' in value ? tr(value.key, value.values) : value.literal;
}
