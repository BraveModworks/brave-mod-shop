// UNFINISHED: placeholder data for every surface whose backend doesn't exist yet.
// Each surface that reads from here says so in the UI and names its tracking issue.
// Shapes follow docs/mod-listing.md: author claims are separate from publisher
// verification, and requested capabilities from approved ones. No download counts or
// verified badges: those must never be fabricated.
import type { FieldGroup } from './fields';
import sampleSettings from './sample-settings.json';

export const ISSUES = { catalog: 47, lifecycle: 49, updates: 50, settings: 51, studio: 52, service: 53, l10n: 54 } as const;
export type IssueKey = keyof typeof ISSUES;

/** The Brave version the sample world assumes. Real detection lives in Settings › Brave installations. */
export const SAMPLE_BRAVE = { short: '1.85', build: '1.85.112' };

/** Which part of Brave a mod changes, by thumbnail region. */
export const WHERE: Record<string, string> = {
  vtabs: 'vertical tab strip', tabs: 'tab strip', toolbar: 'toolbar', address: 'address bar', ntp: 'new tab page',
  sidebar: 'sidebar', downloads: 'downloads bar', shields: 'Shields button', reader: 'reading view'
};

export const CATEGORIES = { tabs: 'Tabs', toolbar: 'Toolbar', appearance: 'Appearance', productivity: 'Productivity', accessibility: 'Accessibility', other: 'Other' } as const;
export type Category = keyof typeof CATEGORIES;

export type Level = 'Standard' | 'Sensitive' | 'High risk';
export type Capability = { id: string; label: string; level: Level; note?: string };
export type Author = { name: string; role: 'author' | 'maintainer' | 'contributor'; github?: string };
export type Release = { version: string; date: string; notes: string[] };
export type VersionRow = { version: string; date: string; brave: string; size: string; works: boolean };
export type Shot = { label: string; rect: [number, number, number, number] };

export type CatalogMod = {
  id: string; name: string; authors: Author[]; category: Category; tags: string[];
  summary: string; description: string; region: string; tint: string;
  version: string; updatedDaysAgo: number;
  brave: [string, string]; needsBrave?: string; testedBuilds: string[];
  capabilities: Capability[]; dataUse: string; license: string; repository: string; size: string;
  /** Catalog-owned: no publisher is verified until signed publisher identity exists (#8, #9). */
  publisherVerified: false;
  changes?: string[]; doesnt?: string[]; changelog?: Release[]; versions?: VersionRow[]; shots?: Shot[];
  requires?: { name: string; detail: string; state: string }[]; interactions?: { name: string; detail: string; state: string }[];
};

const tabs: Capability = { id: 'ui.layout.tabs', label: 'Change the tab strip layout', level: 'Standard' };
const local: Capability = { id: 'settings.local', label: 'Store its own settings', level: 'Standard' };
const toolbar: Capability = { id: 'ui.layout.toolbar', label: 'Change toolbar spacing', level: 'Standard' };
const theme: Capability = { id: 'ui.theme', label: 'Set browser frame colors', level: 'Standard' };
const command: Capability = { id: 'ui.command', label: 'Add buttons that run Brave commands', level: 'Sensitive', note: 'Can trigger built-in browser commands from its buttons.' };
const sidebar: Capability = { id: 'ui.sidebar', label: 'Add a panel to the sidebar', level: 'Standard' };
const author = (name: string, github?: string): Author[] => [{ name, role: 'author', github }];
const noData = 'Reads no web pages and has no network access. Settings stay on this device.';

