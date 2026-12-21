import type { Bundle, RegularStatus, Status } from './api';

export type SessionRef = Pick<RegularStatus, 'id' | 'generation'>;
export type Selection = Pick<Bundle, 'id' | 'sha256'>;
export type ChangeSet = {
  before: SessionRef;
  after: Selection | null;
  revision: number;
};

// Each SDK layout owns the exclusive tab-strip slot. Resolve the whole
// change set before asking the controller to replace or stop its session.
export function planChange(status: RegularStatus, revision: number, target: Bundle | null): ChangeSet | null {
  if ((target?.id ?? null) === status.id) return null;
  return {
    before: { id: status.id, generation: status.generation },
    after: target && { id: target.id, sha256: target.sha256 },
    revision
  };
}

export function canApply(changes: ChangeSet, store: Status | null, status: RegularStatus): boolean {
  if (!store || store.safeMode || store.active || changes.revision !== store.revision ||
      !status.available || status.id !== changes.before.id || status.generation !== changes.before.generation ||
      status.phase !== (status.id ? 'running' : 'off')) return false;
  const target = changes.after;
  if (!target) return status.id !== null;
  return status.compatibility === 'compatible' && store.previews.some(mod =>
    mod.id === target.id && mod.sha256 === target.sha256 && mod.nativeTabPolicy &&
    mod.capabilities.every(cap => status.capabilities?.includes(cap)));
}

export const steps = ['checking', 'restoring', 'closing', 'preparing', 'launching', 'confirming'] as const;
export type Step = typeof steps[number];
export type Operation = 'enable' | 'disable' | 'recover';
export type Progress = {
  operation: Operation;
  name?: string;
  visited: Step[];
  outcome: 'pending' | 'ready' | 'failed';
  error?: string;
};

export function recordStep(current: Progress, step: Step): Progress {
  if (current.outcome !== 'pending' || !steps.includes(step) || current.visited.includes(step)) return current;
  return { ...current, visited: [...current.visited, step] };
}

// A remembered digest can nominate a mod for review. Only the normal
// native consent dialog can authorize opening it in a new session.
const lastMod = 'bmw.lastConfirmedTabMod';
export function rememberMod(mod: Selection | null) {
  try {
    if (mod) localStorage.setItem(lastMod, JSON.stringify({ id: mod.id, sha256: mod.sha256 }));
    else localStorage.removeItem(lastMod);
  } catch { /* Startup remains usable without local storage. */ }
}

export function rememberedMod(store: Status): Bundle | undefined {
  try {
    const saved = JSON.parse(localStorage.getItem(lastMod) ?? 'null');
    return store.previews.find(mod => mod.nativeTabPolicy && mod.id === saved?.id && mod.sha256 === saved.sha256);
  } catch { return undefined; }
}
