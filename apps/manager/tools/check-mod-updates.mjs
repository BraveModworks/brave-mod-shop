import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';

// Exercise the real scheduling and marketplace modules without a browser or the network.
function load(file, globals = {}, modules = {}) {
  const source = readFileSync(new URL(`../src/lib/${file}`, import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 }
  });
  const exports = {};
  runInNewContext(outputText, { exports, require: (name) => modules[name], ...globals });
  return exports;
}
const plain = (value) => JSON.parse(JSON.stringify(value));

const HOUR = 3_600_000, now = Date.UTC(2030, 0, 2, 12);
const saved = new Map();
const localStorage = { getItem: (key) => saved.get(key) ?? null, setItem: (key, value) => saved.set(key, value) };
const { checkDue, loadLastCheck, saveLastCheck } = load('updateSchedule.ts', { localStorage });
const checked = (hoursAgo, brave = '159.1.101.68') => ({ at: now - hoursAgo * HOUR, brave, found: [], missed: [] });
const due = (mode, frequency, last, { brave = '159.1.101.68', since = false } = {}) =>
  checkDue({ mode, frequency }, last, now, brave, since);

// "Don't check" wins over every frequency, overdue or not.
for (const frequency of ['onOpen', 'sixHours', 'daily']) {
  for (const last of [null, checked(1000)]) assert.equal(due('disabled', frequency, last), false);
}
assert.equal(due('notifyOnly', 'onOpen', checked(0.01)), true, 'opening the app checks, however recent the last result');
assert.equal(due('notifyOnly', 'onOpen', checked(1000), { since: true }), false, 'once per opening');
assert.equal(due('notifyOnly', 'sixHours', null), true);
assert.equal(due('notifyOnly', 'sixHours', checked(5.9)), false);
assert.equal(due('notifyOnly', 'sixHours', checked(6)), true);
assert.equal(due('notifyOnly', 'daily', checked(23.9)), false);
assert.equal(due('notifyOnly', 'daily', checked(24)), true);
assert.equal(due('notifyOnly', 'daily', checked(1), { brave: '160.1.102.5' }), true, 'daily also follows Brave updates');
assert.equal(due('notifyOnly', 'daily', checked(1), { brave: null }), false, 'Brave not detected is not an update');
assert.equal(due('notifyOnly', 'daily', checked(-48)), true, 'a clock that moved back must not postpone checks');

const update = { id: 'org.example.tabs', versionId: '00000000-0000-4000-8000-000000000001', version: '1.2.0', size: 20480, builds: '159.1.101.68', changelog: '' };
const result = { at: now, brave: null, found: [update], missed: ['org.example.theme'] };
assert.equal(loadLastCheck(), null);
saveLastCheck(result);
assert.deepEqual(plain(loadLastCheck()), result);
for (const broken of [
  '{', 'null', '[]', '"text"', JSON.stringify({ ...result, at: 'yesterday' }), JSON.stringify({ ...result, brave: 7 }),
  JSON.stringify({ ...result, found: {} }), JSON.stringify({ ...result, found: [{ ...update, versionId: '' }] }),
  JSON.stringify({ ...result, found: [{ ...update, size: '1' }] }), JSON.stringify({ ...result, found: Array(129).fill(update) }),
  JSON.stringify({ ...result, missed: [1] })
]) {
  saved.set('bmw.modUpdates', broken);
  assert.equal(loadLastCheck(), null, `Accepted ${broken.slice(0, 60)}`);
}

// The manager answers one listing request at a time and refuses the others as busy.
let running = 0;
const order = [];
const invoke = async (command, args) => {
  if (command !== 'marketplace_listing') return [];
  if (running) throw 'busy';
  running++;
  await new Promise((resolve) => setTimeout(resolve, 1));
  running--;
  order.push(args.id);
  if (args.id === 'b') throw 'unavailable';
  return { listing: { id: args.id }, releases: [] };
};
const { compareSemver, latestRelease, marketplaceListing } = load('marketplace.ts', {}, { '@tauri-apps/api/core': { invoke } });
const answers = await Promise.allSettled(['a', 'b', 'c'].map(marketplaceListing));
assert.deepEqual(answers.map(({ status }) => status), ['fulfilled', 'rejected', 'fulfilled'], 'one failure must not affect the next lookup');
assert.equal(answers[1].reason, 'unavailable');
assert.deepEqual(order, ['a', 'b', 'c']);

const release = (version, id = version) => ({ id, version, changelog: null });
assert.equal(latestRelease([release('1.2.0'), release('1.10.0'), release('1.9.0')]).version, '1.10.0');
assert.equal(latestRelease([release('2.0.0-beta.1'), release('1.0.0'), release('2.0.0')]).version, '2.0.0');
assert.equal(latestRelease([release('3.0.0', ''), release('1.0.0')]).version, '1.0.0', 'a release without an ID cannot be installed');
assert.equal(latestRelease([]), null);
assert.equal(latestRelease(null), null);
assert.ok(compareSemver('1.0.0-beta.2', '1.0.0-beta.10') < 0);

console.log('Mod update schedule, saved results, marketplace request order and version choice passed.');
