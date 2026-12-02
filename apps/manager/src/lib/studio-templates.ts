import type { ProjectKind } from './api';
import { tr, type Message } from './i18n.svelte';

type Template = { name: Message; hint: Message; rect: [number, number, number, number]; kind: ProjectKind };
const TEMPLATES: Template[] = [
  { kind: 'tab-strip', name: 'studio.template.tabs', hint: 'studio.template.tabsHint', rect: [3, 5, 60, 12] },
  { kind: 'toolbar', name: 'studio.template.toolbar', hint: 'studio.template.toolbarHint', rect: [0, 0, 100, 22] },
  { kind: 'theme', name: 'appearance.theme', hint: 'studio.template.themeHint', rect: [0, 0, 100, 100] },
  { kind: 'commands', name: 'studio.template.commands', hint: 'studio.template.commandsHint', rect: [76, 5, 20, 12] },
  { kind: 'sidebar', name: 'studio.template.sidebar', hint: 'studio.template.sidebarHint', rect: [76, 22, 24, 78] },
  { kind: 'file-chooser', name: 'studio.template.chooser', hint: 'studio.template.chooserHint', rect: [24, 30, 52, 44] }
];

export function localizedTemplates() {
  return TEMPLATES.map(t => ({ ...t, name: tr(t.name), hint: tr(t.hint) }));
}
