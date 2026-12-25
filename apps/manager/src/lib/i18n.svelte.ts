import { IntlMessageFormat } from 'intl-messageformat';
import en from './locales/en-US.json';

export const LANGUAGE_NAMES = {
  'en-US': 'English (United States)',
  'pt-PT': 'Português (Portugal)',
  es: 'Español',
  de: 'Deutsch'
} as const;
export type Locale = keyof typeof LANGUAGE_NAMES;
export type Message = keyof typeof en;
type Catalog = Record<Message, string>;

/** English is built in as the fallback. Other languages load when they are chosen. */
const catalogs: Partial<Record<Locale, Catalog>> = { 'en-US': en };
const loaders: Partial<Record<Locale, () => Promise<{ default: Catalog }>>> = {
  'pt-PT': () => import('./locales/pt-PT.json'),
  es: () => import('./locales/es.json'),
  de: () => import('./locales/de.json')
};

let locale = $state<Locale>('en-US');
let wanted: Locale = 'en-US';
/** Arguments, plurals and quoting. Without these a message is its own result. */
const SYNTAX = /[{}']/;
// The default compares each language with every locale of the system first. All of
// the manager's languages are known to be supported.
IntlMessageFormat.resolveLocale = (locales) => new Intl.Locale(typeof locales === 'string' ? locales : locales[0]);
const formatters = new Map<string, IntlMessageFormat>();

/** Switches language once its catalog is there. The latest choice always wins. */
export async function setLocale(value: string): Promise<Locale> {
  const next: Locale = Object.hasOwn(LANGUAGE_NAMES, value) ? value as Locale : 'en-US';
  wanted = next;
  const load = loaders[next];
  if (!catalogs[next] && load) catalogs[next] = (await load()).default;
  if (wanted === next) locale = next;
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
    const message = (catalogs[tag] ?? en)[key];
    // Most messages have no ICU syntax, and preparing a formatter is what costs time.
    if (!SYNTAX.test(message)) return message;
    formatter = new IntlMessageFormat(message, tag, undefined, { ignoreTag: true });
    formatters.set(cacheKey, formatter);
  }
  return String(formatter.format(values));
}
