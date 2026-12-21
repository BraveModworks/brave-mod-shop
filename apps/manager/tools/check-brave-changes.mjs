import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import ts from 'typescript';

const source = readFileSync(new URL('../src/lib/braveChanges.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2022 }
});
const { planChange, canApply, recordStep, rememberMod, rememberedMod } =
  await import('data:text/javascript;base64,' + Buffer.from(outputText).toString('base64'));

const mod = id => ({ id, sha256: id.repeat(64), nativeTabPolicy: true, capabilities: ['ui.layout.tabs'] });
const one = mod('a'), two = mod('b');
const store = { previews: [one, two], revision: 4, active: null, safeMode: false };
const running = { available: true, compatibility: 'compatible', phase: 'running', id: one.id,
  generation: 7, capabilities: one.capabilities };
const off = { ...running, phase: 'off', id: null };
const plan = target => planChange(running, store.revision, target);
const replace = plan(two);
assert.deepEqual(replace, {
  before: { id: 'a', generation: 7 }, after: { id: 'b', sha256: two.sha256 }, revision: 4
});
assert.equal(plan(one), null);
assert.equal(planChange(off, 4, null), null);
assert.ok(canApply(planChange(off, 4, two), store, off));
assert.ok(canApply(replace, store, running));
assert.ok(canApply(plan(null), store, { ...running, compatibility: 'unsupported' }));
for (const change of [{ active: 'c' }, { safeMode: true }, { revision: 5 }, { previews: [one] },
  { previews: [{ ...two, sha256: one.sha256 }] }, { previews: [{ ...two, nativeTabPolicy: false }] }]) {
  assert.equal(canApply(replace, { ...store, ...change }, running), false);
}
for (const change of [{ id: 'c' }, { generation: 8 }, { phase: 'starting' }, { phase: 'recovery' },
  { compatibility: 'unsupported' }, { capabilities: [] }, { available: false }]) {
  assert.equal(canApply(replace, store, { ...running, ...change }), false);
}
const progress = ['checking', 'closing', 'closing', 'unknown', 'restoring'].reduce(recordStep,
  { visited: [], outcome: 'pending', operation: 'recover' });
assert.deepEqual(progress.visited, ['checking', 'closing', 'restoring']);
for (const outcome of ['ready', 'failed']) {
  const finished = { ...progress, outcome };
  assert.equal(recordStep(finished, 'launching'), finished);
}

const storage = new Map();
Object.defineProperty(globalThis, 'localStorage', { value: {
  setItem: (key, value) => storage.set(key, value), getItem: key => storage.get(key),
  removeItem: key => storage.delete(key)
} });
rememberMod(two);
assert.equal(rememberedMod(store), two);
assert.equal(rememberedMod({ ...store, previews: [{ ...two, sha256: one.sha256 }] }), undefined);
rememberMod(null);
assert.equal(rememberedMod(store), undefined);
console.log('Mod changes, stale sessions, restart steps and sign-in selection passed.');
