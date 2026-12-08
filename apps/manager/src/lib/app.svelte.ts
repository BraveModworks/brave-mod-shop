import { api, bundleSettingCount, errText, braveShort, inTauri, isStoreProblem, type BraveInstall, type PreferenceSnapshot, type Status, type RegularStatus } from './api';
import { SAMPLE_MODS, SAMPLE_INSTALLED, SAMPLE_BRAVE, type CatalogMod, type Status as ModStatus } from './sample';
import { countFields } from './fields';
import { observeActivation, type ActivationStep, type NativeActivation } from './nativeActivation';
import { getLocale, tr, type Message } from './i18n.svelte';
import {
  NATIVE_PREFS, PREF_DEFAULTS, changedPreference, isNativePref, loadBrowserPreferences,
  loadNativePreferences, saveBrowserPreferences, visiblePreferences, type PrefKey, type PrefValues
} from './preferences';

export { DISCOVER_SORTS, PREF_DEFAULTS, type PrefKey } from './preferences';

export type Route =
  | { name: 'discover' }
  | { name: 'mod'; id: string }
  | { name: 'installed'; id?: string }
  /** One page per installed mod or preview, opened from Installed. Never listed in Settings. */
  | { name: 'modSettings'; id: string }
  | { name: 'updates' }
  | { name: 'studio' }
  | { name: 'settings'; page?: string };

const ver = (v: string) => v.split('.').map(Number);
const cmp = (a: string, b: string) => { const x = ver(a), y = ver(b); for (let i = 0; i < Math.max(x.length, y.length); i++) { const d = (x[i] ?? 0) - (y[i] ?? 0); if (d) return d; } return 0; };
/** Within the publisher's supported range, against the Brave the sample world assumes. */
export const compatible = (m: CatalogMod) => !m.needsBrave && cmp(m.brave[0], SAMPLE_BRAVE.short) <= 0 && cmp(SAMPLE_BRAVE.short, m.brave[1]) <= 0;

export type SampleMod = {
  status: ModStatus; version: string; prev?: string; update?: string; rolledFrom?: string;
  values: Record<string, unknown>; matchTheme: string[]; forced: boolean;
};
const initialSample = (): Record<string, SampleMod> =>
  Object.fromEntries(SAMPLE_INSTALLED.map((s) => [s.id, { status: s.status, version: s.version, prev: s.prev, update: s.update, values: {}, matchTheme: [], forced: false }]));

class App {
  route = $state<Route>({ name: 'discover' });
  store = $state<Status | null>(null);
  regular = $state<RegularStatus>({ available: false, phase: 'off', id: null });
  #regularPolling = false;
  #regularEpoch = 0;
  regularChanging = $state(false);
  nativeActivation = $state<NativeActivation | null>(null);
  storeError = $state<string | null>(null);
  storeNeedsMigration = $state(false);
  brave = $state<BraveInstall[] | null>(null);
  prefs = $state<PrefValues>(inTauri() ? { ...PREF_DEFAULTS } : loadBrowserPreferences());
  #prefSnapshot: PreferenceSnapshot | null = null;
  #prefWrites: Promise<unknown> = Promise.resolve();
  busy = $state(false);
  paletteOpen = $state(false);
  toast = $state<{ text: string; err: boolean } | null>(null);
  #toastTimer: ReturnType<typeof setTimeout> | undefined;

  // ---- Placeholder state (sample mods, #49 #50). Lives in memory only. ----
  sample = $state<Record<string, SampleMod>>(inTauri() ? {} : initialSample());
  installing = $state<Record<string, Message>>({});
  loadOrder = $state(['org.example.compact-toolbar', 'org.example.downloads-shelf-classic']);
  conflictReviewed = $state(false);

  async load() {
    if (inTauri()) void this.#persistPreferences(async (current) => current);
    try {
      this.store = await api.status();
      this.storeError = null;
      this.storeNeedsMigration = false;
    } catch (error) {
      this.storeError = errText(error);
      this.storeNeedsMigration = isStoreProblem(error) && error.requiresMigration;
    }
    try { this.brave = await api.detectBrave(); } catch { this.brave = []; }
    if (inTauri()) await this.refreshRegular();
  }

