import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';

// Exercise the real search/index module with each message catalog, without a browser.
const source = readFileSync(new URL('../src/lib/settings-index.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 }
});
const cases = {
  'en-US': ['Appearance', 'Storage and backups', 'theme', 'clean up unused bundles', 'images'],
  'pt-PT': ['Aparência', 'Armazenamento e cópias de segurança', 'tema', 'limpar pacotes nao utilizados', 'imagens'],
  es: ['Apariencia', 'Almacenamiento y copias de seguridad', 'tema', 'limpiar paquetes sin usar', 'imagenes'],
  de: ['Darstellung', 'Speicher und Sicherungen', 'design', 'ungenutzte pakete bereinigen', 'bilder']
};
for (const [tag, expected] of Object.entries(cases)) {
  const catalog = JSON.parse(readFileSync(new URL(`../src/lib/locales/${tag}.json`, import.meta.url), 'utf8'));
  const exports = {};
  runInNewContext(outputText, {
    exports,
    require(name) {
      assert.equal(name, './i18n.svelte');
      return { tr(key) { assert.ok(Object.hasOwn(catalog, key), `Missing ${tag}: ${key}`); return catalog[key]; } };
    }
  });
  const { localizedPage, PAGES, searchRows } = exports;
  assert.equal(localizedPage('appearance')[1], catalog['settings.appearance']);
  assert.equal(localizedPage('storage')[1], catalog['settings.storage']);
  for (const page of Object.keys(PAGES)) assert.ok(localizedPage(page)[2]);
  assert.ok(searchRows(expected[3]).some(row => row[0] === 'cleanup'), `Localized search failed for ${tag}`);
  assert.ok(searchRows(expected[4]).some(row => row[0] === 'cleanup'), 'Localized image cleanup search failed for ' + tag);
  assert.ok(searchRows(catalog['appearance.theme']).some(row => row[0] === 'theme'));
  assert.ok(searchRows(catalog['marketplace.serviceStatus'], true).some(row => row[0] === 'marketplace-updates'));
  assert.ok(searchRows(catalog['settings.updateMode']).some(row => row[0] === 'updmode'));
  assert.ok(searchRows(catalog['settings.updateMode'], true).some(row => row[0] === 'updmode'));
  assert.ok(searchRows(catalog['settings.modList'], true).some(row => row[0] === 'export'));
  // Rollback and automatic pausing exist only in the browser sample.
  for (const [key, id] of [['settings.backupBefore', 'backup'], ['settings.pauseBroken', 'pause'], ['settings.preRelease', 'pre']]) {
    assert.ok(searchRows(catalog[key]).some(row => row[0] === id));
    assert.ok(searchRows(catalog[key], true).every(row => row[0] !== id), `Desktop search offers ${id}`);
  }
  assert.equal(searchRows('   ').length, 0);
  assert.equal(searchRows('unmatchable-123').length, 0);
}
console.log('Settings search checked in all four locales.');
