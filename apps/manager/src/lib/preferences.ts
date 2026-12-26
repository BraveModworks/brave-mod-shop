import { api, type PreferenceSnapshot, type Preferences } from './api';

export const DISCOVER_SORTS = { updated: 'Recently updated', name: 'Name' } as const;

export const PREF_DEFAULTS = {
  theme: 'dark', density: 'compact', motion: 'system', autoCollapse: 'true',
  sidebarCollapsed: 'false', lang: 'en-US', defaultSort: 'updated',
  updMode: 'notifyOnly', freq: 'onOpen',
  // Sample lifecycle and update controls are scoped to this session.
  pause: 'true', pre: 'false', backup: 'true', keep: '3'
};
export type PrefKey = keyof typeof PREF_DEFAULTS;
export type PrefValues = Record<PrefKey, string>;

export const NATIVE_PREFS = {
  appearance: ['theme', 'density', 'motion', 'autoCollapse', 'sidebarCollapsed', 'lang', 'defaultSort'],
  updates: ['updMode', 'freq']
} as const satisfies Record<string, PrefKey[]>;
type NativePrefKey = (typeof NATIVE_PREFS)[keyof typeof NATIVE_PREFS][number];
const nativeKeys = new Set<PrefKey>([...NATIVE_PREFS.appearance, ...NATIVE_PREFS.updates]);

export function isNativePref(key: PrefKey): key is NativePrefKey {
  return nativeKeys.has(key);
}

export function visiblePreferences(p: Preferences): Record<NativePrefKey, string> {
  return {
    theme: p.appearance.theme, density: p.appearance.density, motion: p.appearance.reducedMotion,
    autoCollapse: String(p.appearance.collapseNarrowSidebar), lang: p.appearance.locale,
    sidebarCollapsed: String(p.appearance.sidebarCollapsed ?? false),
    defaultSort: p.appearance.discoverSort ?? PREF_DEFAULTS.defaultSort,
    updMode: p.updates.mode, freq: p.updates.frequency
  };
}

export function changedPreference(p: Preferences, key: NativePrefKey, value: string): Preferences {
  const next = { ...visiblePreferences(p), [key]: value };
  return {
    appearance: {
      theme: next.theme as Preferences['appearance']['theme'],
      density: next.density as Preferences['appearance']['density'],
      reducedMotion: next.motion as Preferences['appearance']['reducedMotion'],
      collapseNarrowSidebar: next.autoCollapse === 'true',
      locale: next.lang as Preferences['appearance']['locale'],
      sidebarCollapsed: next.sidebarCollapsed === 'true',
      discoverSort: next.defaultSort as keyof typeof DISCOVER_SORTS
    },
    updates: {
      mode: next.updMode as Preferences['updates']['mode'],
      frequency: next.freq as Preferences['updates']['frequency']
    }
  };
}

/** The desktop never installs without asking, so older choices that would now only notify. */
export const desktopUpdateMode = (mode: string) => (mode === 'disabled' ? 'disabled' : 'notifyOnly');

const WEB_PREFS_KEY = 'bmw.prefs';

function readWebPreferences(): Record<string, unknown> | null {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(WEB_PREFS_KEY) ?? 'null');
    return saved && typeof saved === 'object' && !Array.isArray(saved)
      ? saved as Record<string, unknown>
      : null;
  } catch {
    return null;
  }
}

/** A standalone browser demo still has its own cosmetic preferences. */
export function loadBrowserPreferences(): PrefValues {
  const prefs = { ...PREF_DEFAULTS };
  const saved = readWebPreferences();
  for (const key of nativeKeys) {
    const value = saved?.[key];
    if (typeof value === 'string') prefs[key] = value;
  }
  if (prefs.defaultSort !== 'name') prefs.defaultSort = PREF_DEFAULTS.defaultSort;
  return prefs;
}

export function saveBrowserPreferences(prefs: PrefValues) {
  const browserPrefs = Object.fromEntries(Array.from(nativeKeys, (key) => [key, prefs[key]]));
  localStorage.setItem(WEB_PREFS_KEY, JSON.stringify(browserPrefs));
}

/** Import only choices that older desktop builds stored exclusively in the webview. */
export async function loadNativePreferences(): Promise<PreferenceSnapshot> {
  const snapshot = await api.preferences();
  const legacy = readWebPreferences();
  if (!legacy) return snapshot;

  const appearance = { ...snapshot.preferences.appearance };
  let changed = false;
  if (appearance.sidebarCollapsed === undefined &&
      (legacy.sidebarCollapsed === 'true' || legacy.sidebarCollapsed === 'false')) {
    appearance.sidebarCollapsed = legacy.sidebarCollapsed === 'true';
    changed = true;
  }
  if (appearance.discoverSort === undefined &&
      (legacy.defaultSort === 'updated' || legacy.defaultSort === 'name')) {
    appearance.discoverSort = legacy.defaultSort;
    changed = true;
  }

  const current = changed
    ? await api.setPreferences(snapshot.revision, { ...snapshot.preferences, appearance })
    : snapshot;
  try {
    localStorage.removeItem(WEB_PREFS_KEY);
  } catch {
    // Storage can be blocked. Saved native values take precedence on every startup.
  }
  return current;
}