  get regularActivating() { return this.nativeActivation?.outcome === 'pending'; }
  get regularBusy() { return this.regular.id !== null; }
  get regularBlocked() { return this.regularBusy || this.regular.phase === 'recovery'; }
  get activePreviewId() { return this.regular.id ?? this.store?.active ?? null; }

  async refreshRegular() {
    if (this.#regularPolling) return;
    this.#regularPolling = true;
    const epoch = this.#regularEpoch;
    try {
      const status = await api.regularStatus();
      if (epoch === this.#regularEpoch) this.#acceptRegular(status);
    }
    catch { /* Older managers do not expose this command. */ }
    finally { this.#regularPolling = false; }
  }

  #acceptRegular(status: RegularStatus) {
    this.regular = status;
    this.nativeActivation = observeActivation(this.nativeActivation, status.phase);
  }

  #reportRegularFailure(error: unknown) {
    const message = errText(error);
    if (this.nativeActivation) {
      this.nativeActivation = { ...this.nativeActivation, outcome: 'failed', error: message };
    } else {
      this.notify(message, true);
    }
  }

  activateRegular(id: string, sha256: string, revision: number) {
    return this.runRegular((progress) => api.enableRegular(id, sha256, revision, progress), true);
  }

  async runRegular(f: (progress: (step: ActivationStep) => void) => Promise<RegularStatus>, activating = false) {
    if (this.busy || this.regularActivating) return;
    this.busy = true;
    this.regularChanging = !activating;
    this.nativeActivation = null;
    const epoch = ++this.#regularEpoch;
    let receivingProgress = true;
    const progress = (step: ActivationStep) => {
      if (!receivingProgress || epoch !== this.#regularEpoch) return;
      this.nativeActivation = {
        step,
        restoring: step === 'restoring' || this.nativeActivation?.restoring === true,
        outcome: 'pending'
      };
    };
    try { this.#acceptRegular(await f(progress)); }
    catch (e) {
      receivingProgress = false;
      this.#reportRegularFailure(e);
      try { this.#acceptRegular(await api.regularStatus()); }
      catch { /* Preserve the failure; the last known session status may be stale. */ }
    }
    finally {
      receivingProgress = false;
      this.regularChanging = false;
      this.busy = false;
    }
  }

  async migratePreviewStore() {
    const status = await this.run(api.migratePreviewStore, tr('installed.upgraded'));
    if (status) {
      this.storeError = null;
      this.storeNeedsMigration = false;
    }
  }

  go(r: Route) { this.route = r; this.paletteOpen = false; }
  mod(id: string) { return SAMPLE_MODS.find((m) => m.id === id); }
  preview(id: string) { return this.store?.previews.find((p) => p.id === id); }
  get releaseBrave() { const b = this.brave?.find((x) => x.channel === 'Release')?.build; return b ? { build: b, short: braveShort(b) } : null; }

  notify(text: string, err = false) {
    this.toast = { text, err };
    clearTimeout(this.#toastTimer);
    this.#toastTimer = setTimeout(() => (this.toast = null), err ? 6000 : 3500);
  }

  /** Runs one store command; the backend returns the new store status. */
  async run(f: () => Promise<Status | null>, done?: string) {
    this.busy = true;
    try {
      const s = await f();
      if (s) { this.store = s; if (inTauri()) await this.refreshRegular(); if (done) this.notify(done); }
      return s;
    } catch (e) {
      this.notify(errText(e), true);
    } finally {
      this.busy = false;
    }
  }

  #persistPreferences(
    commit: (current: PreferenceSnapshot) => Promise<PreferenceSnapshot>
  ): Promise<boolean> {
    const write = this.#prefWrites.then(async () => {
      try {
        const current = this.#prefSnapshot ?? await loadNativePreferences();
        const saved = await commit(current);
        this.#prefSnapshot = saved;
        Object.assign(this.prefs, visiblePreferences(saved.preferences));
        return true;
      } catch (e) {
        this.#prefSnapshot = null;
        this.notify(errText(e), true);
        return false;
      }
    });
    this.#prefWrites = write;
    return write;
  }

  setPref(key: PrefKey, value: string) {
    if (inTauri() && isNativePref(key)) {
      void this.#persistPreferences((current) =>
        api.setPreferences(current.revision, changedPreference(current.preferences, key, value))
      );
    } else {
      this.prefs[key] = value;
      if (isNativePref(key)) saveBrowserPreferences(this.prefs);
    }
  }
  /** Settles once every queued manager preference write has been answered. Never rejects. */
  flushPrefs() { return this.#prefWrites; }
  async resetPrefs(keys: PrefKey[]) {
    if (!inTauri()) {
      for (const key of keys) this.setPref(key, PREF_DEFAULTS[key]);
      return;
    }
    const groups = (['appearance', 'updates'] as const).filter((group) =>
      NATIVE_PREFS[group].some((key) => keys.includes(key))
    );
    for (const group of groups) {
      if (!await this.#persistPreferences((current) => api.resetPreferences(current.revision, group))) return;
    }
    for (const key of keys) {
      if (!isNativePref(key)) this.prefs[key] = PREF_DEFAULTS[key];
    }
  }

  resetAllPreferences(confirmation: string): Promise<boolean> {
    return this.#persistPreferences((current) => api.resetPreferences(current.revision, 'all', confirmation));
  }

  on(key: PrefKey) { return this.prefs[key] === 'true'; }

  // ---- Sample actions: local only, clearly labeled in the UI. ----
  /** Simulated install/update/rollback. Nothing is downloaded or applied to Brave (#49). */
  sampleRun(id: string, label: Message, apply: (m: SampleMod | undefined) => SampleMod | null, done: () => string) {
    if (inTauri() || this.installing[id]) return;
    this.installing[id] = label;
    setTimeout(() => {
      const next = apply(this.sample[id]);
      if (next) this.sample[id] = next; else delete this.sample[id];
      delete this.installing[id];
      this.notify(done());
    }, this.prefs.motion === 'always' ? 300 : 1400);
  }
  sampleInstall(id: string) {
    const m = this.mod(id)!;
    this.sampleRun(id, 'sample.installing', () => ({ status: 'active', version: m.version, values: {}, matchTheme: [], forced: false }), () => tr('sample.installedNotice', { name: m.name }));
  }
  sampleUpdate(id: string) {
    const m = this.mod(id)!;
    this.sampleRun(id, 'sample.updating', (s) => (s ? { ...s, prev: s.version, version: s.update ?? m.version, update: undefined, rolledFrom: undefined, status: s.status === 'incompat' ? 'active' : s.status } : null), () => tr('sample.updatedNotice', { name: m.name }));
  }
  sampleRollback(id: string) {
    const m = this.mod(id)!;
    this.sampleRun(id, 'sample.rollingBack', (s) => s && s.prev ? { ...s, rolledFrom: s.version, version: s.prev, prev: undefined, status: s.status === 'failed' ? 'active' : s.status } : s ?? null, () => tr('sample.rolledBackNotice', { name: m.name }));
  }
  sampleUndoRollback(id: string) {
    const m = this.mod(id)!;
    this.sampleRun(id, 'sample.restoring', (s) => s && s.rolledFrom ? { ...s, prev: s.version, version: s.rolledFrom, rolledFrom: undefined } : s ?? null, () => tr('sample.restoredNotice', { name: m.name }));
  }
  sampleUninstall(id: string) {
    const m = this.mod(id)!;
    this.sampleRun(id, 'sample.uninstalling', () => null, () => tr('sample.uninstalledNotice', { name: m.name }));
  }

  get installedCount() { return (this.store?.previews.length ?? 0) + Object.keys(this.sample).length; }
  get updatesCount() { return Object.values(this.sample).filter((s) => s.update).length; }
  /** Installed mods and previews that declare settings, for the command palette. */
  get withSettings() {
    return [
      ...(this.store?.previews.filter((p) => bundleSettingCount(p) > 0).map((p) => ({ id: p.id, name: p.name })) ?? []),
      ...SAMPLE_INSTALLED.filter((s) => this.sample[s.id] && countFields(s.groups) > 0).map((s) => ({ id: s.id, name: this.mod(s.id)?.name ?? s.id }))
    ];
  }
}

export const app = new App();

export function ago(d: number) {
  const formatter = new Intl.RelativeTimeFormat(getLocale(), { numeric: 'auto' });
  if (d < 7) return formatter.format(-d, 'day');
  if (d < 30) return formatter.format(-Math.floor(d / 7), 'week');
  return formatter.format(-Math.floor(d / 30), 'month');
}