export const SAMPLE_MODS: CatalogMod[] = [
  {
    id: 'org.example.vertical-tab-tree', name: 'Vertical Tab Tree', authors: [...author('kestrel', 'kestrel-dev'), { name: 'lyra_d', role: 'contributor' }], category: 'tabs', tags: ['vertical-tabs', 'tree'],
    summary: 'Nest tabs into a collapsible tree inside the vertical tab strip.',
    description: 'Vertical Tab Tree turns Brave’s vertical tab strip into a tree. A tab you open from a page appears under it, indented. Collapse a branch to hide it, drag a parent to move the whole branch, and middle-click a parent to close the branch.',
    region: 'vtabs', tint: '#2E3B48', version: '3.2.0', updatedDaysAgo: 4, brave: ['1.83', '1.85'], testedBuilds: ['141.1.85.112', '140.1.84.98'],
    capabilities: [tabs, local], dataUse: noData, license: 'MIT', repository: 'kestrel-dev/vertical-tab-tree', size: '84 KB', publisherVerified: false,
    changes: ['Tab strip layout: indentation, tree lines and collapse arrows', 'Tab context menu: adds Collapse branch and Move branch to new window'],
    doesnt: ['Read or change the web pages you visit', 'Send data anywhere: it has no network capability'],
    changelog: [
      { version: '3.2.0', date: 'Nov 22, 2026', notes: ['Dragging a collapsed branch now moves every tab inside it.', 'New setting: indent width, from 8 to 20 px.', 'Fixed tree lines drawing over pinned tabs in Brave 1.85.'] },
      { version: '3.1.4', date: 'Oct 30, 2026', notes: ['Marked compatible with Brave 1.85.', 'Fixed a crash when closing the last tab of a branch.'] },
      { version: '3.1.0', date: 'Oct 2, 2026', notes: ['Middle-click a parent tab to close its branch.'] }
    ],
    versions: [
      { version: '3.2.0', date: 'Nov 22, 2026', brave: '1.83 – 1.85', size: '84 KB', works: true },
      { version: '3.1.4', date: 'Oct 30, 2026', brave: '1.82 – 1.85', size: '81 KB', works: true },
      { version: '3.1.0', date: 'Oct 2, 2026', brave: '1.82 – 1.84', size: '80 KB', works: false },
      { version: '3.0.0', date: 'Aug 19, 2026', brave: '1.80 – 1.83', size: '76 KB', works: false },
      { version: '2.6.2', date: 'Jun 5, 2026', brave: '1.78 – 1.81', size: '64 KB', works: false }
    ],
    shots: [
      { label: 'Tree in the vertical tab strip', rect: [0, 12, 22, 88] },
      { label: 'Collapsed branches', rect: [1, 14, 20, 26] },
      { label: 'Dragging a branch', rect: [1, 39, 20, 20] },
      { label: 'Tab context menu', rect: [26, 20, 30, 34] }
    ],
    requires: [
      { name: 'Vertical tabs', detail: 'Brave setting · Appearance › Tabs', state: 'Turn it on in Brave' },
      { name: 'tab-tree-core 1.2 or later', detail: 'Library mod by kestrel · installed with this mod · 12 KB', state: 'Bundled' }
    ],
    interactions: [
      { name: 'Pinned Tab Groups', detail: 'Conflicts before 2.2.', state: 'No conflict from 2.2' },
      { name: 'Tab Hover Peek', detail: 'Both change hover cards. Tab Hover Peek’s cards take priority.', state: 'Overlap' }
    ]
  },
  { id: 'org.example.compact-toolbar', name: 'Compact Toolbar', authors: author('fernwood'), category: 'toolbar', tags: ['spacing'], summary: 'Tightens toolbar padding and folds extension icons into one menu.', description: 'Reduces toolbar height and padding, and folds extension icons into a single menu button.', region: 'toolbar', tint: '#3A3346', version: '1.8.2', updatedDaysAgo: 12, brave: ['1.82', '1.85'], testedBuilds: ['141.1.85.112'], capabilities: [toolbar, local], dataUse: noData, license: 'Apache-2.0', repository: 'fernwood/compact-toolbar', size: '22 KB', publisherVerified: false },
  { id: 'org.example.quiet-new-tab', name: 'Quiet New Tab', authors: author('m.okafor'), category: 'productivity', tags: ['new-tab', 'clock'], summary: 'A minimal new tab page: a clock, your search engine, nothing else.', description: 'Replaces the new tab page with a clock, your search engine and a few quick links.', region: 'ntp', tint: '#2C433B', version: '2.0.1', updatedDaysAgo: 2, brave: ['1.84', '1.85'], testedBuilds: ['141.1.85.112'], capabilities: [local], dataUse: 'Stores an image you choose in its own folder. No network access.', license: 'MIT', repository: 'mokafor/quiet-new-tab', size: '31 KB', publisherVerified: false },
  { id: 'org.example.tab-hover-peek', name: 'Tab Hover Peek', authors: author('kestrel', 'kestrel-dev'), category: 'tabs', tags: ['hover-cards'], summary: 'Larger hover cards with the page title, site and memory use.', description: 'Shows bigger hover cards with the page title, site and the tab’s memory use.', region: 'tabs', tint: '#463A2E', version: '1.4.0', updatedDaysAgo: 21, brave: ['1.80', '1.84'], testedBuilds: ['140.1.84.98'], capabilities: [tabs], dataUse: noData, license: 'MIT', repository: 'kestrel-dev/tab-hover-peek', size: '18 KB', publisherVerified: false },
  { id: 'org.example.downloads-shelf-classic', name: 'Downloads Shelf Classic', authors: author('retro.ui'), category: 'toolbar', tags: ['downloads'], summary: 'Brings back a bottom downloads bar instead of the toolbar bubble.', description: 'Shows downloads in a bar along the bottom of the window, instead of the toolbar bubble.', region: 'downloads', tint: '#3B3B42', version: '0.9.6', updatedDaysAgo: 35, brave: ['1.81', '1.85'], testedBuilds: ['141.1.85.112'], capabilities: [toolbar], dataUse: noData, license: 'GPL-3.0-only', repository: 'retro-ui/downloads-shelf', size: '27 KB', publisherVerified: false },
  { id: 'org.example.shields-counter-badge', name: 'Shields Counter Badge', authors: author('ondrej.v'), category: 'other', tags: ['shields', 'privacy'], summary: 'Shows the blocked-request count on the Shields button at all times.', description: 'Keeps the Shields blocked-request count visible on the toolbar button.', region: 'shields', tint: '#4A3030', version: '1.1.3', updatedDaysAgo: 1, brave: ['1.83', '1.85'], testedBuilds: ['141.1.85.112'], capabilities: [toolbar, local], dataUse: noData, license: 'MIT', repository: 'ondrejv/shields-badge', size: '9 KB', publisherVerified: false },
  { id: 'org.example.muted-toolbar-theme', name: 'Muted Toolbar Theme', authors: author('fernwood'), category: 'appearance', tags: ['theme'], summary: 'Desaturated toolbar colors that follow your Windows accent color.', description: 'Desaturates the toolbar and tab strip, and follows your Windows accent color.', region: 'toolbar', tint: '#34404A', version: '4.1.0', updatedDaysAgo: 9, brave: ['1.82', '1.85'], testedBuilds: ['141.1.85.112'], capabilities: [theme], dataUse: noData, license: 'MIT', repository: 'fernwood/muted-theme', size: '6 KB', publisherVerified: false },
  { id: 'org.example.address-bar-focus', name: 'Address Bar Focus', authors: author('lumen.labs'), category: 'toolbar', tags: ['focus'], summary: 'Dims the rest of the window while you type in the address bar.', description: 'Dims everything except the address bar while you type, and shows suggestions in one focused column. Press Esc and the window comes back.', region: 'address', tint: '#2F3D45', version: '0.6.0', updatedDaysAgo: 6, brave: ['1.83', '1.85'], testedBuilds: ['141.1.85.112'], capabilities: [toolbar], dataUse: noData, license: 'MPL-2.0', repository: 'lumen-labs/address-focus', size: '14 KB', publisherVerified: false },
  { id: 'org.example.pinned-tab-groups', name: 'Pinned Tab Groups', authors: author('nightjar'), category: 'tabs', tags: ['tab-groups'], summary: 'Keeps a tab group pinned across windows and restarts.', description: 'Pins a tab group so it appears in every window and survives restarts.', region: 'tabs', tint: '#3E3A2C', version: '2.3.0', updatedDaysAgo: 17, brave: ['1.82', '1.85'], testedBuilds: ['141.1.85.112'], capabilities: [tabs, local], dataUse: noData, license: 'MIT', repository: 'nightjar/pinned-groups', size: '19 KB', publisherVerified: false },
  { id: 'org.example.sidebar-notes', name: 'Sidebar Notes', authors: author('tidepool'), category: 'productivity', tags: ['notes', 'sidebar'], summary: 'A plain-text scratchpad that lives in the Brave sidebar.', description: 'Adds a plain-text scratchpad panel to the Brave sidebar.', region: 'sidebar', tint: '#2E3A30', version: '1.0.0', updatedDaysAgo: 3, brave: ['1.86', '1.86'], needsBrave: '1.86', testedBuilds: [], capabilities: [sidebar], dataUse: 'Stores your notes in its own folder. No network access.', license: 'MIT', repository: 'tidepool/sidebar-notes', size: '11 KB', publisherVerified: false },
  { id: 'org.example.high-contrast-chrome', name: 'High-contrast Chrome', authors: [...author('a11y.collective'), { name: 'mira.s', role: 'maintainer' }], category: 'accessibility', tags: ['contrast', 'focus'], summary: 'Raises tabs, menus and the toolbar to WCAG AAA contrast.', description: 'Raises the contrast of tabs, menus, the toolbar and focus rings to WCAG AAA, and makes keyboard focus visible everywhere in the browser frame.', region: 'toolbar', tint: '#2A2A30', version: '1.2.0', updatedDaysAgo: 28, brave: ['1.80', '1.85'], testedBuilds: ['141.1.85.112', '140.1.84.98'], capabilities: [theme], dataUse: noData, license: 'MIT', repository: 'a11y-collective/high-contrast', size: '8 KB', publisherVerified: false },
  { id: 'org.example.reader-typography', name: 'Reader Typography', authors: author('paperkite'), category: 'accessibility', tags: ['speedreader', 'fonts'], summary: 'Pick the font, line length and spacing used by Speedreader.', description: 'Lets you choose the font, line length and spacing Speedreader uses.', region: 'reader', tint: '#3F3631', version: '0.3.1', updatedDaysAgo: 8, brave: ['1.82', '1.84'], testedBuilds: ['140.1.84.98'], capabilities: [local], dataUse: noData, license: 'MIT', repository: 'paperkite/reader-type', size: '14 KB', publisherVerified: false }
];

