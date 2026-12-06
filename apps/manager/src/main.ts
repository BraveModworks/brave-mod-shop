import './app.css';
import { mount } from 'svelte';
import App from './App.svelte';

const target = document.getElementById('app')!;
// The Rust side sets this only when the binary runs as setup or with --uninstall.
const installer = (window as { __BMW_INSTALLER__?: unknown }).__BMW_INSTALLER__;
if (installer === 'install' || installer === 'uninstall') {
  void import('./lib/views/Installer.svelte').then(({ default: Installer }) => mount(Installer, { target, props: { mode: installer } }));
} else if ('__BMW_PROMPT__' in window) {
  // Rust sets this only in the confirmation window it opens over the manager.
  void import('./lib/prompt').then(async ({ readPromptRequest, answerPrompt }) => {
    const request = readPromptRequest((window as { __BMW_PROMPT__?: unknown }).__BMW_PROMPT__);
    if (!request) return answerPrompt(false);
    const { default: Prompt } = await import('./lib/views/Prompt.svelte');
    mount(Prompt, { target, props: { request } });
  });
} else {
  mount(App, { target });
}
