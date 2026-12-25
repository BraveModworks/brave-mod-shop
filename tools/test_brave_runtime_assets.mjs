import assert from 'node:assert/strict';
import { generateKeyPairSync, verify } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';
import {
  compatibilitySidecar, compatibilitySidecarV2, signCompatibility, supportsStackPalette,
} from './prepare-brave-runtime-assets.mjs';
import { createDelta, fetchDeltaBases, runtimeFiles, sha256 } from './brave-runtime-delta.mjs';

const expected = {
  version: '159.1.101.63',
  revision: 1,
  brave: '1'.repeat(64),
  chrome: '2'.repeat(64),
};
const manifest = Buffer.from(JSON.stringify({
  version: expected.version,
  brave_sha256: expected.brave,
  chrome_sha256: expected.chrome,
}) + '\r\n');

test('sidecar binds exact v1 bytes and records both valid native capability values', () => {
  for (const group_border of [true, false]) {
    const bytes = compatibilitySidecar(manifest, { sha256: expected.chrome, group_border }, expected);
    assert.deepEqual(JSON.parse(bytes), {
      schema_version: 1,
      version: expected.version,
      revision: 1,
      manifest_sha256: sha256(manifest),
      capabilities: ['ui.layout.tabs', 'ui.layout.rows', 'ui.tab-groups', 'settings.local'],
      group_border,
    });
  }
});

test('v2 adds stack colors only when both built files can hand them over', () => {
  const name = 'bmw-stack-palette-v1.rgb';
  const controller = Buffer.from(`MZ ${name}`);
  const adapter = Buffer.concat([Buffer.from('MZ '), Buffer.from(name, 'utf16le')]);
  const other = Buffer.from('MZ');
  assert.equal(supportsStackPalette([controller, other, adapter]), true);
  assert.equal(supportsStackPalette([controller, other, other]), false);
  assert.equal(supportsStackPalette([other, adapter, adapter]), false);
  assert.equal(supportsStackPalette([adapter, other, controller]), false);

  const v1 = compatibilitySidecar(manifest, { sha256: expected.chrome, group_border: true }, expected);
  const { capabilities, ...rest } = JSON.parse(v1);
  assert.deepEqual(JSON.parse(compatibilitySidecarV2(v1, true)),
    { ...rest, schema_version: 2, capabilities: [...capabilities, 'ui.theme'] });
  assert.deepEqual(JSON.parse(compatibilitySidecarV2(v1, false)), { ...rest, schema_version: 2, capabilities });
});

test('sidecar requires the verified image, explicit boolean, and valid revision', () => {
  for (const [metadata, candidate] of [
    [{ sha256: expected.chrome }, expected],
    [{ sha256: expected.chrome, group_border: 'false' }, expected],
    [{ sha256: expected.brave, group_border: true }, expected],
    [{ sha256: expected.chrome, group_border: true }, { ...expected, revision: 0 }],
    [{ sha256: expected.chrome, group_border: true }, { ...expected, revision: 0x100000000 }],
  ]) {
    assert.throws(() => compatibilitySidecar(manifest, metadata, candidate), /verified build/);
  }
});

