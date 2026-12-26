import type { Bundle, RegularStatus, Status } from './api';

export type SessionRef = Pick<RegularStatus, 'id' | 'generation'>;
export type Selection = Pick<Bundle, 'id' | 'sha256'>;
export type Conflict = { slot: 'layout' | 'surface' | 'accent'; ids: string[] };
export type Plan = {
  conflicts: Conflict[];
  blocked: { id: string; reason: 'unsupported' | 'layoutRequired' | 'contrast' }[];
  effective: Selection[];
};
export type Decision = { conflict: Conflict; winner: string; key: string };
export type ChangeSet = {
  before: SessionRef;
  active: Selection[];
  requested: Selection[];
  selected: Selection[];
  decisions: Decision[];
  revision: number;
  plan?: Plan;
  error?: string;
};

export const claim = (mod: Bundle) => mod.nativeClaim === undefined && mod.nativeTabPolicy ? 'layout' : mod.nativeClaim;
export const selection = ({ id, sha256 }: Selection): Selection => ({ id, sha256 });
export const includesMod = (members: Selection[], mod: Selection) =>
  members.some(item => item.id === mod.id && item.sha256 === mod.sha256);
export const sameSet = (a: Selection[], b: Selection[]) => a.length === b.length &&
  new Set(a.map(item => item.id)).size === a.length && a.every(mod => includesMod(b, mod));

export function activeMembers(status: RegularStatus, store: Status | null): Selection[] {
  if (status.phase !== 'running' || !status.id) return [];
  if (status.members) return status.members.map(selection);
  // A legacy session has just one layout and no member list.
  return [{ id: status.id, sha256: store?.previews.find(p => p.id === status.id)?.sha256 ?? '' }];
}

export function eligible(mod: Bundle, status: RegularStatus) {
  const role = claim(mod);
  return !!role && status.available && status.compatibility === 'compatible' &&
    (role === 'layout' || status.capabilities?.includes('ui.theme') === true) &&
    mod.capabilities.every(cap => status.capabilities?.includes(cap));
}

export function exactBundles(members: Selection[], store: Status): Bundle[] | undefined {
  const mods = store.previews.filter(mod => includesMod(members, mod));
  if (!sameSet(mods, members) || mods.filter(mod => claim(mod) === 'layout').length !== 1) return;
  return mods.sort((a, b) => Number(claim(b) === 'layout') - Number(claim(a) === 'layout'));
}

export function planChange(status: RegularStatus, store: Status, requested: Selection[]): ChangeSet | null {
  const active = activeMembers(status, store);
  if (sameSet(active, requested)) return null;
  const members = requested.map(selection);
  return {
    before: { id: status.id, generation: status.generation }, revision: store.revision,
    active, requested: members, selected: members, decisions: []
  };
}

export function current(changes: ChangeSet, store: Status | null, status: RegularStatus): store is Status {
  return !!store && !store.safeMode && !store.active && changes.revision === store.revision &&
    status.available && status.id === changes.before.id && status.generation === changes.before.generation &&
    status.phase === (status.id ? 'running' : 'off') && sameSet(changes.active, activeMembers(status, store));
}

export function canApply(changes: ChangeSet, store: Status | null, status: RegularStatus): boolean {
  if (!current(changes, store, status)) return false;
  const { selected, plan } = changes;
  if (!changes.requested.length) return status.id !== null;
  if (changes.error || !plan || plan.conflicts.length || plan.blocked.length || !sameSet(selected, plan.effective) ||
      sameSet(selected, changes.active)) return false;
  return exactBundles(selected, store)?.every(mod => eligible(mod, status)) === true;
}

// The same ID can denote different bytes after an update. Scope each saved
// choice to the slot and the exact competing packages, independent of order.
export function decisionKey(conflict: Conflict, store: Status) {
  return JSON.stringify([conflict.slot, ...[...conflict.ids].sort().map(id => {
    const mod = store.previews.find(item => item.id === id)!;
    return [id, mod.sha256, claim(mod)];
  })]);
}

export function choose(changes: ChangeSet, decision: Decision) {
  const { conflict, winner } = decision;
  return {
    ...changes, decisions: [...changes.decisions, decision],
    selected: changes.selected.filter(item => item.id === winner || !conflict.ids.includes(item.id))
  };
}

