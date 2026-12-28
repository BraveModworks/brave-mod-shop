// Typed wrappers for the manager's IPC commands (src-tauri/src/lib.rs).
// bms-manager validates every request; the UI never sends file paths.
import { Channel, invoke } from '@tauri-apps/api/core';
import type { Plan, Selection, SessionRef, Step } from './braveChanges';
import type { GroupedSchema } from './fields';
import { tr, type Message } from './i18n.svelte';

/** A declared setting from the SDK settings schema v1 (sdk/schemas/settings.schema.json). */
export type Setting =
  | { type: 'boolean'; id: string; default: boolean }
  | { type: 'integer'; id: string; min: number; max: number; default: number };
export type SettingValue = boolean | number;

/** An unsigned developer bundle as validated by the SDK. Never trusted or installed. */
export type Bundle = {
  id: string; name: string; version: string; sha256: string; size: number;
  capabilities: string[]; settings: Setting[]; groupedSettingCount: number;
  nativeTabPolicy?: boolean;
  nativeClaim?: 'layout' | 'theme' | 'surface' | 'accent' | null;
};
export const bundleSettingCount = (bundle: Bundle) => bundle.settings.length + bundle.groupedSettingCount;

export type ConfiguredSettings =
  | { kind: 'scalar'; revision: number; values: Record<string, SettingValue> }
  | { kind: 'grouped'; revision: number; schema: GroupedSchema; overrides: Record<string, unknown>; fonts?: string[] };
export type PreviewSettingEdit =
  | { action: 'setScalar'; key: string; value: SettingValue }
  | { action: 'setGrouped'; key: string; value: unknown }
  | { action: 'setFont'; key: string; value: string }
  | { action: 'resetGrouped'; key: string }
  | { action: 'resetAll' };
export type Status = { previews: Bundle[]; active: string | null; safeMode: boolean; revision: number };
export type RegularStatus = {
  generation: number;
  platform?: 'windows-x64' | 'linux-x64';
  members?: Selection[];
  cancelled?: boolean;
  available: boolean; phase: 'off' | 'starting' | 'running' | 'stopping' | 'recovery'; id: string | null;
  compatibility: 'unavailable' | 'checking' | 'missing' | 'sandboxed' | 'updating' | 'unsupported' | 'compatible';
  runtimeLookup?: 'disabled' | 'waiting' | 'checking' | 'complete' | 'failed';
  installedBuild?: string | null;
  sessionBuild?: string | null;
  capabilities?: string[];
  groupBorder?: boolean | null;
  sessionGroupBorder?: boolean | null;
  runtimeTrust?: 'embedded' | 'github' | 'signed' | null;
  runtimeRevision?: number | null;
  runtimeUpdateReady?: boolean;
  crashLogging?: boolean;
  failure?: 'native.startFailed' | 'native.activationRecovery' | 'native.activationScaling' | 'native.activationClosed' | 'native.browserCrashed' | null;
  /** Absent on older managers, which could only promise a restart. */
  browserRunning?: boolean;
  recoveryRestart?: boolean;
};
export type Startup = {
  available: boolean; enabled: boolean; openBrave: boolean; atSignIn: boolean; browserRunning: boolean;
};

function progressChannel(report: (step: Step) => void) {
  const channel = new Channel<Step>();
  channel.onmessage = report;
  return channel;
}
/** One entry of a saved mod list. Names come from the file and are display text only. */
export type ListedMod = { id: string; name: string; version: string };
export type Usage = { path: string; bytes: number; files: number };
export type PreviewEntry = { id: string; version: string; sha256: string; size: number };
export type CleanupPlan = { objects: PreviewEntry[]; unusedImages: number; candidateBytes: number; retainedPending: number };
export type Cleaned = { removedObjects: number; removedImages: number; removedBytes: number; complete: boolean };
export type BraveInstall = { channel: 'Release' | 'Beta' | 'Nightly'; path: string | null; build: string | null };
export type FormCheck = { ok: boolean; fieldCount: number; error: string | null };
/** bms_manager::preferences, stored by the manager with revision-checked writes. */
export type Preferences = {
  appearance: { theme: 'dark' | 'light' | 'system'; density: 'compact' | 'comfortable'; reducedMotion: 'system' | 'always' | 'never'; collapseNarrowSidebar: boolean; locale: 'en-US' | 'pt-PT' | 'es' | 'de'; sidebarCollapsed?: boolean; discoverSort?: 'updated' | 'name' };
  updates: { mode: 'installCompatible' | 'downloadThenAsk' | 'notifyOnly' | 'disabled'; frequency: 'onOpen' | 'daily' | 'sixHours' };
};
export type PreferenceSnapshot = { schemaVersion: number; revision: number; preferences: Preferences };
export type ProjectKind = 'tab-strip' | 'toolbar' | 'theme' | 'commands' | 'sidebar' | 'file-chooser';
export type ProjectDocument = 'manifest' | 'settings';
export type DocumentSnapshot = { text: string; revision: string };
export type ProjectInfo = { index: number; path: string; id: string | null; name: string | null; version: string | null; capabilities: string[]; hasSettings: boolean; error: string | null };

