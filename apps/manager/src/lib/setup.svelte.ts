// First-run setup. Every task runs a real manager command; nothing here is simulated.
// The NSIS installer copies the app; this wizard checks the store and Brave and saves
// the user's choices before the main window opens for the first time.
import { api, braveShort, bytes, errText, inTauri, type BraveInstall, type Usage } from './api';
import { app } from './app.svelte';
import { tr, type Message } from './i18n.svelte';
import { copy, type UiCopy } from './ui-copy';

const SETUP_KEY = 'bmw.setup';
/** Bump when setup gains a step every existing install should see once. */
const SETUP_VERSION = 1;

export const SETUP_STEPS = ['setup.welcome', 'setup.braveCheck', 'setup.options', 'setup.setUp', 'setup.finish'] as const;

export type TaskState = 'pending' | 'active' | 'done' | 'warn' | 'failed';
export type SetupTask = { id: 'store' | 'brave' | 'storage' | 'prefs'; label: Message; state: TaskState; detail: UiCopy };
export type LogLine = { at: number; label: Message; detail: UiCopy; tone: 'ok' | 'warn' | 'err' };

const TASKS: Pick<SetupTask, 'id' | 'label'>[] = [
  { id: 'store', label: 'setup.taskStore' },
  { id: 'brave', label: 'setup.taskBrave' },
  { id: 'storage', label: 'setup.taskStorage' },
  { id: 'prefs', label: 'setup.taskPrefs' }
];
const fresh = (): SetupTask[] => TASKS.map((t) => ({ ...t, state: 'pending', detail: copy('task.waiting') }));

const finished = () => {
  try { return Number(localStorage.getItem(SETUP_KEY)) >= SETUP_VERSION; } catch { return false; }
};

/** Keeps each task on screen long enough to read, unless the user reduces motion. */
const pace = () => new Promise((r) => setTimeout(r, app.prefs.motion === 'always' ? 0 : 420));

class Setup {
  /** Only inside the desktop app: a plain browser (vite dev) has no manager commands. */
  open = $state(inTauri() && !finished());
  step = $state(0);
  brave = $state<BraveInstall[] | null>(null);
  detecting = $state(false);
  tasks = $state<SetupTask[]>(fresh());
  log = $state<LogLine[]>([]);
  usage = $state<Usage | null>(null);
  running = $state(false);
  seconds = $state(0);

  get release() { return this.brave?.find((b) => b.channel === 'Release' && b.build) ?? null; }
  get progress() {
    const n = this.tasks.length;
    const settled = this.tasks.filter((t) => t.state === 'done' || t.state === 'warn').length;
    const active = this.tasks.some((t) => t.state === 'active') ? 0.5 : 0;
    return Math.round(((settled + active) / n) * 100);
  }
  get complete() { return this.tasks.every((t) => t.state === 'done' || t.state === 'warn'); }
  get failed() { return this.tasks.find((t) => t.state === 'failed') ?? null; }
  get current() { return this.tasks.find((t) => t.state === 'active') ?? null; }

  go(step: number) { this.step = Math.max(0, Math.min(SETUP_STEPS.length - 1, step)); }

  async detect() {
    if (!inTauri()) {
      this.brave = [];
      return;
    }
    this.detecting = true;
    try { this.brave = await api.detectBrave(); app.brave = this.brave; }
    catch (e) { this.brave = []; app.notify(errText(e), true); }
    this.detecting = false;
  }

  #set(id: SetupTask['id'], state: TaskState, detail: UiCopy) {
    const t = this.tasks.find((x) => x.id === id)!;
    t.state = state; t.detail = detail;
    if (state !== 'active') this.log.push({ at: Date.now(), label: t.label, detail, tone: state === 'done' ? 'ok' : state === 'warn' ? 'warn' : 'err' });
  }

  async #task(id: SetupTask['id']): Promise<[TaskState, UiCopy]> {
    switch (id) {
      case 'store': {
        const s = await api.status();
        app.store = s; app.storeError = null;
        return ['done', copy('setup.storeDetail', { revision: s.revision, count: s.previews.length, safe: s.safeMode ? 'on' : 'off' })];
      }
      case 'brave': {
        const found = await api.detectBrave();
        this.brave = found; app.brave = found;
        const r = found.find((b) => b.channel === 'Release' && b.build);
        if (r?.build) return ['done', copy('setup.braveDetail', { build: r.build, short: braveShort(r.build) })];
        const others = found.filter((b) => b.channel !== 'Release' && b.build);
        return others.length ? ['warn', copy('setup.otherFound', { channels: others.map(b => b.channel).join(', ') })] : ['warn', copy(app.linux ? 'setup.braveMissing' : 'setup.braveMissingDetail')];
      }
      case 'storage': {
        const u = await api.usage();
        this.usage = u;
        return ['done', copy('setup.storageDetail', { size: bytes(u.bytes), count: u.files })];
      }
      case 'prefs': {
        const want = { theme: app.prefs.theme, updMode: app.prefs.updMode, freq: app.prefs.freq };
        await app.flushPrefs();
        // A refused write reloads what the manager holds, so a mismatch means it wasn't saved.
        const lost = (Object.keys(want) as (keyof typeof want)[]).filter((k) => app.prefs[k] !== want[k]);
        if (lost.length) throw new Error(tr('setup.prefsRefused'));
        return ['done', copy('setup.prefsStored')];
      }
    }
  }

  /** Runs every task that hasn't finished, in order; stops at the first failure. */
  async run() {
    if (this.running) return;
    this.running = true;
    this.go(3);
    const start = performance.now() - this.seconds * 1000;
    for (const t of this.tasks) {
      if (t.state === 'done' || t.state === 'warn') continue;
      this.#set(t.id, 'active', copy('task.active'));
      try {
        const [[state, detail]] = await Promise.all([this.#task(t.id), pace()]);
        this.#set(t.id, state, detail);
      } catch (e) {
        this.#set(t.id, 'failed', { literal: errText(e) });
        break;
      }
    }
    this.seconds = Math.max(1, Math.round((performance.now() - start) / 1000));
    this.running = false;
  }

  finish() {
    try { localStorage.setItem(SETUP_KEY, String(SETUP_VERSION)); } catch { /* setup shows again next time */ }
    this.open = false;
    app.go({ name: 'discover' });
  }

  /** Settings › About › Run setup again. */
  restart() {
    this.tasks = fresh(); this.log = []; this.seconds = 0; this.step = 0;
    this.open = true;
  }
}

export const setup = new Setup();
