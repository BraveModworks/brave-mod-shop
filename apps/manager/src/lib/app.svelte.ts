import { api, bundleSettingCount, errText, braveShort, inTauri, isStoreProblem, type BraveInstall, type Bundle, type PreferenceSnapshot, type Status, type RegularStatus } from './api';
import { SAMPLE_MODS, SAMPLE_INSTALLED, SAMPLE_BRAVE, type CatalogMod, type Status as ModStatus } from './sample';
import { countFields } from './fields';
import { getLocale, tr, type Message } from './i18n.svelte';
import {
  activeMembers, canApply, claim, current, decisionKey, eligible, exactBundles, includesMod,
  loadPolicy, outdated, planChange, recordStep, recoveryCopy, rememberMods, rememberedMods, resumable, review, sameSet, savePolicy,
  type ChangeSet, type Conflict, type Operation, type Progress, type Selection, type Step
} from './braveChanges';
import type { Startup } from './api';
import { lastAppearance } from './appearance';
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
  regular = $state<RegularStatus>({ available: false, phase: 'off', compatibility: 'unavailable', id: null, generation: 0 });
  pending = $state<ChangeSet | null>(null);
  progress = $state<Progress | null>(null);
  startup = $state<Startup | null>(null);
  savingStartup = $state(false);
  #signInHandled = false;
  #confirming: Bundle[] | null = null;
  #policy = $state(loadPolicy());
  #explicit = new Map<string, string>();
  #confirmationTimer?: ReturnType<typeof setTimeout>;
  reviewingRestart = $state(false);
  #regularPolling = false;
  #regularEpoch = 0;
  regularChanging = $state(false);
  runtimeChecking = $state(false);
  #runtimeCheckedBuild = $state<string | null>(null);
  storeError = $state<string | null>(null);
  storeNeedsMigration = $state(false);
  brave = $state<BraveInstall[] | null>(null);
  prefs = $state<PrefValues>(inTauri() ? { ...PREF_DEFAULTS } : loadBrowserPreferences());
  /** False until the saved choices are known, so nothing acts on a default the user changed. */
  prefsLoaded = $state(!inTauri());
  #prefSnapshot: PreferenceSnapshot | null = null;
  #prefWrites: Promise<unknown> = Promise.resolve();
  busy = $state(false);
  paletteOpen = $state(false);
  narrow = $state(typeof window !== 'undefined' && window.innerWidth < 960);
  #narrowExpanded = $state(false);
  toast = $state<{ text: string; err: boolean } | null>(null);
  #toastTimer: ReturnType<typeof setTimeout> | undefined;

  // ---- Placeholder state (sample mods, #49 #50). Lives in memory only. ----
  sample = $state<Record<string, SampleMod>>(inTauri() ? {} : initialSample());
  installing = $state<Record<string, Message>>({});
  loadOrder = $state(['org.example.compact-toolbar', 'org.example.downloads-shelf-classic']);
  conflictReviewed = $state(false);

  async load() {
    if (!inTauri()) {
      this.brave = [];
      return;
    }
    Object.assign(this.prefs, lastAppearance());
    void this.#persistPreferences(async (current) => current);
    const startup = api.startup().catch(() => null);
    await Promise.all([
      api.status().then((store) => {
        this.store = store;
        this.storeError = null;
        this.storeNeedsMigration = false;
      }).catch((error) => {
        this.storeError = errText(error);
        this.storeNeedsMigration = isStoreProblem(error) && error.requiresMigration;
      }),
      api.detectBrave().catch(() => []).then((brave) => (this.brave = brave)),
      this.refreshRegular()
    ]);
    // Last, because opening at sign-in acts on everything above.
    this.startup = await startup;
  }

  async setStartup(enabled: boolean, openBrave: boolean) {
    if (this.savingStartup || !this.startup?.available) return;
    this.savingStartup = true;
    try {
      this.startup = await api.setStartup(enabled, enabled && openBrave);
    } catch (error) {
      this.notify(errText(error), true);
    } finally { this.savingStartup = false; }
  }

  async handleSignIn() {
    const startup = this.startup;
    if (this.#signInHandled || !startup?.atSignIn || !startup.enabled || !startup.openBrave) return;
    if (this.busy || this.runtimeChecking || this.regular.compatibility === 'checking' ||
        (this.regular.compatibility === 'unsupported' && ['waiting', 'checking'].includes(this.regular.runtimeLookup ?? ''))) return;
    this.#signInHandled = true;
    if (startup.browserRunning || this.regularBlocked || this.pending || !this.store || this.store.active || this.store.safeMode) return;
    const saved = rememberedMods(this.store);
    if (saved) {
      this.go({ name: 'installed', id: saved[0].id });
      if (saved.every(mod => this.canStage(mod))) {
        const planned = await this.#plan(saved, false);
        if (planned && sameSet(planned.selected, saved)) await this.applyChanges(true);
      }
      return;
    }
    if (this.regular.compatibility === 'compatible') {
      this.busy = true;
      try { await api.launchStartupBrave(); }
      catch (error) { this.notify(errText(error), true); }
      finally { this.busy = false; }
    } else this.go({ name: 'installed' });
  }

  setNarrow(isNarrow: boolean) {
    if (this.narrow !== isNarrow) {
      this.narrow = isNarrow;
      this.#narrowExpanded = false;
    }
  }

  get sidebarCollapsed() {
    return this.on('sidebarCollapsed') || (this.on('autoCollapse') && this.narrow && !this.#narrowExpanded);
  }

  toggleSidebar() {
    if (this.sidebarCollapsed) {
      if (this.on('sidebarCollapsed')) this.setPref('sidebarCollapsed', 'false');
      if (this.narrow && this.on('autoCollapse')) this.#narrowExpanded = true;
    } else if (this.narrow && this.on('autoCollapse') && this.#narrowExpanded) {
      this.#narrowExpanded = false;
    } else {
      this.setPref('sidebarCollapsed', 'true');
    }
  }

  get regularBusy() { return this.regular.id !== null; }
  get regularBlocked() { return this.regularBusy || this.regular.phase === 'recovery'; }
  get activePreviewId() { return this.regular.id ?? this.store?.active ?? null; }
  get runningMods() { return activeMembers(this.regular, this.store); }
  get selectedMods() { return this.pending?.selected ?? this.runningMods; }
  isActive(mod: Bundle) { return this.store?.active === mod.id || includesMod(this.runningMods, mod); }
  selected(mod: Bundle) { return includesMod(this.selectedMods, mod); }
  get changesValid() { return !!this.pending && canApply(this.pending, this.store, this.regular); }
  get stale() { return !!this.pending && !current(this.pending, this.store, this.regular); }
  get keepActive() { return this.#policy.keep; }
  get hasChoices() { return this.#policy.choices.size > 0; }

  setPolicy(keep: boolean, choices = this.#policy.choices) {
    try {
      savePolicy(keep, choices);
      this.#policy = { keep, choices };
    } catch { this.notify(tr('planner.saveFailed'), true); }
  }
  canStage(mod: Bundle) {
    if (!this.store || this.store.active || this.busy || !this.regular.available || this.stale ||
        !['running', 'off'].includes(this.regular.phase) || this.progress?.outcome === 'pending') return false;
    return this.selected(mod) || (!this.store.safeMode && eligible(mod, this.regular));
  }
  issue(mod: Bundle): Message | undefined {
    const plan = this.pending?.plan;
    const block = plan?.blocked.find(b => b.id === mod.id);
    if (block) return `planner.${block.reason}`;
    if (plan?.conflicts.some(c => c.ids.includes(mod.id))) return 'installed.conflict';
    if (this.pending && includesMod(this.pending.requested, mod) && !this.selected(mod)) return 'planner.paused';
    if (this.regular.available && (!claim(mod) || !eligible(mod, this.regular))) return 'planner.unsupported';
  }

  async #plan(requested: Selection[], usePolicy = true) {
    if (!this.store) return;
    if (!this.pending) this.#explicit.clear();
    const changes = planChange(this.regular, this.store, requested);
    this.pending = changes;
    if (!changes || !requested.length) return;
    const pending = this.pending;
    const choices = usePolicy ? this.#policy.choices : new Map<string, string>();
    try {
      const result = await review(changes, this.store, api.planRegular, choices, usePolicy && this.keepActive, new Map(this.#explicit));
      // A newer toggle or Discard invalidates every reply for this request.
      if (this.pending !== pending) return;
      this.pending = result;
      return result;
    } catch (error) {
      if (this.pending === pending) this.pending = { ...changes, error: errText(error) };
    }
  }

  stage(mod: Bundle, enabled: boolean) {
    if (!this.canStage(mod) || enabled === this.selected(mod)) return;
    const requested = this.pending?.requested ?? this.runningMods;
    // Selecting a paused package explicitly brings the choice back for review.
    if (enabled && includesMod(requested, mod)) return this.reconsider();
    void this.#plan(enabled ? [...requested, mod] : requested.filter(item => item.id !== mod.id));
  }
  stageOff() { if (!this.busy && this.regularBusy) void this.#plan([]); }
  resolve(conflict: Conflict, winner: string, remember: boolean) {
    if (this.busy || !this.pending || !this.store || this.stale || !conflict.ids.includes(winner)) return;
    const key = decisionKey(conflict, this.store);
    this.#explicit.set(key, winner);
    if (remember) this.setPolicy(this.keepActive, new Map(this.#policy.choices).set(key, winner));
    void this.#plan(this.pending.requested);
  }
  reconsider() {
    if (!this.pending || this.stale || this.busy) return;
    this.#explicit.clear();
    void this.#plan(this.pending.requested, false);
  }
  async applyChanges(atSignIn = false) {
    const changes = this.pending;
    if (!changes || !this.store || !this.changesValid) return;
    if (!changes.requested.length) return this.stopRegular();
    const mods = exactBundles(changes.selected, this.store);
    if (mods) await this.#enable(mods, changes.revision, changes.before, atSignIn);
  }
  get resumable() {
    return this.pending || this.progress ? undefined : resumable(this.store, this.regular);
  }
  /** Turn the last confirmed mods back on after Brave was closed. */
  async resume() {
    const mods = this.resumable;
    if (!mods || this.busy) return;
    const planned = await this.#plan(mods, false);
    if (planned && sameSet(planned.selected, mods)) await this.applyChanges();
  }
  #enable(mods: Bundle[], revision: number, before: ChangeSet['before'], atSignIn = false) {
    const [layout, ...companions] = mods;
    return this.restart('enable', report =>
      api.enableRegular(layout, companions.map(({ id, sha256 }) => ({ id, sha256 })), revision, before, report, atSignIn), mods);
  }
  async stopRegular() {
    const { id, generation } = this.regular;
    if (id) await this.restart('disable', report => api.disableRegular({ id, generation }, report));
  }
  async recoverRegular() {
    const { id, generation } = this.regular;
    const recover = (report: (step: Step) => void) => api.recoverRegular({ id, generation }, report);
    // Clearing a session that is already over changes nothing in Brave.
    if (!recoveryCopy(this.regular).restart) return this.runRegular(() => recover(() => {}));
    await this.restart('recover', recover);
  }

  #finishRestart(status: RegularStatus) {
    if (this.progress?.outcome !== 'pending') return;
    const enabling = this.progress.operation === 'enable';
    if (enabling && status.phase === 'starting' && status.id === this.#confirming?.[0].id) {
      // Do not trap the user in a modal if the controller stops replying.
      this.#confirmationTimer ??= setTimeout(() => {
        if (this.progress?.outcome === 'pending') {
          this.progress = { ...this.progress, outcome: 'failed', error: tr('restart.unconfirmed') };
        }
        this.#confirming = null;
        this.#confirmationTimer = undefined;
      }, 90_000);
      return;
    }
    clearTimeout(this.#confirmationTimer);
    this.#confirmationTimer = undefined;
    const ready = enabling
      ? status.phase === 'running' && !!this.#confirming && status.id === this.#confirming[0].id &&
        sameSet(activeMembers(status, this.store), this.#confirming)
      : status.phase === 'off';
    if (ready) {
      rememberMods(this.#confirming);
      this.pending = null;
      this.progress = { ...this.progress, outcome: 'ready' };
    } else {
      this.progress = { ...this.progress, outcome: 'failed', error: tr(status.failure ?? 'native.startFailed') };
    }
    this.#confirming = null;
  }

  private async restart(operation: Operation, run: (report: (step: Step) => void) => Promise<RegularStatus>, mods?: Bundle[]) {
    if (this.busy || this.progress?.outcome === 'pending') return;
    let listening = true;
    const initial: Progress = { operation, name: mods?.map(mod => mod.name).join(' · '), visited: [], outcome: 'pending' };
    const report = (step: Step) => {
      if (!listening) return;
      this.progress = recordStep(this.progress ?? initial, step);
    };
    this.progress = null;
    this.reviewingRestart = true;
    await this.runRegular(async () => {
      try {
        const status = await run(report);
        if (status.cancelled) this.progress = null;
        else {
          this.progress ??= initial;
          this.#confirming = mods ?? null;
          this.#finishRestart(status);
        }
        return status;
      } catch (error) {
        if (this.progress) this.progress = { ...this.progress, outcome: 'failed', error: errText(error) };
        throw error;
      } finally {
        listening = false;
        this.reviewingRestart = false;
      }
    });
  }
  get runtimeChecked() {
    return this.regular.runtimeLookup === 'complete' && this.regular.compatibility === 'compatible'
      && this.#runtimeCheckedBuild !== null && this.#runtimeCheckedBuild === this.regular.installedBuild;
  }

  /** The manager runs on Linux, but no reviewed adapter exists for Brave there. */
  get linux() { return this.regular.platform === 'linux-x64'; }
  get runtimeUnavailableText() { return tr(this.linux ? 'native.platformUnavailable' : 'native.runtimeUnavailable'); }

  get runtimeCompatibilityText() {
    const status = this.regular;
    switch (status.compatibility) {
      case 'checking': return tr('native.buildChecking');
      case 'missing': return tr('native.buildMissing');
      case 'updating': return tr('native.buildUpdating');
      case 'unsupported': {
        const key = status.runtimeLookup === 'failed' ? 'native.buildLookupFailed'
          : status.runtimeLookup === 'checking' ? 'native.buildLookingForRuntime'
          : status.runtimeLookup === 'complete' || status.runtimeLookup === 'disabled' ? 'native.buildUnsupported' : 'native.buildWaiting';
        return tr(key, { build: status.installedBuild ?? '' });
      }
      case 'compatible': return tr('native.buildCompatible', { build: status.installedBuild ?? '' });
      default: return this.runtimeUnavailableText;
    }
  }

  missingRuntimeCapabilities(bundle: Bundle) {
    return this.regular.compatibility === 'compatible'
      ? bundle.capabilities.filter((capability) => !this.regular.capabilities?.includes(capability))
      : [];
  }

  get runtimeStaged() {
    return this.regular.phase === 'off' && this.regular.compatibility === 'compatible'
      && !!this.regular.runtimeUpdateReady;
  }

  chooseRuntimeMod() {
    const mod = this.store?.previews.find((bundle) =>
      claim(bundle) === 'layout' && eligible(bundle, this.regular));
    this.go({ name: 'installed', id: mod?.id });
  }

  get canRestartRuntime() {
    const mods = this.store && exactBundles(this.runningMods, this.store);
    return !this.pending && this.regular.phase === 'running' && !!this.regular.runtimeUpdateReady &&
      !!mods && mods.every(mod => eligible(mod, this.regular));
  }

  restartRuntime() {
    if (!this.canRestartRuntime || !this.store) return;
    const mods = exactBundles(this.runningMods, this.store);
    const { id, generation } = this.regular;
    if (mods) void this.#enable(mods, this.store.revision, { id, generation });
  }

  async checkRuntime() {
    if (this.runtimeChecking || this.busy) return;
    this.runtimeChecking = true;
    this.#runtimeCheckedBuild = null;
    const epoch = this.#regularEpoch;
    try {
      const status = await api.checkRuntimeUpdate();
      if (epoch === this.#regularEpoch) {
        this.#regularEpoch++;
        this.regular = status;
        if (status.compatibility === 'compatible') this.#runtimeCheckedBuild = status.installedBuild ?? null;
      }
    } catch (error) {
      this.notify(errText(error), true);
    } finally {
      this.runtimeChecking = false;
    }
  }

  async refreshRegular() {
    if (this.#regularPolling) return;
    this.#regularPolling = true;
    const epoch = this.#regularEpoch;
    try {
      const status = await api.regularStatus();
      if (epoch === this.#regularEpoch) {
        // Most polls change nothing. Replacing the status would redraw every view that reads it.
        if (JSON.stringify(status) !== JSON.stringify(this.regular)) this.regular = status;
        if (!this.regularChanging && this.#confirming) this.#finishRestart(status);
        if (outdated(this.progress, status)) this.progress = null;
        if (status.runtimeLookup !== 'complete' || status.installedBuild !== this.#runtimeCheckedBuild) {
          this.#runtimeCheckedBuild = null;
        }
      }
    }
    catch { /* Older managers do not expose this command. */ }
    finally { this.#regularPolling = false; }
  }

  async runRegular(f: () => Promise<RegularStatus>) {
    if (this.busy) return;
    this.busy = true;
    this.regularChanging = true;
    this.#regularEpoch++;
    try { this.regular = await f(); }
    catch (e) {
      if (this.progress?.outcome !== 'failed') this.notify(errText(e), true);
      try { this.regular = await api.regularStatus(); }
      catch { /* Preserve the error notification; do not claim a new state. */ }
    }
    finally {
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
  get releaseBrave() {
    const b = this.regular.available
      ? this.regular.installedBuild
      : this.brave?.find((x) => x.channel === 'Release')?.build;
    return b ? { build: b, short: braveShort(b) } : null;
  }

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
      if (s) {
        this.store = s;
        if (s.safeMode) { this.pending = null; rememberMods(null); }
        if (inTauri()) await this.refreshRegular();
        if (done) this.notify(done);
      }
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
        this.prefsLoaded = true;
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