export const FEATURED = ['org.example.high-contrast-chrome', 'org.example.address-bar-focus', 'org.example.vertical-tab-tree'];

// ---- Installed (sample) -------------------------------------------------------------
export type Status = 'active' | 'disabled' | 'incompat' | 'failed';
export type InstalledSample = { id: string; version: string; prev?: string; update?: string; status: Status; conflict?: string; groups: FieldGroup[]; noPrevBrave?: string };

/** Grouped settings schemas in the SDK's wire format (sdk/crates/sdk/src/form_settings), checked by a Rust test. */
export const SAMPLE_SCHEMAS = sampleSettings as unknown as Record<string, { groups: FieldGroup[] }>;
const inst = (id: string, rest: Omit<InstalledSample, 'id' | 'groups'>): InstalledSample => ({ id, groups: SAMPLE_SCHEMAS[id]?.groups ?? [], ...rest });

export const SAMPLE_INSTALLED: InstalledSample[] = [
  inst('org.example.vertical-tab-tree', { version: '3.1.4', prev: '3.1.0', update: '3.2.0', status: 'active' }),
  inst('org.example.compact-toolbar', { version: '1.8.2', prev: '1.8.0', status: 'active', conflict: 'org.example.downloads-shelf-classic' }),
  inst('org.example.downloads-shelf-classic', { version: '0.9.6', prev: '0.9.5', status: 'active', conflict: 'org.example.compact-toolbar' }),
  inst('org.example.quiet-new-tab', { version: '2.0.1', prev: '2.0.0', status: 'active' }),
  inst('org.example.shields-counter-badge', { version: '1.1.2', prev: '1.1.1', update: '1.1.3', status: 'active' }),
  inst('org.example.pinned-tab-groups', { version: '2.3.0', prev: '2.2.1', status: 'disabled' }),
  inst('org.example.reader-typography', { version: '0.3.0', update: '0.3.1', status: 'incompat', noPrevBrave: '1.85' }),
  inst('org.example.tab-hover-peek', { version: '1.3.2', prev: '1.3.1', status: 'failed' })
];

// ---- Updates (sample) ---------------------------------------------------------------
export const SAMPLE_UPDATES = {
  ready: [
    { id: 'org.example.vertical-tab-tree', from: '3.1.4', to: '3.2.0', size: '84 KB', notes: ['Dragging a collapsed branch now moves every tab inside it.', 'New setting: indent width, from 8 to 20 px.', 'Fixed tree lines drawing over pinned tabs in Brave 1.85.'] },
    { id: 'org.example.shields-counter-badge', from: '1.1.2', to: '1.1.3', size: '9 KB', notes: ['The count no longer resets when you restore a closed tab.'] }
  ],
  decide: { id: 'org.example.reader-typography', from: '0.3.0', to: '0.3.1', size: '14 KB', permission: { id: 'settings.local', label: 'Keep its own settings for each article font' } },
  waiting: { id: 'org.example.downloads-shelf-classic', from: '0.9.6', to: '1.0.0', needs: '1.86' }
};
