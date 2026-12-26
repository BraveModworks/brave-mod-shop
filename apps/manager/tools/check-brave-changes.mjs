import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import ts from 'typescript';

const source = readFileSync(new URL('../src/lib/braveChanges.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 }
});
const {
  activeMembers, canApply, decisionKey, eligible, exactBundles, loadPolicy, outdated, planChange, recordStep,
  recoveryCopy, rememberMods, rememberedMods, resumable, review, sameSet, savePolicy, selection, startsBrave
} = await import('data:text/javascript;base64,' + Buffer.from(outputText).toString('base64'));

const mod = (id, nativeClaim = 'layout') => ({
  id, sha256: id.repeat(64), nativeClaim,
  capabilities: [nativeClaim === 'layout' ? 'ui.layout.tabs' : 'ui.theme']
});
const one = mod('a'), two = mod('b'), theme = mod('c', 'theme');
const surface = mod('d', 'surface'), accent = mod('e', 'accent');
const store = { previews: [one, two, theme, surface, accent], revision: 4, active: null, safeMode: false };
const running = { available: true, compatibility: 'compatible', phase: 'running', id: one.id,
  members: [selection(one)], generation: 7, capabilities: ['ui.layout.tabs', 'ui.theme'] };
const off = { ...running, phase: 'off', id: null, members: [] };
const plan = (...mods) => planChange(running, store, mods);
const accepted = effective => ({ conflicts: [], blocked: [], effective: effective.map(selection) });
const approve = changes => ({ ...changes, plan: accepted(changes.selected) });
const replace = approve(plan(two));
assert.deepEqual(replace.before, { id: 'a', generation: 7 });
assert.deepEqual(replace.selected, [selection(two)]);
assert.equal(plan(one), null);
assert.equal(planChange(off, store, []), null);
assert.ok(canApply(approve(planChange(off, store, [two])), store, off));
assert.ok(canApply(replace, store, running));
assert.ok(canApply(plan(), store, { ...running, compatibility: 'unsupported' }));
assert.equal(canApply(plan(two), store, running), false);
assert.deepEqual(activeMembers({ ...running, members: undefined }, store), [selection(one)]);
assert.deepEqual(activeMembers({ ...running, members: [] }, store), []);
assert.deepEqual(activeMembers({ ...running, phase: 'starting' }, store), []);
assert.equal(eligible(theme, { ...running, capabilities: one.capabilities }), false);
assert.equal(eligible({ ...one, nativeClaim: null, nativeTabPolicy: true }, running), false);
assert.equal(eligible({ ...one, nativeClaim: undefined, nativeTabPolicy: true }, running), true);
for (const change of [{ active: 'c' }, { safeMode: true }, { revision: 5 }, { previews: [one] },
  { previews: [{ ...two, sha256: one.sha256 }] }, { previews: [{ ...two, nativeClaim: null }] }]) {
  assert.equal(canApply(replace, { ...store, ...change }, running), false);
}
for (const change of [{ id: 'c' }, { generation: 8 }, { phase: 'starting' }, { phase: 'recovery' },
  { compatibility: 'unsupported' }, { capabilities: [] }, { available: false }, { members: [one, theme] }]) {
  assert.equal(canApply(replace, store, { ...running, ...change }), false);
}

const trio = [accent, surface, one];
assert.ok(sameSet(trio, [one, surface, accent]));
assert.equal(sameSet([one, one], [one, one]), false);
assert.equal(planChange({ ...running, members: trio }, store, [one, surface, accent]), null);
assert.ok(canApply(approve(plan(...trio)), store, running));
assert.equal(canApply({ ...plan(...trio), plan: accepted([one, surface]) }, store, running), false);
assert.equal(canApply(approve(plan(theme)), store, running), false);
assert.equal(exactBundles([one, two], store), undefined);
assert.equal(exactBundles([one, one], store), undefined);
assert.equal(exactBundles(trio, store)[0], one);
for (const reason of ['layoutRequired', 'contrast', 'unsupported']) {
  const blocked = { ...accepted(trio), blocked: [{ id: accent.id, reason }] };
  assert.equal(canApply({ ...plan(...trio), plan: blocked }, store, running), false);
}

