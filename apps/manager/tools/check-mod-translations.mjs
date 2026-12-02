import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import ts from 'typescript';

const source = readFileSync(new URL('../src/lib/fields.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 }
});
const exports = {};
runInNewContext(outputText, { exports, require: () => ({}) });
const { fromGrouped, optionLabel } = exports;
const schema = {
  schemaVersion: 2,
  groups: [{ label: 'Appearance', fields: [
    { key: 'theme', type: 'choice', label: 'Theme', options: ['light', 'dark'], default: 'light' },
    { key: 'accent', type: 'color', label: 'Accent', presets: ['#FFFFFF', '#000000'], default: '#FFFFFF' }
  ] }],
  translations: [{ locale: 'pt-PT', groupLabels: ['Aparência'], fields: [
    { key: 'theme', label: 'Tema', optionLabels: ['Claro', 'Escuro'] },
    { key: 'accent', presetLabels: ['Branco', 'Preto'] }
  ] }]
};
const original = JSON.stringify(schema);
const [group] = fromGrouped(schema, 'pt-PT');
const [theme, accent] = group.fields;
assert.equal(group.label, 'Aparência');
assert.equal(theme.label, 'Tema');
assert.equal(theme.default, 'light');
assert.equal(optionLabel(theme, 'dark'), 'Escuro');
assert.equal(accent.label, 'Accent'); // per-message fallback
assert.equal(accent.presets[1].label, 'Preto');
assert.equal(accent.presets[1].value, '#000000');
const [fallback] = fromGrouped(schema, 'de');
assert.equal(fallback.label, 'Appearance');
assert.equal(optionLabel(fallback.fields[0], 'dark'), 'dark');
assert.equal(JSON.stringify(schema), original, 'Projection must not mutate author schema or values');
assert.equal(optionLabel({ options: ['constructor'], optionLabels: ['Displayed'] }, 'constructor'), 'Displayed');
console.log('Mod catalog locale selection, partial fallback and immutable option/preset values passed.');
