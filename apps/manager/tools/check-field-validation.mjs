import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { IntlMessageFormat } from 'intl-messageformat';
import ts from 'typescript';

const source = readFileSync(new URL('../src/lib/fields.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 }
});
for (const tag of ['en-US', 'pt-PT', 'es', 'de']) {
  const catalog = JSON.parse(readFileSync(new URL(`../src/lib/locales/${tag}.json`, import.meta.url), 'utf8'));
  const exports = {};
  runInNewContext(outputText, { exports, require(name) {
    if (name === './api') return { humanize: id => id };
    assert.equal(name, './i18n.svelte');
    return { tr(key, values) {
      assert.ok(Object.hasOwn(catalog, key), `Missing ${tag}: ${key}`);
      return String(new IntlMessageFormat(catalog[key], tag, undefined, { ignoreTag: true }).format(values));
    } };
  } });
  const { check, fromSdk } = exports;
  function rejected(field, value, fragment) {
    const result = check(field, value);
    assert.equal(result.ok, false);
    assert.ok(result.error.length);
    if (fragment) assert.ok(result.error.includes(fragment), result.error);
    return result.error;
  }
  assert.equal(rejected({ type: 'boolean' }, 'bad'), catalog['validation.boolean']);
  rejected({ type: 'range', min: 1000, max: 2000 }, 3, new Intl.NumberFormat(tag).format(1000));
  rejected({ type: 'number', min: 1, max: 8 }, 1.5);
  rejected({ type: 'multi', minPick: 2 }, []);
  rejected({ type: 'text', max: 1 }, 'ab');
  rejected({ type: 'textarea', code: 'css' }, '@import "https://example.com";');
  rejected({ type: 'color' }, 'blue');
  rejected({ type: 'shortcut' }, ['Ctrl', 'T'], 'Ctrl + T');
  rejected({ type: 'list', maxItems: 1 }, ['a', 'b']);
  rejected({ type: 'list', item: 'site' }, ['invalid']);
  rejected({ type: 'list' }, ['same', 'same'], 'same');
  assert.equal(check({ type: 'color' }, '#abcdef').value, '#ABCDEF');
  assert.equal(check({ type: 'range', min: 0, max: 10, step: 2 }, 3).value, 4);
  assert.equal(check({ type: 'choice', options: ['dark'] }, 'dark').value, 'dark');
  assert.ok(fromSdk({ type: 'integer', id: 'scale', min: 1000, max: 2000, default: 1000 }).hint.includes(new Intl.NumberFormat(tag).format(1000)));
}
console.log('Localized field validation preserves validation behavior and canonical values in all four locales.');