/** False in a plain browser (vite dev), where the Rust commands don't exist. */
export const inTauri = () => '__TAURI_INTERNALS__' in window;

export const api = {
  status: () => invoke<Status>('store_status'),
  migratePreviewStore: () => invoke<Status | null>('migrate_preview_store'),
  exportDiagnostics: (modId?: string) => invoke<boolean>('export_diagnostics', { modId }),
  setCrashLogging: (enabled: boolean) => invoke<RegularStatus>('set_crash_logging', { enabled }),
  importPreview: () => invoke<Status | null>('import_preview'),
  inspectBundle: () => invoke<Bundle | null>('inspect_bundle'),
  remove: (id: string) => invoke<Status>('remove_preview', { id }),
  enable: (id: string, sha256: string) => invoke<Status>('enable_preview', { id, sha256 }),
  disable: () => invoke<Status>('disable_preview'),
  regularStatus: () => invoke<RegularStatus>('regular_status'),
  checkRuntimeUpdate: () => invoke<RegularStatus>('check_runtime_update'),
  planRegular: (requested: Selection[], revision: number, expected: SessionRef) =>
    invoke<Plan>('plan_regular_previews', { requested, revision, expected }),
  enableRegular: ({ id, sha256 }: Selection, companions: Selection[], revision: number, expected: SessionRef, report: (step: Step) => void, atSignIn = false) =>
    invoke<RegularStatus>('enable_regular_preview', { id, sha256, companions, revision, expected, onProgress: progressChannel(report), atSignIn }),
  disableRegular: (expected: SessionRef, report: (step: Step) => void) =>
    invoke<RegularStatus>('disable_regular_preview', { expected, onProgress: progressChannel(report) }),
  recoverRegular: (expected: SessionRef, report: (step: Step) => void) =>
    invoke<RegularStatus>('recover_regular_preview', { expected, onProgress: progressChannel(report) }),
  startup: () => invoke<Startup>('get_startup'),
  setStartup: (enabled: boolean, openBrave: boolean) => invoke<Startup>('set_startup', { enabled, openBrave }),
  /** The notification-area menu, which Windows draws outside the page. */
  setTrayLabels: (open: string, quit: string) => invoke<void>('set_tray_labels', { open, quit }),
  launchStartupBrave: () => invoke<boolean>('launch_startup_brave'),
  setSafeMode: (on: boolean) => invoke<Status>('set_safe_mode', { on }),
  settings: (id: string, sha256: string) => invoke<ConfiguredSettings>('preview_settings', { id, sha256 }),
  setSetting: (id: string, sha256: string, expectedRevision: number, edit: PreviewSettingEdit) =>
    invoke<Status>('set_preview_setting', { id, sha256, expectedRevision, edit }),
  selectImage: (id: string, sha256: string, expectedRevision: number, key: string) =>
    invoke<Status | null>('select_preview_image', { id, sha256, expectedRevision, key }),
  usage: () => invoke<Usage>('storage_usage'),
  openStoreFolder: () => invoke<void>('open_store_folder'),
  planCleanup: () => invoke<CleanupPlan>('plan_cleanup'),
  runCleanup: () => invoke<Cleaned>('run_cleanup'),
  exportModList: () => invoke<boolean>('export_mod_list'),
  readModList: () => invoke<ListedMod[] | null>('read_mod_list'),
  detectBrave: () => invoke<BraveInstall[]>('detect_brave'),
  /** SDK grouped settings schema (sdk/crates/sdk/src/form_settings). */
  formCheck: (text: string) => invoke<FormCheck>('form_schema_check', { text }),
  formNormalize: (schema: string, key: string, value: unknown) => invoke<unknown>('form_normalize', { schema, key, value }),
  preferences: () => invoke<PreferenceSnapshot>('get_preferences'),
  setPreferences: (expectedRevision: number, preferences: Preferences) => invoke<PreferenceSnapshot>('set_preferences', { expectedRevision, preferences }),
  resetPreferences: (expectedRevision: number, group: 'appearance' | 'updates' | 'all', confirmation?: string) => invoke<PreferenceSnapshot>('reset_preferences', { expectedRevision, group, confirmation }),
  /** SDK author projects (bms_sdk::project). Folders are chosen in native dialogs. */
  projects: () => invoke<ProjectInfo[]>('list_projects'),
  projectDocument: (index: number, kind: ProjectDocument) => invoke<DocumentSnapshot>('project_document', { index, kind }),
  saveProjectDocument: (index: number, kind: ProjectDocument, expectedRevision: string, text: string) =>
    invoke<DocumentSnapshot>('save_project_document', { index, kind, expectedRevision, text }),
  exportProject: (index: number) => invoke<boolean>('export_project', { index }),
  createProject: (kind: ProjectKind, repository: string, name: string, license: string) => invoke<ProjectInfo | null>('create_project', { kind, repository, name, license }),
  importProject: () => invoke<ProjectInfo | null>('import_project'),
  previewProject: (index: number) => invoke<Status>('preview_project', { index })
};

