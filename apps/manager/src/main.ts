import './app.css';
import { mount } from 'svelte';
import { setLocale } from '$lib/i18n.svelte';
import { applyAppearance, lastAppearance } from '$lib/appearance';
import { drawShell } from './boot';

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
    const [{ default: Prompt }, locale] = await Promise.all([
      import('./lib/views/Prompt.svelte'), setLocale(request.appearance.locale)
    ]);
    document.documentElement.lang = locale;
    mount(Prompt, { target, props: { request } });
  });
} else {
  const look = lastAppearance();
  const matches = (query: string) => window.matchMedia(query).matches;
  applyAppearance(look, matches('(prefers-color-scheme: light)'), matches('(prefers-reduced-motion: reduce)'));
  // The app's text needs these right away. Asking now loads them alongside it.
  for (const weight of [400, 500, 600]) void document.fonts.load(`${weight} 13px Inter`).catch(() => {});
  drawShell(target, look.sidebarCollapsed === 'true' || (look.autoCollapse !== 'false' && window.innerWidth < 960));
  void Promise.all([import('./App.svelte'), setLocale(look.lang ?? 'en-US').catch(() => {})]).then(([{ default: App }]) => {
    target.replaceChildren();
    mount(App, { target });
  });
}
