// Writes NOTICES.txt for a Windows release: this project's notices and license,
// then every Rust and web package used to build the manager with its license.
//
// Run from apps/manager after `npm ci`: node scripts/notices.mjs <output file>
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// Development packages whose code still ends up in the interface.
const BUNDLED = ['bits-ui', 'tailwind-variants', '@internationalized/date', 'tailwindcss'];
// Its package.json names none. The package ships the MIT text.
const LICENSES = { 'svelte-toolbelt': 'MIT' };
const LICENSE_FILE = /^(licen[cs]e|copying|copyright|notice|unlicense|ofl)/i;
// For packages that name the MIT license but don't ship its text.
const MIT = (authors) => `MIT License

Copyright (c) ${authors}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.`;
const app = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const root = resolve(app, '../..');
const text = (path) => readFileSync(path, 'utf8').replace(/\r\n?/g, '\n').trim();

function licenses(folder) {
  return readdirSync(folder)
    .filter((name) => LICENSE_FILE.test(name) && statSync(join(folder, name)).isFile())
    .sort()
    .map((name) => text(join(folder, name)))
    .filter(Boolean);
}

function rust() {
  const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--locked',
    '--manifest-path', join(app, 'src-tauri/Cargo.toml'), '--features', 'regular-profile-dev',
    '--filter-platform', 'x86_64-pc-windows-msvc'], { maxBuffer: 256 * 1024 * 1024, encoding: 'utf8' }));
  return metadata.packages
    .filter((p) => p.source)
    .map((p) => ({ name: p.name, version: p.version, license: p.license ?? `see ${p.license_file}`, authors: p.authors.join(', '), texts: licenses(dirname(p.manifest_path)) }));
}

function web() {
  const lock = JSON.parse(readFileSync(join(app, 'package-lock.json'), 'utf8')).packages;
  // Node looks beside the importing package first, then in each folder above it.
  const find = (from, name) => {
    for (let at = from; ; at = at.includes('/node_modules/') ? at.slice(0, at.lastIndexOf('/node_modules/')) : '') {
      const key = `${at ? `${at}/` : ''}node_modules/${name}`;
      if (lock[key]) return key;
      if (!at) return null;
    }
  };
  const seen = new Set();
  const visit = (from, names) => {
    for (const name of names) {
      const key = find(from, name);
      if (!key || seen.has(key)) continue;
      seen.add(key);
      visit(key, Object.keys({ ...lock[key].dependencies, ...lock[key].peerDependencies }));
    }
  };
  visit('', [...Object.keys(lock[''].dependencies), ...BUNDLED]);
  return [...seen].map((key) => {
    const folder = join(app, key);
    const { name, version, license, author } = JSON.parse(readFileSync(join(folder, 'package.json'), 'utf8'));
    return { name, version, license: license ?? LICENSES[name], authors: author?.name ?? author, texts: licenses(folder) };
  });
}

const order = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : a.version < b.version ? -1 : 1);
const crates = rust().sort(order);
const packages = web().sort(order);
const { version } = JSON.parse(readFileSync(join(app, 'package.json'), 'utf8'));
for (const p of [...crates, ...packages]) if (!p.license) throw new Error(`${p.name} ${p.version} names no license.`);

const bare = [];
for (const p of [...crates, ...packages]) {
  if (p.texts.length) continue;
  if (/\bMIT\b/.test(p.license)) p.texts = [MIT(p.authors || `the ${p.name} authors`)];
  else bare.push(`${p.name} ${p.version} (${p.license})`);
}

// Many packages share one text, so print each text once under all its packages.
const texts = new Map();
for (const p of [...crates, ...packages]) {
  for (const body of p.texts) texts.set(body, [...(texts.get(body) ?? []), `${p.name} ${p.version}`]);
}
const list = (items) => items.map((p) => `${p.name} v${p.version} ${p.license}`).join('\n');
const output = [
  `BraveModworks ${version} for Windows x64`,
  text(join(root, 'NOTICE')),
  text(join(root, 'sdk/NOTICE')),
  text(join(root, 'LICENSE')),
  `Source and original project license\nhttps://github.com/BraveModworks/brave-mod-shop/tree/v${version}`,
  'The BraveModworks name, logos and artwork remain the property of their respective holders. BraveModworks is independent of Brave Software.',
  'Manager dependency notices',
  'The following inventory includes dependencies used to build the manager. Some packages and license alternatives may only apply to specific features. Source packages are available from https://crates.io and https://www.npmjs.com by name and version.',
  `Rust packages\n${list(crates)}`,
  `Web packages\n${list(packages)}`,
  'License texts',
  ...[...texts].map(([body, names]) => `${'='.repeat(79)}\n${names.join(', ')}\n${'='.repeat(79)}\n\n${body}`),
].join('\n\n');
writeFileSync(resolve(process.argv[2] ?? 'NOTICES.txt'), `${output}\n`);
console.log(`${crates.length} Rust and ${packages.length} web packages.`);
if (bare.length) console.log(`Listed without a license text: ${bare.join(', ')}`);