const layoutConflict = { slot: 'layout', ids: [one.id, two.id] };
const conflictKey = decisionKey(layoutConflict, store);
assert.equal(decisionKey({ ...layoutConflict, ids: [two.id, one.id] }, store), conflictKey);
assert.notEqual(decisionKey({ ...layoutConflict, slot: 'accent' }, store), conflictKey);
const updated = { ...store, previews: [one, { ...two, sha256: 'f'.repeat(64) }] };
assert.notEqual(decisionKey(layoutConflict, updated), conflictKey);

const conflictPlan = conflicts => ({ ...accepted([]), conflicts });
const planner = async (requested, revision, before) => {
  assert.equal(revision, store.revision);
  assert.deepEqual(before, replace.before);
  return requested.length === 2 ? conflictPlan([layoutConflict]) : accepted(requested);
};
const chooseLayout = (choices = new Map(), keep = false) =>
  review(plan(two, one), store, planner, choices, keep);
const ambiguous = await chooseLayout();
assert.deepEqual(ambiguous.plan.conflicts, [layoutConflict]);
assert.equal(canApply(ambiguous, store, running), false);
const keepCurrent = await chooseLayout(new Map(), true);
assert.deepEqual(keepCurrent.selected, [selection(one)]);
assert.equal(canApply(keepCurrent, store, running), false);
const choices = new Map([[conflictKey, two.id]]);
assert.ok(canApply(await chooseLayout(choices, true), store, running));
const changed = await review(planChange(running, updated, updated.previews), updated, planner, choices, false);
assert.deepEqual(changed.plan.conflicts, [layoutConflict]);
const invalid = await chooseLayout(new Map([[conflictKey, 'missing']]));
assert.deepEqual(invalid.plan.conflicts, [layoutConflict]);

// One decision can remove a whole-theme competitor from two color slots.
const colors = [{ slot: 'surface', ids: [theme.id, surface.id] }, { slot: 'accent', ids: [theme.id, accent.id] }];
const calls = [];
const resolved = await review(plan(theme, ...trio), store, async requested => {
  calls.push(requested);
  return calls.length === 1 ? conflictPlan(colors) : accepted(requested);
}, new Map([[decisionKey(colors[0], store), surface.id]]), false);
assert.deepEqual(calls, [[theme, ...trio].map(selection), trio.map(selection)]);
assert.equal(resolved.decisions.length, 1);
assert.ok(canApply(resolved, store, running));

const activeAccent = { ...running, members: [one, accent] };
const overlap = planChange(activeAccent, store, [theme, ...trio]);
const themePlanner = async requested => requested.length === 4 ? conflictPlan(colors) : accepted(requested);
const retained = await review(overlap, store, themePlanner, new Map(), true);
assert.deepEqual(retained.selected, trio.map(selection));
const disputed = new Map([[decisionKey(colors[0], store), theme.id], [decisionKey(colors[1], store), accent.id]]);
const tie = await review(overlap, store, themePlanner, disputed, true);
assert.deepEqual(tie.plan.conflicts, colors);
const manual = await review(overlap, store, themePlanner, disputed, true,
  new Map([[decisionKey(colors[1], store), accent.id]]));
assert.deepEqual(manual.selected, trio.map(selection));

const otherTheme = mod('f', 'theme');
const withThemes = { ...store, previews: [...store.previews, otherTheme] };
const both = colors.map(({ slot }) => ({ slot, ids: [theme.id, otherTheme.id] }));
const pickTheme = await review(planChange(running, withThemes, [one, theme, otherTheme]), withThemes,
  async requested => requested.length === 3 ? conflictPlan(both) : accepted(requested),
  new Map([[decisionKey(both[0], withThemes), otherTheme.id]]), false);
