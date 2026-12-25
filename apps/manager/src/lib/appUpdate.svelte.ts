// UNFINISHED: app self-update has no backend yet (#53). There is no update feed, no
// signing key and no updater plugin, so this flow runs on the placeholder release below.
// Nothing is downloaded, verified or replaced. The dialog says so and names the issue.
import { app } from './app.svelte';
import { tr, type Message } from './i18n.svelte';
import { copy, type UiCopy } from './ui-copy';

import { version } from '../../package.json';
export const CURRENT_VERSION = version;
/** Placeholder release, shown only as a sample. */
export const SAMPLE_APP_RELEASE = {
  version: '0.3.0', size: '8.4 MB',
  notes: ['appUpdate.notePerformance', 'appUpdate.notePaused', 'appUpdate.noteSearch'] as const
};

export type Phase = 'idle' | 'checking' | 'available' | 'updating' | 'done' | 'rolledBack';
export type StepState = 'pending' | 'active' | 'done' | 'failed';
export type UpdateStep = { id: 'download' | 'verify' | 'apply' | 'reload'; label: Message; state: StepState; detail: UiCopy };

const STEPS: Pick<UpdateStep, 'id' | 'label'>[] = [
  { id: 'download', label: 'appUpdate.download' }, { id: 'verify', label: 'appUpdate.verify' }, { id: 'apply', label: 'appUpdate.apply' }, { id: 'reload', label: 'appUpdate.reload' }
];
const fresh = (): UpdateStep[] => STEPS.map((s) => ({ ...s, state: 'pending', detail: copy('task.waiting') }));
const wait = (ms: number) => new Promise((r) => setTimeout(r, app.prefs.motion === 'always' ? Math.min(ms, 60) : ms));

class AppUpdate {
  open = $state(false);
  phase = $state<Phase>('idle');
  steps = $state<UpdateStep[]>(fresh());
  progress = $state(0);
  /** Sample only: lets reviewers see the rollback path. */
  simulateFailure = $state(false);
  failure = $state<UiCopy | null>(null);

  get active() { return this.steps.find((s) => s.state === 'active') ?? null; }

  async check() {
    this.open = true;
    if (this.phase === 'updating') return;
    this.phase = 'checking';
    await wait(900);
    this.phase = 'available';
  }

  close() { if (this.phase !== 'updating') { this.open = false; if (this.phase !== 'available') this.phase = 'idle'; } }

  #step(id: UpdateStep['id'], state: StepState, detail: UiCopy) {
    const s = this.steps.find((x) => x.id === id)!;
    s.state = state; s.detail = detail;
  }

  async #ramp(from: number, to: number, ms: number) {
    const n = 12;
    for (let i = 1; i <= n; i++) { await wait(ms / n); this.progress = Math.round(from + ((to - from) * i) / n); }
  }

  async start() {
    if (this.phase === 'updating') return;
    this.steps = fresh(); this.progress = 0; this.failure = null;
    this.phase = 'updating';
    this.#step('download', 'active', copy('appUpdate.downloadProgress', { done: 0, size: SAMPLE_APP_RELEASE.size }));
    await this.#ramp(0, 45, 1500);
    this.#step('download', 'done', { literal: SAMPLE_APP_RELEASE.size });
    this.#step('verify', 'active', copy('appUpdate.checkSignature'));
    await this.#ramp(45, 62, 700);
    this.#step('verify', 'done', copy('appUpdate.signatureValid'));
    this.#step('apply', 'active', copy('appUpdate.replacing'));
    await this.#ramp(62, 84, 900);
    if (this.simulateFailure) {
      this.#step('apply', 'failed', copy('appUpdate.locked'));
      this.#step('reload', 'active', copy('appUpdate.restoring', { version: CURRENT_VERSION }));
      await wait(900);
      this.#step('reload', 'done', copy('appUpdate.restored', { version: CURRENT_VERSION }));
      this.failure = copy('appUpdate.failureReason');
      this.phase = 'rolledBack';
      return;
    }
    this.#step('apply', 'done', copy('appUpdate.replaced'));
    this.#step('reload', 'active', copy('appUpdate.reloading'));
    await this.#ramp(84, 100, 600);
    this.#step('reload', 'done', copy('appUpdate.reloaded'));
    this.phase = 'done';
    app.notify(tr('appUpdate.updatedNotice', { version: SAMPLE_APP_RELEASE.version }));
  }
}

export const appUpdate = new AppUpdate();
