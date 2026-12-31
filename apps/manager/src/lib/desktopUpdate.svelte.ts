import { version } from '../../package.json';
import { invoke } from '@tauri-apps/api/core';
import { tr, type Message } from './i18n.svelte';

type UpdateStatus = { current: string; enabled: boolean; version: string | null; manual: boolean };
class DesktopUpdate {
  status = $state<UpdateStatus | null>(null);
  busy = $state(false);
  message = $state<Message | null>(null);
  async check() {
    if (this.busy) return;
    this.busy = true; this.message = null;
    try {
      this.status = await invoke<UpdateStatus>('check_manager_update');
      if (!this.status.enabled) this.message = 'appUpdate.desktopUnavailable';
      else if (!this.status.version) this.message = 'appUpdate.desktopCurrent';
    } catch { this.status = null; this.message = 'appUpdate.checkFailed'; }
    finally { this.busy = false; }
  }
  async install() {
    if (this.busy || !this.status?.version) return;
    this.busy = true; this.message = null;
    try { await invoke('install_manager_update', { version: this.status.version }); }
    catch (e) {
      const key = String(e);
      this.message = key === 'native.recovery' || key === 'native.busy' ? key : 'appUpdate.failed';
    } finally { this.busy = false; }
  }
  get current() { return this.status?.current ?? version; }
  /** Packages are replaced by the system's package manager, everything else in place. */
  get action() { return tr(this.busy ? 'appUpdate.download' : this.status?.manual ? 'appUpdate.openPage' : 'appUpdate.now'); }
  get text() { return this.message ? tr(this.message) : ''; }
}
export const desktopUpdate = new DesktopUpdate();
