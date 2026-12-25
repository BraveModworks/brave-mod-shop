import { createPrivateKey, sign } from 'node:crypto';
import { open, readdir, rename, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { createDelta, fetchDeltaBases, maxRuntimeFile, runtimeFiles, sha256 } from './brave-runtime-delta.mjs';

const maxManifest = 16 * 1024;
const maxBindings = 256 * 1024;
const version = /^[1-9][0-9]{0,3}(?:\.(?:0|[1-9][0-9]{0,4})){3}$/;
const sha = /^[0-9a-f]{64}$/;
const domain = Buffer.from('BMW-RUNTIME-COMPAT-V1\0', 'ascii');
// Managers up to 0.3.0 refuse a v1 sidecar that lists anything else.
const capabilities = ['ui.layout.tabs', 'ui.layout.rows', 'ui.tab-groups', 'settings.local'];
// The controller hands the approved stack colors to the adapter in this file.
const stackPalette = 'bmw-stack-palette-v1.rgb';
const sidecarFiles = ['runtime-compat', 'runtime-compat-v2'];

class RuntimeValidationError extends Error {}

async function readBounded(path, max) {
  const file = await open(path, 'r');
  try {
    const info = await file.stat();
    if (!info.isFile() || !info.size || info.size > max) {
      throw new RuntimeValidationError('An input asset is outside its size limit.');
    }
    const bytes = Buffer.alloc(info.size + 1);
    let offset = 0;
    while (offset < bytes.length) {
      const { bytesRead } = await file.read(bytes, offset, bytes.length - offset);
      if (!bytesRead) break;
      offset += bytesRead;
    }
    if (offset !== info.size) throw new RuntimeValidationError('An input asset size changed during verification.');
    return bytes.subarray(0, offset);
  } finally {
    await file.close();
  }
}

function parseJson(bytes) {
  return JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
}

export function compatibilitySidecar(manifestBytes, bindings, expected) {
  const manifest = parseJson(manifestBytes);
  if (!version.test(expected.version) || manifest.version !== expected.version ||
    !Number.isInteger(expected.revision) || expected.revision < 1 || expected.revision > 0xFFFFFFFF ||
    !sha.test(expected.chrome) || !sha.test(expected.brave) ||
    manifest.brave_sha256 !== expected.brave || manifest.chrome_sha256 !== expected.chrome ||
    bindings.sha256 !== expected.chrome || typeof bindings.group_border !== 'boolean') {
    throw new RuntimeValidationError('Runtime metadata does not match the verified build and capabilities.');
  }
  return Buffer.from(JSON.stringify({
    schema_version: 1,
    version: manifest.version,
    revision: expected.revision,
    manifest_sha256: sha256(manifestBytes),
    capabilities,
    group_border: bindings.group_border,
  }) + '\n');
}

/** Stack colors need both ends of the handover, so look for it in the built files. */
export function supportsStackPalette([controller, , adapter]) {
  return controller.includes(stackPalette) && adapter.includes(Buffer.from(stackPalette, 'utf16le'));
}

/** The v2 sidecar repeats v1 and can add stack colors. Older managers never read it. */
export function compatibilitySidecarV2(sidecar, stackColors) {
  const v1 = parseJson(sidecar);
  return Buffer.from(JSON.stringify({
    ...v1,
    schema_version: 2,
    capabilities: stackColors ? [...v1.capabilities, 'ui.theme'] : v1.capabilities,
  }) + '\n');
}

export function signCompatibility(bytes, pem) {
  try {
    if (!pem.trim().startsWith('-----BEGIN PRIVATE KEY-----')) throw new Error();
    const key = createPrivateKey({ key: pem, format: 'pem', type: 'pkcs8' });
    if (key.asymmetricKeyType !== 'ed25519') throw new Error();
    return sign(null, Buffer.concat([domain, bytes]), key);
  } catch {
    throw new RuntimeValidationError('The runtime compatibility signing key must be an Ed25519 PKCS#8 private key.');
  }
}

async function verifyBundle(assets, bindingsPath, expected) {
  const manifestBytes = await readBounded(join(assets, 'runtime.json'), maxManifest);
  const manifest = parseJson(manifestBytes);
  if (Object.keys(manifest).length !== runtimeFiles.length + 3) {
    throw new RuntimeValidationError('Unexpected runtime v1 manifest fields.');
  }
  const bindings = parseJson(await readBounded(bindingsPath, maxBindings));
  const sidecar = compatibilitySidecar(manifestBytes, bindings, expected);
  const targets = await Promise.all(runtimeFiles.map(async ([name, key]) => {
    const bytes = await readBounded(join(assets, name), maxRuntimeFile);
    if (sha256(bytes) !== manifest[key]) throw new RuntimeValidationError('A runtime binary did not match the manifest.');
    return bytes;
  }));
  return { sidecars: [sidecar, compatibilitySidecarV2(sidecar, supportsStackPalette(targets))], targets };
}

async function main([command, assets, bindingsPath, baseMetadataPath]) {
  if (!['stage', 'sign'].includes(command) || !assets || !bindingsPath) {
    throw new RuntimeValidationError('Specify stage or sign, an asset directory, and verified binding metadata.');
  }
  const allowed = new Set(['runtime.json', ...runtimeFiles.map(([name]) => name)]);
  if (command === 'sign') {
    for (const name of sidecarFiles) allowed.add(`${name}.json`);
    allowed.add('runtime-delta.bin');
  }
  for (const entry of await readdir(assets, { withFileTypes: true })) {
    if (!entry.isFile() || !allowed.has(entry.name)) {
      throw new RuntimeValidationError('Unexpected file in runtime assets.');
    }
  }
  const { sidecars, targets } = await verifyBundle(assets, bindingsPath, {
    version: process.env.BRAVE_BUILD,
    revision: Number(process.env.NEXT_REVISION),
    brave: process.env.BRAVE_SHA256,
    chrome: process.env.CHROME_SHA256,
  });
  if (command === 'sign') {
    for (const [index, name] of sidecarFiles.entries()) {
      if (!(await readBounded(join(assets, `${name}.json`), maxManifest)).equals(sidecars[index])) {
        throw new RuntimeValidationError('The staged compatibility metadata changed during verification.');
      }
    }
    const key = process.env.BMS_RUNTIME_COMPAT_SIGNING_KEY;
    if (key) {
      for (const [index, name] of sidecarFiles.entries()) {
        await writeFile(join(assets, `${name}.sig`), signCompatibility(sidecars[index], key), { flag: 'wx' });
      }
    }
    return;
  }
  for (const [index, name] of sidecarFiles.entries()) {
    await writeFile(join(assets, `${name}.json`), sidecars[index], { flag: 'wx' });
  }
  if (baseMetadataPath) {
    try {
      const base = parseJson(await readBounded(baseMetadataPath, 512 * 1024));
      const bases = await fetchDeltaBases(base, process.env.GITHUB_REPOSITORY, process.env.BASE_RELEASE_TAG);
      const delta = createDelta(bases, targets);
      if (delta) {
        const staging = join(assets, 'runtime-delta.tmp');
        await writeFile(staging, delta, { flag: 'wx' });
        await rename(staging, join(assets, 'runtime-delta.bin'));
      }
    } catch {
      console.warn('::notice::The optional runtime delta was unavailable. The verified full bundle is ready.');
    }
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2)).catch(error => {
    const message = error instanceof RuntimeValidationError ? error.message : 'Runtime asset validation did not complete.';
    console.error(`::error::${message}`);
    process.exitCode = 1;
  });
}
