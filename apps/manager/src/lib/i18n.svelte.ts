import { IntlMessageFormat } from 'intl-messageformat';
import en from './locales/en-US.json';
import pt from './locales/pt-PT.json';
import es from './locales/es.json';
import de from './locales/de.json';

export const LANGUAGE_NAMES = {
  'en-US': 'English (United States)',
  'pt-PT': 'Português (Portugal)',
  es: 'Español',
  de: 'Deutsch'
} as const;
export type Locale = keyof typeof LANGUAGE_NAMES;
export type Message = keyof typeof en;
const catalogs = { 'en-US': en, 'pt-PT': pt, es, de } satisfies Record<Locale, Record<Message, string>>;

let locale = $state<Locale>('en-US');
const formatters = new Map<string, IntlMessageFormat>();

export function setLocale(value: string): Locale {
  locale = Object.hasOwn(catalogs, value) ? value as Locale : 'en-US';
  return locale;
}

export function getLocale(): Locale {
  return locale;
}

/** Whether a key, for example one chosen by Rust, names a catalog message. */
export function isMessage(key: unknown): key is Message {
  return typeof key === 'string' && Object.hasOwn(en, key);
}

/** Format trusted manager catalog messages as plain text, never as HTML. */
export function tr(key: Message, values: Readonly<Record<string, string | number | Date>> = {}): string {
  const tag = locale;
  const cacheKey = tag + ':' + key;
  let formatter = formatters.get(cacheKey);
  if (!formatter) {
    formatter = new IntlMessageFormat(catalogs[tag][key], tag, undefined, { ignoreTag: true });
    formatters.set(cacheKey, formatter);
  }
  return String(formatter.format(values));
}