test('raw Ed25519 signature covers the fixed domain and exact sidecar bytes', () => {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
  const bytes = compatibilitySidecar(manifest, { sha256: expected.chrome, group_border: false }, expected);
  const signature = signCompatibility(bytes, pem);
  assert.equal(signature.length, 64);
  assert.equal(verify(null, Buffer.concat([Buffer.from('BMW-RUNTIME-COMPAT-V1\0'), bytes]), publicKey, signature), true);
  assert.equal(verify(null, bytes, publicKey, signature), false);
  const altered = Buffer.from(bytes);
  altered[0] ^= 1;
  assert.equal(verify(null, Buffer.concat([Buffer.from('BMW-RUNTIME-COMPAT-V1\0'), altered]), publicKey, signature), false);
  assert.throws(() => signCompatibility(bytes, 'invalid'), /Ed25519 PKCS#8/);
  const wrongKey = generateKeyPairSync('ed448').privateKey.export({ type: 'pkcs8', format: 'pem' });
  assert.throws(() => signCompatibility(bytes, wrongKey), /Ed25519 PKCS#8/);
});

test('delta round-trips exact bytes including range merging, extension and truncation', () => {
  const bases = [Buffer.alloc(4096, 1), Buffer.alloc(1000, 2), Buffer.alloc(1000, 3)];
  const targets = [Buffer.from(bases[0]), Buffer.concat([bases[1], Buffer.alloc(20)]), bases[2].subarray(0, 500)];
  targets[0][100] = 4;
  targets[0][109] = 5;
  targets[0][119] = 6;
  targets[1][1019] = 7;
  const delta = createDelta(bases, targets);
  assert.equal(delta.subarray(0, 9).toString('ascii'), 'BMWDELTA1');
  let cursor = 9;
  for (const [index, target] of targets.entries()) {
    const output = Buffer.alloc(target.length);
    bases[index].copy(output);
    assert.equal(delta.toString('hex', cursor, cursor + 32), sha256(bases[index]));
    assert.equal(delta.readUInt32LE(cursor + 32), output.length);
    const count = delta.readUInt32LE(cursor + 36);
    assert.equal(count, [2, 1, 0][index]);
    cursor += 40;
    for (let record = 0; record < count; record++) {
      const offset = delta.readUInt32LE(cursor);
      const length = delta.readUInt32LE(cursor + 4);
      assert.deepEqual([offset, length], [[[100, 10], [119, 1]], [[1019, 1]], []][index][record]);
      cursor += 8;
      delta.copy(output, offset, cursor, cursor + length);
      cursor += length;
    }
    assert.deepEqual(output, target);
  }
  assert.equal(cursor, delta.length);
});

test('delta falls back to full assets beyond size or range limits', () => {
  const base = Buffer.alloc(5 * 1024 * 1024);
  const target = Buffer.alloc(base.length, 1);
  assert.equal(createDelta([base, base, base], [target, base, base]), null);
  const sparse = Buffer.from(base);
  for (let range = 0; range <= 65536; range++) sparse[range * 10] = 1;
  assert.equal(createDelta([base, base, base], [sparse, base, base]), null);
  const tiny = Buffer.alloc(4);
  assert.equal(createDelta([tiny, tiny, tiny], [tiny, tiny, tiny]), null);
});

test('delta refuses base releases outside the official published feed', async () => {
  const tag = 'runtime-v1-brave-159.1.101.63-r1';
  const repo = 'BraveModworks/brave-mod-shop';
  const release = {
    tag_name: tag,
    html_url: `https://github.com/${repo}/releases/tag/${tag}`,
    draft: false,
    prerelease: true,
    assets: [],
  };
  await assert.rejects(fetchDeltaBases({ ...release, draft: true }, repo, tag), /official feed/);
  await assert.rejects(fetchDeltaBases(release, repo, tag), /invalid metadata/);
});

test('the publication command rechecks both staged bytes and bindings before signing', async t => {
  const temp = await mkdtemp(join(tmpdir(), 'brave-runtime-test-'));
  t.after(() => rm(temp, { recursive: true, force: true }));
  const assets = join(temp, 'assets');
  const bindings = join(temp, 'bindings.json');
  await mkdir(assets);
  const bytes = JSON.parse(manifest);
  for (const [name, field] of runtimeFiles) {
    await writeFile(join(assets, name), name);
    bytes[field] = sha256(name);
  }
  const metadata = group_border => JSON.stringify({ sha256: expected.chrome, group_border });
  await writeFile(bindings, metadata(false));
  await writeFile(join(assets, 'runtime.json'), JSON.stringify(bytes));
  const script = fileURLToPath(new URL('./prepare-brave-runtime-assets.mjs', import.meta.url));
  function run(command, key = '') {
    const result = spawnSync(process.execPath, [script, command, assets, bindings], {
      encoding: 'utf8',
      env: {
        ...process.env,
        BRAVE_BUILD: expected.version,
        BRAVE_SHA256: expected.brave,
        CHROME_SHA256: expected.chrome,
        NEXT_REVISION: String(expected.revision),
        BMS_RUNTIME_COMPAT_SIGNING_KEY: key,
      },
    });
    assert.ifError(result.error);
    return result;
  }

  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
  const signature = join(assets, 'runtime-compat.sig');
  assert.equal(run('stage', pem).status, 0);
  assert.equal(run('sign').status, 0);
  await assert.rejects(readFile(signature), { code: 'ENOENT' });

  await writeFile(bindings, metadata(true));
  assert.match(run('sign', pem).stderr, /metadata changed/);
  await writeFile(bindings, metadata(false));
  const name = runtimeFiles[0][0];
  await writeFile(join(assets, name), 'changed');
  assert.match(run('sign', pem).stderr, /binary did not match/);
  await writeFile(join(assets, name), name);
  await assert.rejects(readFile(signature), { code: 'ENOENT' });

  const v2 = join(assets, 'runtime-compat-v2.json');
  const staged = await readFile(v2);
  await writeFile(v2, compatibilitySidecarV2(staged, true));
  assert.match(run('sign', pem).stderr, /metadata changed/);
  await writeFile(v2, staged);

  assert.equal(run('sign', pem).status, 0);
  for (const file of ['runtime-compat', 'runtime-compat-v2']) {
    const sidecar = await readFile(join(assets, `${file}.json`));
    assert.ok(verify(null, Buffer.concat([Buffer.from('BMW-RUNTIME-COMPAT-V1\0'), sidecar]),
      publicKey, await readFile(join(assets, `${file}.sig`))));
  }
  assert.match(run('sign').stderr, /Unexpected file/);
});
