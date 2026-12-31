import { createHash } from 'node:crypto';

export const runtimeFiles = [
  ['runtime-controller.exe', 'controller_sha256'],
  ['runtime-launcher.exe', 'launcher_sha256'],
  ['runtime-adapter.dll', 'adapter_sha256'],
];
export const maxRuntimeFile = 32 * 1024 * 1024;
export const maxDelta = 4 * 1024 * 1024;
const maxRanges = 65536;
const mergeGap = 8;
const magic = Buffer.from('BMWDELTA1', 'ascii');

export function sha256(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

function deltaRecord(base, target, remaining) {
  const reconstructed = Buffer.alloc(target.length);
  base.copy(reconstructed);
  const ranges = [];
  let start = -1;
  let end = 0;
  let size = 40;
  for (let offset = 0; offset < target.length; offset++) {
    if (reconstructed[offset] !== target[offset]) {
      if (start === -1) start = offset;
      end = offset + 1;
    }
    if (start !== -1 && (offset + 1 === target.length || offset - end >= mergeGap)) {
      size += 8 + end - start;
      if (size > remaining || ranges.length >= maxRanges) return null;
      ranges.push([start, end]);
      start = -1;
    }
  }
  if (size > remaining) return null;
  const bytes = Buffer.alloc(size);
  Buffer.from(sha256(base), 'hex').copy(bytes);
  bytes.writeUInt32LE(target.length, 32);
  bytes.writeUInt32LE(ranges.length, 36);
  let cursor = 40;
  for (const [from, to] of ranges) {
    bytes.writeUInt32LE(from, cursor);
    bytes.writeUInt32LE(to - from, cursor + 4);
    target.copy(bytes, cursor + 8, from, to);
    bytes.copy(reconstructed, from, cursor + 8, cursor + 8 + to - from);
    cursor += 8 + to - from;
  }
  if (!reconstructed.equals(target)) throw new Error('Delta did not reconstruct its target.');
  return bytes;
}

export function createDelta(bases, targets) {
  if (bases.length !== runtimeFiles.length || targets.length !== runtimeFiles.length ||
    [...bases, ...targets].some(file => !Buffer.isBuffer(file) || !file.length || file.length > maxRuntimeFile)) {
    throw new Error('Invalid runtime file input for delta.');
  }
  const fullBytes = targets.reduce((total, file) => total + file.length, 0);
  const limit = Math.min(maxDelta, fullBytes - 1);
  const parts = [magic];
  let size = magic.length;
  for (const [index, target] of targets.entries()) {
    const record = deltaRecord(bases[index], target, limit - size);
    if (!record) return null;
    parts.push(record);
    size += record.length;
  }
  return Buffer.concat(parts, size);
}

function verifyBaseAsset(release, name, repo, tag) {
  const assets = release.assets.filter(asset => asset.name === name);
  const asset = assets[0];
  if (assets.length !== 1 || asset.state !== 'uploaded' || !Number.isInteger(asset.size) ||
    asset.size < 1 || asset.size > maxRuntimeFile || !/^sha256:[0-9a-f]{64}$/.test(asset.digest) ||
    asset.browser_download_url !== `https://github.com/${repo}/releases/download/${tag}/${name}`) {
    throw new Error('The previous runtime asset is unavailable or has invalid metadata.');
  }
  return asset;
}

async function downloadBaseAsset(asset) {
  const signal = AbortSignal.timeout(60000);
  let response = await fetch(asset.browser_download_url, { redirect: 'manual', signal });
  if (response.status === 302) {
    const destination = new URL(response.headers.get('location'));
    if (destination.origin !== 'https://release-assets.githubusercontent.com' &&
      destination.origin !== 'https://objects.githubusercontent.com') {
      throw new Error('Unexpected base runtime download redirect.');
    }
    await response.body?.cancel();
    response = await fetch(destination, { redirect: 'error', signal });
  }
  if (response.status !== 200 || !response.body) {
    throw new Error('The previous runtime asset could not be downloaded.');
  }
  const bytes = Buffer.alloc(asset.size);
  let received = 0;
  for await (const chunk of response.body) {
    if (received + chunk.length > bytes.length) throw new Error('The previous runtime asset exceeded its declared size.');
    bytes.set(chunk, received);
    received += chunk.length;
  }
  if (received !== bytes.length || `sha256:${sha256(bytes)}` !== asset.digest) {
    throw new Error('The previous runtime asset did not match its published digest.');
  }
  return bytes;
}

export async function fetchDeltaBases(release, repo, tag) {
  if (repo !== 'BraveModworks/brave-mod-shop' ||
    !/^runtime-v1-brave-(?:[0-9]+\.){3}[0-9]+-r[1-9][0-9]*$/.test(tag) ||
    release.tag_name !== tag || release.draft !== false || release.prerelease !== true ||
    release.html_url !== `https://github.com/${repo}/releases/tag/${tag}` || !Array.isArray(release.assets)) {
    throw new Error('The previous runtime release did not match the official feed.');
  }
  return Promise.all(runtimeFiles.map(([name]) => downloadBaseAsset(verifyBaseAsset(release, name, repo, tag))));
}
