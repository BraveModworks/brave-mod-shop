import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { parse, TYPE } from '@formatjs/icu-messageformat-parser';
import { IntlMessageFormat } from 'intl-messageformat';

const supported = ['en-US', 'pt-PT', 'es', 'de'];
const read = tag => JSON.parse(readFileSync(new URL(`../src/lib/locales/${tag}.json`, import.meta.url), 'utf8'));
const source = read('en-US');
const keys = Object.keys(source).sort();

// Compare contracts, not text or English plural categories. Different languages
// can legitimately use different categories and repeat an argument in different branches.
export function argumentsOf(elements, found = new Map()) {
  for (const node of elements) {
    if (node.type === TYPE.literal || node.type === TYPE.pound) continue;
    assert.notEqual(node.type, TYPE.tag, 'Messages must be plain text');
    const signature = node.type === TYPE.plural
      ? [node.type, node.pluralType, node.offset, Object.keys(node.options).filter(key => key.startsWith('=')).sort()]
      : node.type === TYPE.select
        ? [node.type, Object.keys(node.options).sort()]
        : [node.type];
    const encoded = JSON.stringify(signature);
    if (!found.has(node.value)) found.set(node.value, new Set());
    found.get(node.value).add(encoded);
    if ('options' in node) {
      for (const option of Object.values(node.options)) argumentsOf(option.value, found);
    }
  }
  return found;
}

function contract(message) {
  const tree = parse(message, { ignoreTag: true, requiresOtherClause: true });
  return [...argumentsOf(tree)].map(([name, kinds]) => [name, [...kinds].sort()]).sort();
}

for (const tag of supported) {
  const messages = read(tag);
  assert.deepEqual(Object.keys(messages).sort(), keys, `Locale ${tag} has missing or unused message keys`);
  for (const key of keys) {
    assert.equal(typeof messages[key], 'string', `Locale ${tag} has invalid text for ${key}`);
    assert.ok(messages[key].trim(), `Locale ${tag} has empty text for ${key}`);
    try {
      assert.deepEqual(contract(messages[key]), contract(source[key]), 'ICU argument contract differs');
      // Also compile with the same formatter/options used by the application.
      new IntlMessageFormat(messages[key], tag, undefined, { ignoreTag: true });
    } catch (error) {
      throw new Error(`Invalid message ${tag}:${key}`, { cause: error });
    }
  }
}

const src = new URL('../src/', import.meta.url);
let references = 0;
function checkReferences(folder) {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const file = new URL(entry.name + (entry.isDirectory() ? '/' : ''), folder);
    if (entry.isDirectory()) checkReferences(file);
    else if (/\.(svelte|ts)$/.test(entry.name)) {
      const content = readFileSync(file, 'utf8');
      for (const [, key] of content.matchAll(/\btr\(\s*['"]([^'"]+)['"]/g)) {
        assert.ok(Object.hasOwn(source, key), `Unknown message key ${key} in ${file.pathname}`);
        references++;
      }
    }
  }
}
checkReferences(src);
console.log(`Checked ${references} literal message references and ${keys.length} ICU messages in ${supported.length} locales.`);
