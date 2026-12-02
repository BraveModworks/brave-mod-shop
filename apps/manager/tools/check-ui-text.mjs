import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { uiText } from './ui-text.mjs';

// Regression tests for extraction, including branch and attribute literals.
assert.deepEqual(uiText(`<button aria-label="Open {name}" title={ready ? 'Ready' : 'Waiting'}>
  Save {tr('common.cancel')} {count ? 'items' : 'item'}
  {mod.name} {enabled && 'Enabled'}
</button>`), [
  ['text', 'Save'], ['text', 'items'], ['text', 'item'], ['text', 'Enabled'],
  ['aria-label', 'Open'], ['title', 'Ready'], ['title', 'Waiting']
]);
assert.deepEqual(uiText(`<div class={busy ? 'red' : 'blue'}>{tr('common.ok')}</div>`), []);

const root = new URL('../src/', import.meta.url);
const occurrences = new Map();
function scan(folder, relative = '') {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = relative + entry.name;
    if (entry.isDirectory()) {
      scan(new URL(entry.name + '/', folder), path + '/');
    } else if (entry.name.endsWith('.svelte')) {
      const source = readFileSync(new URL(entry.name, folder), 'utf8');
      for (const [kind, value] of uiText(source)) {
        const key = JSON.stringify([path, kind, value]);
        occurrences.set(key, (occurrences.get(key) ?? 0) + 1);
      }
    }
  }
}
scan(root);
const inventory = Object.fromEntries([...occurrences].sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0));
if (process.argv.includes('--inventory')) {
  console.log(JSON.stringify(inventory, null, 2));
} else {
  const baseline = JSON.parse(readFileSync(new URL('./ui-text-baseline.json', import.meta.url), 'utf8'));
  const added = Object.entries(inventory).filter(([key, count]) => count > (baseline[key] ?? 0));
  assert.deepEqual(added, [], 'New untranslated template text: use tr() and update every locale');
  const outstanding = Object.values(inventory).reduce((sum, count) => sum + count, 0);
  console.log(`No new hardcoded template text. ${outstanding} existing occurrences tracked for localization review.`);
}