export function isStoreProblem(reason: unknown): reason is { message: string; requiresMigration: boolean } {
  return typeof reason === 'object' && reason !== null &&
    'message' in reason && typeof reason.message === 'string' &&
    'requiresMigration' in reason && typeof reason.requiresMigration === 'boolean';
}

const nativeErrors = ['native.runtimeUnavailable', 'native.busy', 'native.recovery', 'native.selectionChanged',
  'native.startFailed', 'native.closeBrave', 'native.scalingUnsupported', 'native.unsupportedBuild', 'native.stopTimeout',
  'native.restartIncomplete', 'native.reopenFailed', 'native.missingCapabilities', 'native.runtimeVerificationFailed',
  'native.crashLoggingFailed', 'startup.unavailable', 'startup.failed', 'startup.alreadyRunning',
  'marketplace.busy', 'marketplace.unavailable', 'marketplace.unsupported', 'marketplace.listingMissing',
  'diagnostics.modUnavailable', 'modList.exists', 'modList.saveFailed', 'modList.readFailed', 'modList.invalid'] as const;
export const errText = (e: unknown) => {
  const message = typeof e === 'string' ? e : e instanceof Error || isStoreProblem(e) ? e.message : tr('common.unknownError');
  const key = nativeErrors.find((k) => k === message);
  return key ? tr(key) : message;
};

/** Setting IDs are kebab-case; show them as words until the schema carries labels (#51). */
export const humanize = (id: string) => id.charAt(0).toUpperCase() + id.slice(1).replace(/-/g, ' ');

/** "158.1.100.59" (Chromium major + Brave version) → "1.100". */
export const braveShort = (build: string) => build.split('.').slice(1, 3).join('.');

export const bytes = (n: number) => (n < 1024 ? `${n} B` : n < 1024 ** 2 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1024 ** 2).toFixed(1)} MB`);

const CAPABILITIES: Record<string, Message> = {
  'ui.layout.tabs': 'capability.tabs',
  'ui.layout.rows': 'capability.rows',
  'settings.local': 'capability.settings',
  'ui.file-chooser': 'capability.chooser',
  'ui.layout.toolbar': 'capability.toolbar',
  'ui.theme': 'capability.theme',
  'ui.command': 'capability.command',
  'ui.sidebar': 'capability.sidebar'
};
export const describeCapability = (c: string) => Object.hasOwn(CAPABILITIES, c) ? tr(CAPABILITIES[c]) : c;
