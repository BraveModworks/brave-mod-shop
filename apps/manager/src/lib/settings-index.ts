// Settings pages and every searchable row, shared by Settings search and the command palette.
import { tr, type Message } from './i18n.svelte';

export const PAGES: Record<string, [group: string, title: string, desc: string]> = {
  appearance: ['General', 'Appearance', 'How BraveModworks looks on this PC.'],
  brave: ['General', 'Brave installations', 'Release, Beta and Nightly from standard installation folders.'],
  updates: ['Mods', 'Updates', 'How mod updates are found and installed.'],
  storage: ['Mods', 'Storage and backups', 'Where mods live, how much space they use, and a list of what you have installed.'],
  conflicts: ['Mods', 'Conflicts', 'Choose which mods control each part of Brave.'],
  security: ['Safety', 'Security', 'Package verification and approval for developer previews.'],
  privacy: ['Safety', 'Privacy', 'What leaves this device, and when.'],
  diagnostics: ['Advanced', 'Diagnostics and recovery', 'Preview-store status, local diagnostics, and manager preference recovery.'],
  developer: ['Advanced', 'Developer', 'Options for building and testing your own mods.'],
  about: ['', 'About', 'Version, licenses and where this project lives.']
};

const titles: Record<string, Message> = {
  appearance: 'settings.appearance',
  brave: 'settings.brave',
  updates: 'nav.updates',
  storage: 'settings.storage',
  conflicts: 'settings.conflicts',
  security: 'settings.security',
  privacy: 'settings.privacy',
  diagnostics: 'settings.diagnostics',
  developer: 'settings.developer',
  about: 'settings.about'
};

const groups: Record<string, Message> = {
  General: 'settings.general',
  Mods: 'palette.mods',
  Safety: 'settings.safety',
  Advanced: 'settings.advanced'
};

const rowTitles: Record<string, Message> = {
  installs: 'settings.brave',
  startup: 'startup.manager',
  'open-brave': 'startup.browser',
  updmode: 'settings.updateMode',
  pause: 'settings.pauseBroken',
  pre: 'settings.preRelease',
  freq: 'settings.checkUpdates',
  'marketplace-updates': 'marketplace.serviceStatus',
  location: 'settings.modStorage',
  space: 'settings.spaceUsed',
  cleanup: 'settings.cleanup',
  backup: 'settings.backupBefore',
  export: 'settings.modList',
  order: 'planner.selection',
  newconflict: 'settings.newConflict',
  catalog: 'settings.catalogIndex',
  network: 'settings.deviceData',
  store: 'settings.previewStore',
  safe: 'settings.safeMode',
  version: 'settings.appVersion',
  theme: 'appearance.theme',
  density: 'appearance.density',
  motion: 'appearance.motion',
  autocol: 'appearance.autoCollapse',
  sort: 'appearance.defaultSort',
  lang: 'appearance.language',
  bundle: 'settings.diagnosticsReport',
  'crash-logging': 'settings.crashLogging',
  reset: 'settings.resetPreferences'
};

const descriptions: Record<string, Message> = {
  appearance: 'appearance.description',
  brave: 'settings.braveDescription',
  updates: 'settings.updatesDescription',
  storage: 'settings.storageDescription',
  conflicts: 'settings.conflictsDescription',
  security: 'settings.securityDescription',
  privacy: 'settings.privacyDescription',
  diagnostics: 'settings.diagnosticsDescription',
  developer: 'settings.developerDescription',
  about: 'settings.aboutDescription'
};

export function localizedPage(page: string) {
  const [group, title, desc] = PAGES[page];
  return [
    groups[group] ? tr(groups[group]) : group,
    titles[page] ? tr(titles[page]) : title,
    descriptions[page] ? tr(descriptions[page]) : desc
  ] as const;
}

/** [row id, page, label, extra search words] */
type SearchRow = [string, string, string, string];

// Desktop shows only the choices the manager can act on.
const sampleOnly = new Set(['pause', 'pre', 'backup']);
const marketplaceUpdates: SearchRow = ['marketplace-updates', 'updates', 'Marketplace status', 'check signed mod updates'];

export const ROWS: SearchRow[] = [
  ['theme', 'appearance', 'Theme', 'dark light system mode colors'],
  ['density', 'appearance', 'Density', 'compact comfortable spacing rows'],
  ['motion', 'appearance', 'Reduce motion', 'animation transitions accessibility'],
  ['autocol', 'appearance', 'Collapse the sidebar in narrow windows', 'sidebar navigation'],
  ['sort', 'appearance', 'Default sort in Discover', 'catalog recently updated name'],
  ['lang', 'appearance', 'Language', 'translation locale portuguese english'],
  ['installs', 'brave', 'Brave installations', 'release beta nightly path detect scan'],
  ['updmode', 'updates', 'When a mod update is available', 'automatic install'],
  ['pause', 'updates', 'Pause mods after a Brave update breaks them', 'incompatible'],
  ['pre', 'updates', 'Offer pre-release mod versions', 'beta'],
  ['freq', 'updates', 'Check for updates', 'frequency schedule'],
  ['location', 'storage', 'Mod storage location', 'folder path disk'],
  ['space', 'storage', 'Space used', 'disk size'],
  ['cleanup', 'storage', 'Clean up unused bundles', 'orphan delete free space'],
  ['backup', 'storage', 'Back up before every update', 'rollback versions keep'],
  ['export', 'storage', 'Export or restore your mod list', 'backup restore migrate'],
  ['order', 'conflicts', 'Selected mods', 'conflict theme layout'],
  ['newconflict', 'conflicts', 'When a new conflict appears', 'conflict'],
  ['catalog', 'security', 'Catalog index signature', 'catalog'],
  ['network', 'privacy', 'What leaves this device', 'network data'],
  ['store', 'diagnostics', 'Preview store', 'status health'],
  ['bundle', 'diagnostics', 'Local diagnostics report', 'export json'],
  ['crash-logging', 'diagnostics', 'Local crash logging', 'crash log native runtime'],
  ['safe', 'diagnostics', 'Safe mode', 'recovery disable all'],
  ['reset', 'diagnostics', 'Reset manager preferences', 'defaults appearance updates'],
  ['version', 'about', 'App version', 'about license']
];

export function searchRows(q: string, desktop = false, nativePreview = false, linux = false) {
  const normalize = (value: string) => value.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
  const t = normalize(q.trim());
  if (!t) return [];
  const startup: SearchRow[] = [['startup', 'brave', 'Startup', 'windows sign-in login autostart']];
  if (nativePreview && !linux) startup.push(['open-brave', 'brave', 'Open Brave', 'startup launch sign-in windows']);
  const rows = desktop ? [marketplaceUpdates, ...startup, ...ROWS.filter(([id]) => !sampleOnly.has(id))] : ROWS;
  return rows.filter(([id]) => id !== 'crash-logging' || nativePreview)
    .map((row): typeof row => rowTitles[row[0]] ? [row[0], row[1], tr(rowTitles[row[0]]), row[3]] : row)
    .filter((r) => normalize(`${r[2]} ${r[3]} ${PAGES[r[1]] ? localizedPage(r[1]).join(' ') : ''}`).includes(t));
}