assert.deepEqual(pickTheme.selected, [one, otherTheme].map(selection));
assert.ok(canApply(pickTheme, withThemes, running));

const progress = ['checking', 'preparing', 'restoring', 'closing', 'closing', 'unknown', 'launching', 'confirming'].reduce(recordStep,
  { visited: [], outcome: 'pending', operation: 'enable' });
assert.deepEqual(progress.visited, ['checking', 'preparing', 'restoring', 'closing', 'launching', 'confirming']);
for (const outcome of ['ready', 'failed']) {
  const finished = { ...progress, outcome };
  assert.equal(recordStep(finished, 'launching'), finished);
}

// Closing Brave also ends the message that the mods are on, but not a failure.
for (const phase of ['off', 'recovery', 'stopping']) {
  assert.ok(outdated({ ...progress, outcome: 'ready' }, { ...off, phase }));
}
assert.ok(!outdated({ ...progress, outcome: 'ready' }, { ...off, phase: 'running' }));
assert.ok(!outdated({ ...progress, outcome: 'ready', operation: 'disable' }, off));
assert.ok(!outdated({ ...progress, outcome: 'failed' }, off));
assert.ok(!outdated(progress, off));
assert.ok(!outdated(null, off));

const storage = new Map();
Object.defineProperty(globalThis, 'localStorage', { value: {
  setItem: (key, value) => storage.set(key, value), getItem: key => storage.get(key),
  removeItem: key => storage.delete(key)
} });
assert.deepEqual(loadPolicy(), { keep: false, choices: new Map() });
savePolicy(true, choices);
assert.deepEqual(loadPolicy(), { keep: true, choices });
storage.set('bmw.lastConfirmedTabMod', JSON.stringify(selection(two)));
assert.deepEqual(rememberedMods(store), [two]);
rememberMods(trio);
assert.deepEqual(rememberedMods(store), [one, surface, accent]);
assert.equal(rememberedMods({ ...store, previews: [one, surface] }), undefined);
assert.equal(rememberedMods({ ...store, previews: [one, surface, { ...accent, sha256: one.sha256 }] }), undefined);

// Mods that are off only because Brave closed can be offered again, as is.
const closed = { ...off, browserRunning: false };
assert.deepEqual(resumable(store, closed), [one, surface, accent]);
for (const change of [{ phase: 'running' }, { phase: 'recovery' }, { available: false }, { compatibility: 'updating' },
  { capabilities: one.capabilities }]) {
  assert.equal(resumable(store, { ...closed, ...change }), undefined);
}
for (const change of [{ safeMode: true }, { active: one.id }, { previews: [one] }]) {
  assert.equal(resumable({ ...store, ...change }, closed), undefined);
}
assert.equal(resumable(null, closed), undefined);
rememberMods(null);
assert.equal(rememberedMods(store), undefined);
assert.equal(resumable(store, closed), undefined);

// Only a Brave that is known to be closed is started instead of restarted.
assert.equal(startsBrave(closed), true);
assert.equal(startsBrave({ ...closed, browserRunning: true }), false);
assert.equal(startsBrave(off), false);
const recovery = { ...off, phase: 'recovery' };
const recoveryText = status => { const { restart, text, action } = recoveryCopy({ ...recovery, ...status }); return [restart, text, action]; };
assert.deepEqual(recoveryText({}), [true, 'native.recovery', 'native.recover']);
assert.deepEqual(recoveryText({ recoveryRestart: true, failure: 'native.activationRecovery' }),
  [true, 'native.activationRecovery', 'native.recover']);
assert.deepEqual(recoveryText({ recoveryRestart: false, failure: 'native.activationRecovery' }),
  [false, 'native.recoveryClosed', 'native.clear']);
assert.deepEqual(recoveryText({ recoveryRestart: false, failure: 'native.browserCrashed' }),
  [false, 'native.browserCrashed', 'native.clear']);
console.log('Mod sets, conflict decisions, stale sessions, restart steps and sign-in selection passed.');
