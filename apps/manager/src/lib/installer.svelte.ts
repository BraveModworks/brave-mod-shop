// Windows setup and uninstall. The manager binary runs this window when it is
// started as a "-setup" EXE or with --uninstall; the Rust side does the work.
import { Channel, invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { Message } from './i18n.svelte';

export type InstallerMode = 'install' | 'uninstall';
export type TaskState = 'pending' | 'active' | 'done' | 'warn' | 'failed';
type Values = Record<string, string | number>;

interface Info {
  mode: InstallerMode;
  product: string;
  version: string;
  location: string;
  existing: { version: string | null; location: string } | null;
  bytes: number;
  data: string[];
}
interface Progress { task: string; state: 'active' | 'done' | 'failed'; key: Message | null; values: Values; fraction: number }
interface Failure { task: string; key: Message; error: string; rolledBack: boolean }
export interface Task { id: string; label: Message; state: TaskState; detail: Message | null; values: Values; fraction: number }
export interface LogLine { at: Date; label: Message; detail: Message; values: Values; error: string; tone: 'ok' | 'err' }

const INSTALL_TASKS: [string, Message][] = [
  ['check', 'installer.taskCheck'],
  ['copy', 'installer.taskCopy'],
  ['verify', 'installer.taskVerify'],
  ['apply', 'installer.taskApply'],
  ['shortcuts', 'installer.taskShortcuts'],
  ['register', 'installer.taskRegister']
];
const UNINSTALL_TASKS: [string, Message][] = [
  ['check', 'installer.taskCheck'],
  ['shortcuts', 'installer.taskRemoveShortcuts'],
  ['files', 'installer.taskRemoveFiles'],
  ['register', 'installer.taskUnregister'],
  ['data', 'installer.taskRemoveData']
];
export const INSTALL_STEPS: Message[] = ['installer.stepWelcome', 'installer.stepOptions', 'installer.stepInstall', 'installer.stepFinish'];
export const UNINSTALL_STEPS: Message[] = ['installer.stepConfirm', 'installer.stepRemove', 'installer.stepDone'];

function asFailure(e: unknown): Failure {
  if (e && typeof e === 'object' && 'key' in e) return e as Failure;
  return { task: 'check', key: 'installer.unexpected', error: String(e), rolledBack: false };
}

export class Installer {
  mode: InstallerMode;
  info = $state<Info | null>(null);
  step = $state(0);
  location = $state('');
  locationError = $state<Message | null>(null);
  desktop = $state(true);
  launch = $state(true);
  removeData = $state(false);
  tasks = $state<Task[]>([]);
  log = $state<LogLine[]>([]);
  running = $state(false);
  closingAutomatically = $state(false);
  closePrompt = $state<Message | null>(null);
  complete = $state(false);
  failure = $state<Failure | null>(null);
  kept = $state(0);
  seconds = $state(0);

  constructor(mode: InstallerMode) {
    this.mode = mode;
  }

  get steps() { return this.mode === 'install' ? INSTALL_STEPS : UNINSTALL_STEPS; }
  /** The page that shows the running tasks. */
  get runStep() { return this.mode === 'install' ? 2 : 1; }
  get values(): Values { return { product: this.info?.product ?? '', version: this.info?.version ?? '' }; }
  get updating() { return !!this.info?.existing; }
  get progress() {
    if (!this.tasks.length) return 0;
    const done = this.tasks.filter((t) => t.state === 'done').length;
    const active = this.tasks.find((t) => t.state === 'active')?.fraction ?? 0;
    return Math.round(((done + active) / this.tasks.length) * 100);
  }
  get current() { return this.tasks.find((t) => t.state === 'active') ?? null; }

  async load() {
    this.info = await invoke<Info>('installer_info');
    this.location = this.info.location;
  }

  async validate() {
    this.locationError = await invoke<Message | null>('installer_validate', { dir: this.location });
    return !this.locationError;
  }

  async browse() {
    const picked = await invoke<string | null>('installer_browse', { current: this.location });
    if (picked) {
      this.location = picked;
      await this.validate();
    }
  }

  go(step: number) { this.step = step; }

  async next() {
    if (this.mode === 'install' && this.step === 1 && !(await this.validate())) return;
    if (this.step + 1 === this.runStep) {
      this.step = this.runStep;
      await this.run();
    } else {
      this.step += 1;
    }
  }

  async resolveRunning(automatic: boolean, forceClose = false) {
    this.step = this.runStep;
    await this.run(automatic, forceClose);
  }

  async run(closeRunning = false, forceClose = false) {
    if (this.running) return;
    this.closePrompt = null;
    this.closingAutomatically = closeRunning;
    const list = this.mode === 'install' ? INSTALL_TASKS : UNINSTALL_TASKS.filter(([id]) => id !== 'data' || this.removeData);
    this.tasks = list.map(([id, label]) => ({ id, label, state: 'pending', detail: null, values: {}, fraction: 0 }));
    this.failure = null;
    this.complete = false;
    this.running = true;
    const started = performance.now();
    const channel = new Channel<Progress>();
    channel.onmessage = (e) => this.onProgress(e);
    try {
      if (this.mode === 'install') {
        await invoke<string>('installer_install', { dir: this.location, desktop: this.desktop, closeRunning, forceClose, onEvent: channel });
      } else {
        this.kept = await invoke<number>('installer_uninstall', { removeData: this.removeData, onEvent: channel });
      }
      this.complete = true;
    } catch (e) {
      const failure = asFailure(e);
      // A native session can start after setup first offers process termination.
      const needsClosePrompt = !forceClose &&
        ((!closeRunning && failure.key === 'installer.running') || failure.key === 'installer.forceCloseRequired');
      if (this.mode === 'install' && (needsClosePrompt || failure.key === 'installer.nativeBusy')) {
        this.closePrompt = failure.key;
        this.step = 1;
        return;
      }
      this.failure = failure;
      const task = this.tasks.find((t) => t.id === failure.task);
      if (task) Object.assign(task, { state: 'failed', detail: failure.key, values: {} });
      this.log.push({ at: new Date(), label: task?.label ?? 'installer.taskCheck', detail: failure.key, values: {}, error: failure.error, tone: 'err' });
    } finally {
      this.running = false;
      this.closingAutomatically = false;
      this.seconds = Math.max(1, Math.round((performance.now() - started) / 1000));
    }
  }

  private onProgress(e: Progress) {
    this.closingAutomatically = false;
    const task = this.tasks.find((t) => t.id === e.task);
    if (!task) return;
    task.fraction = e.fraction;
    if (e.state === 'done') {
      Object.assign(task, { state: 'done', detail: e.key, values: e.values });
      if (e.key) this.log.push({ at: new Date(), label: task.label, detail: e.key, values: e.values, error: '', tone: 'ok' });
    } else if (e.state === 'active') {
      task.state = 'active';
    }
  }

  /** Install: open the manager when asked, otherwise close. */
  async finish() {
    if (this.mode === 'install' && this.launch) {
      try {
        await invoke('installer_launch');
        return;
      } catch {
        // Fall through and close; the Start menu shortcut still works.
      }
    }
    await getCurrentWindow().close();
  }

  close() { return getCurrentWindow().close(); }
  minimize() { return getCurrentWindow().minimize(); }
}
