import './app.css';
import { mount } from 'svelte';
import App from './App.svelte';

const target = document.getElementById('app')!;
// The Rust side sets this only when the binary runs as setup or with --uninstall.
const installer = (window as { __BMW_INSTALLER__?: unknown }).__BMW_INSTALLER__;
if (installer === 'install' || installer === 'uninstall') {
  void import('./lib/views/Installer.svelte').then(({ default: Installer }) => mount(Installer, { target, props: { mode: installer } }));
} else {
  mount(App, { target });
}
