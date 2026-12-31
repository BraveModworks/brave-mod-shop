import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import * as formatjs from 'intl-messageformat';
import ts from 'typescript';

// Execute the actual application formatter. Only Svelte's reactive state rune
// is substituted; the production parser, locale registry and cache are exercised.
const source = readFileSync(new URL('../src/lib/i18n.svelte.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, esModuleInterop: true }
});
const exports = {};
runInNewContext(outputText, {
  exports, $state: value => value, Date,
  require(name) {
    if (name === 'intl-messageformat') return formatjs;
    assert.match(name, /^\.\/locales\/(en-US|pt-PT|es|de)\.json$/);
    return JSON.parse(readFileSync(new URL('../src/lib/' + name, import.meta.url), 'utf8'));
  }
});
const { tr, setLocale } = exports;
const examples = {
  'en-US': ['0 versions', '1 version', '2 versions'],
  'pt-PT': ['0 versões', '1 versão', '2 versões'],
  es: ['0 versiones', '1 versión', '2 versiones'],
  de: ['0 Versionen', '1 Version', '2 Versionen']
};
const date = new Date(2026, 0, 1, 14, 5);
for (const [tag, expected] of Object.entries(examples)) {
  assert.equal(await setLocale(tag), tag);
  for (const [count, result] of expected.entries()) {
    assert.equal(tr('settings.versions', { count }), result);
  }
  assert.ok(tr('settings.versions', { count: 1234567 }).includes(new Intl.NumberFormat(tag).format(1234567)));
  assert.ok(tr('updates.checkedAgainst', { time: date, build: '1.99.1' }).includes(new Intl.DateTimeFormat(tag, { timeStyle: 'short' }).format(date)));
  const text = '<img src=x onerror=alert(1)>{query}';
  assert.ok(tr('settings.searchMatches', { count: 2, query: text }).includes(text));
  assert.throws(() => tr('settings.versions'), /count/);
}
assert.equal(await setLocale('unsupported'), 'en-US');
assert.equal(tr('settings.versions', { count: 1 }), '1 version');
assert.equal(await setLocale('de'), 'de');
assert.equal(tr('settings.versions', { count: 1 }), '1 Version');
// Messages without ICU syntax skip the formatter. That must never change the text.
for (const tag of Object.keys(examples)) {
  await setLocale(tag);
  const catalog = JSON.parse(readFileSync(new URL(`../src/lib/locales/${tag}.json`, import.meta.url), 'utf8'));
  for (const [key, message] of Object.entries(catalog)) {
    if (!/[{}']/.test(message)) {
      assert.equal(tr(key), String(new formatjs.IntlMessageFormat(message, tag, undefined, { ignoreTag: true }).format({})), key);
    }
  }
}
console.log('Production formatter: locale switching, fallback, plurals, numbers, times and literal interpolation passed.');
