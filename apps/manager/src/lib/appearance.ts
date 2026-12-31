// The look used last time, so the first frame already matches it. The manager's
// saved preferences stay the authority and replace this as soon as they load.
import type { PrefValues } from './preferences';

const KEY = 'bmw.lastAppearance';
const REMEMBERED = ['theme', 'density', 'motion', 'lang', 'sidebarCollapsed', 'autoCollapse', 'defaultSort'] as const;
export type Appearance = Pick<PrefValues, (typeof REMEMBERED)[number]>;

export function lastAppearance(): Partial<Appearance> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (!saved || typeof saved !== 'object') return {};
    return Object.fromEntries(REMEMBERED.flatMap((key) => {
      const value = (saved as Record<string, unknown>)[key];
      return typeof value === 'string' ? [[key, value]] : [];
    }));
  } catch { return {}; }
}

export function rememberAppearance(prefs: PrefValues) {
  try {
    localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(REMEMBERED.map((key) => [key, prefs[key]]))));
  } catch { /* The next start begins with the default look. */ }
}

export function applyAppearance(look: Partial<Appearance>, light: boolean, calm: boolean) {
  const { classList } = document.documentElement;
  classList.toggle('light', look.theme === 'light' || (look.theme === 'system' && light));
  classList.toggle('comfortable', look.density === 'comfortable');
  classList.toggle('reduce-motion', look.motion === 'always' || (look.motion !== 'never' && calm));
}