export async function review(
  changes: ChangeSet, store: Status, planner: (requested: Selection[], revision: number, expected: SessionRef) => Promise<Plan>,
  choices: Map<string, string>, keepActive: boolean, explicit = new Map<string, string>()
): Promise<ChangeSet> {
  let draft = changes;
  while (draft.selected.length) {
    const plan = await planner(draft.selected, draft.revision, draft.before);
    // Replan after each decision. A whole theme competes in two slots,
    // so the first decision can eliminate the second conflict entirely.
    const candidates = plan.conflicts.map(conflict => ({ conflict, key: decisionKey(conflict, store) }));
    const decisions = (pick: (key: string, conflict: Conflict) => string | undefined) =>
      candidates.flatMap(({ conflict, key }) => {
        const winner = pick(key, conflict);
        return winner && conflict.ids.includes(winner) ? [{ conflict, key, winner }] : [];
      });
    // Check all overlapping slots at each priority. An active accent can
    // eliminate a whole theme before an unrelated surface choice is needed.
    let picks = decisions(key => explicit.get(key));
    if (!picks.length) picks = decisions(key => choices.get(key));
    if (!picks.length && keepActive) picks = decisions((_, conflict) =>
      draft.active.find(item => conflict.ids.includes(item.id) && includesMod(draft.selected, item))?.id);
    // Opposing saved choices need review. Slot order cannot break a tie.
    if (!picks.length || picks.some(({ winner }) => picks.some(other =>
      other.winner !== winner && other.conflict.ids.includes(winner)))) return { ...draft, plan };
    const next = choose(draft, picks[0]);
    if (next.selected.length >= draft.selected.length) return { ...draft, plan };
    draft = next;
  }
  return draft;
}

export const steps = ['checking', 'preparing', 'restoring', 'closing', 'launching', 'confirming'] as const;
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

/** The message that mods are on is out of date once their session is over. */
export const outdated = (progress: Progress | null, status: RegularStatus) =>
  progress?.operation === 'enable' && progress.outcome === 'ready' && status.phase !== 'running';

// Startup nominations still require native consent. Read the Beta 3
// single-layout record, but never start a subset of a saved selection.
const lastMod = 'bmw.lastConfirmedTabMod';
export function rememberMods(mods: Selection[] | null) {
  try {
    if (mods?.length) localStorage.setItem(lastMod, JSON.stringify(mods.map(selection)));
    else localStorage.removeItem(lastMod);
  } catch { /* Startup remains usable without local storage. */ }
}

export function rememberedMods(store: Status): Bundle[] | undefined {
  try {
    const saved = JSON.parse(localStorage.getItem(lastMod) ?? 'null');
    if (!saved) return;
    return exactBundles(Array.isArray(saved) ? saved : [saved], store);
  } catch { return undefined; }
}

/** Applying opens a closed Brave. Only an open one has to restart. */
export const startsBrave = (status: RegularStatus) => status.browserRunning === false;

/** What recovery asks for, and whether it has to close Brave at all. */
export function recoveryCopy(status: RegularStatus) {
  const restart = status.recoveryRestart !== false;
  return {
    restart,
    text: status.failure === 'native.browserCrashed' || (restart && status.failure)
      ? status.failure : restart ? 'native.recovery' : 'native.recoveryClosed',
    action: restart ? 'native.recover' : 'native.clear'
  } as const;
}

/** The last confirmed mods, when nothing but a closed session keeps them off. */
export function resumable(store: Status | null, status: RegularStatus): Bundle[] | undefined {
  if (!store || store.active || store.safeMode || !status.available || status.phase !== 'off') return;
  const mods = rememberedMods(store);
  return mods?.every(mod => eligible(mod, status)) ? mods : undefined;
}

const policy = 'bmw.conflicts';
export function loadPolicy(): { keep: boolean; choices: Map<string, string> } {
  try {
    const saved = JSON.parse(localStorage.getItem(policy) ?? '{}');
    return { keep: saved.keep === true, choices: new Map(saved.choices) };
  } catch { return { keep: false, choices: new Map() }; }
}

export function savePolicy(keep: boolean, choices: Map<string, string>) {
  localStorage.setItem(policy, JSON.stringify({ keep, choices: [...choices] }));
}
