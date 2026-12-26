// Finds newer marketplace releases of installed mods, on request or on the saved schedule.
import { inTauri, type Bundle } from './api';
import { app } from './app.svelte';
import { tr, type Message } from './i18n.svelte';
import { compareSemver, latestRelease, marketplaceError, marketplaceInstall, marketplaceListing } from './marketplace';
import { checkDue, loadLastCheck, saveLastCheck, type FoundUpdate, type LastCheck } from './updateSchedule';

export type ModUpdate = { installed: Bundle; latest: FoundUpdate };

const RETRY_AFTER = 30 * 60_000;
/** Opening Updates again within this time shows the last result instead of asking again. */
const FRESH_FOR = 5 * 60_000;
/** The service or connection is failing: stop asking about the remaining mods. */
const MAX_FAILURES = 3;

class ModUpdates {
  last = $state.raw<LastCheck | null>(inTauri() ? loadLastCheck() : null);
  checking = $state(false);
  updating = $state<string | null>(null);
  error = $state<Message | null>(null);
  #checkedSinceOpen = false;
  #retryAt = 0;

  get automatic() { return app.prefs.updMode !== 'disabled'; }

  /** Compared with what is installed now, so an entry goes away once its mod is updated or removed. */
  get items(): ModUpdate[] {
    const found = this.last?.found ?? [];
    return (app.store?.previews ?? []).flatMap((installed) => {
      const latest = found.find((item) => item.id === installed.id);
      return latest && compareSemver(latest.version, installed.version) > 0 ? [{ installed, latest }] : [];
    });
  }
  get missed() {
    return (app.store?.previews ?? []).filter((mod) => this.last?.missed.includes(mod.id)).length;
  }
  for(id: string) { return this.items.find((item) => item.installed.id === id)?.latest; }

  /** Checks when the saved choices call for it. Runs as the manager opens, then every few minutes. */
  async tick() {
    if (!app.prefsLoaded || !app.store || Date.now() < this.#retryAt) return;
    const choice = { mode: app.prefs.updMode, frequency: app.prefs.freq };
    if (checkDue(choice, this.last, Date.now(), app.releaseBrave?.build ?? null, this.#checkedSinceOpen)) await this.check();
  }

  /** Opening Updates refreshes an old result, unless the user turned checks off. */
  async opened() {
    if (this.automatic && (!this.last || Math.abs(Date.now() - this.last.at) > FRESH_FOR)) await this.check();
  }

  async check() {
    const installed = app.store?.previews;
    if (this.checking || !installed) return;
    this.checking = true;
    this.error = null;
    const found: FoundUpdate[] = [], missed: string[] = [];
    let failure: unknown;
    try {
      for (const mod of installed) {
        if (missed.length >= MAX_FAILURES) { missed.push(mod.id); continue; }
        try {
          const { releases } = await marketplaceListing(mod.id);
          if (!releases) throw 'unavailable';
          const latest = latestRelease(releases);
          if (latest && compareSemver(latest.version, mod.version) > 0) {
            found.push({
              id: mod.id, versionId: latest.id, version: latest.version, size: latest.byte_length ?? null,
              builds: (latest.verified_builds ?? []).map((build) => build.brave).join(', ').slice(0, 200),
              changelog: (latest.changelog ?? '').slice(0, 400)
            });
          }
        } catch (reason) {
          // Local bundles were never published, so there is nothing to compare them with.
          if (reason === 'notFound') continue;
          failure = reason;
          missed.push(mod.id);
        }
      }
      if (missed.length && missed.length === installed.length) throw failure;
      // An update found earlier is still there when its mod couldn't be read this time.
      found.push(...(this.last?.found ?? []).filter((item) => missed.includes(item.id)));
      this.last = { at: Date.now(), brave: app.releaseBrave?.build ?? null, found, missed };
      saveLastCheck(this.last);
      this.#checkedSinceOpen = true;
      this.#retryAt = 0;
    } catch (reason) {
      this.error = marketplaceError(reason);
      this.#retryAt = Date.now() + RETRY_AFTER;
    } finally {
      this.checking = false;
    }
  }

  /** Downloads one update; the manager verifies it and asks before replacing the mod. */
  async install({ installed, latest }: ModUpdate) {
    if (this.updating || app.busy || app.regularBlocked) return;
    this.updating = installed.id;
    await app.run(() => marketplaceInstall(installed.id, latest.versionId), tr('marketplace.installedSuccess', { name: installed.name }));
    this.updating = null;
  }
}

export const modUpdates = new ModUpdates();
