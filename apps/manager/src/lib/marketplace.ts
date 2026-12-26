import { invoke } from '@tauri-apps/api/core';
import type { Status } from './api';

export type MarketplaceListing = {
  id: string;
  name: string;
  summary: string;
  description: string;
  category: string;
  authors: { name: string }[];
  repository_url: string;
  license: string;
  tags: string[];
  icon_path?: string | null;
  icon_alt?: string | null;
};

export type MarketplacePage = {
  listings: MarketplaceListing[];
  nextOffset: number | null;
};

export type VerifiedBuild = {
  brave: string;
  platform: string;
};

export type MarketplaceRelease = {
  id?: string;
  version: string;
  channel?: 'stable' | 'beta' | 'alpha';
  changelog: string | null;
  sha256?: string;
  byte_length?: number;
  capabilities?: string[];
  verified_builds?: VerifiedBuild[];
};

export type MarketplaceDetails = {
  listing: MarketplaceListing;
  releases: MarketplaceRelease[] | null;
};

export type MarketplaceStatus = {
  distributionAdvertised: boolean;
  downloadsAdvertised: boolean;
};

const iconCache = new Map<string, Promise<string | null>>();
const ICON_PATH = /^\/media\/[0-9a-f]{64}\.(?:png|jpg|webp)$/;

// In-memory icon lookup table keyed by mod ID so Installed / Preview views
// can show reviewed store logos once discovered without extra network calls.
const knownIcons = new Map<string, { path: string; alt: string | null }>();

export function rememberListingIcons(listings: MarketplaceListing[]) {
  for (const item of listings) {
    if (item.icon_path && ICON_PATH.test(item.icon_path)) {
      knownIcons.set(item.id, { path: item.icon_path, alt: item.icon_alt ?? null });
    }
  }
}

export function knownIconFor(id: string): { path: string; alt: string | null } | null {
  return knownIcons.get(id) ?? null;
}

// The manager runs one request per command and refuses the others as busy. Views
// overlap, so calls wait their turn here instead of losing their answer.
const turns = new Map<string, Promise<unknown>>();
function inTurn<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const call = (turns.get(command) ?? Promise.resolve()).then(() => invoke<T>(command, args));
  turns.set(command, call.catch(() => {}));
  return call;
}

// Service responses are display metadata, availability signals, and reviewed downloads.
export const marketplacePage = async (offset: number) => {
  const page = await inTurn<MarketplacePage>('marketplace_page', { offset });
  rememberListingIcons(page.listings);
  return page;
};
export const marketplaceListing = async (id: string) => {
  const details = await inTurn<MarketplaceDetails>('marketplace_listing', { id });
  rememberListingIcons([details.listing]);
  return details;
};
export const marketplaceStatus = () => inTurn<MarketplaceStatus>('marketplace_status');
export const marketplaceInstall = (id: string, versionId: string) =>
  invoke<Status | null>('marketplace_install', { id, versionId });

export function marketplaceIcon(path?: string | null): Promise<string | null> {
  if (!path || !ICON_PATH.test(path)) return Promise.resolve(null);
  let pending = iconCache.get(path);
  if (!pending) {
    pending = invoke<string>('marketplace_icon', { path }).catch(() => {
      iconCache.delete(path);
      return null;
    });
    iconCache.set(path, pending);
  }
  return pending;
}

function parseSemver(version: string) {
  const clean = version.trim().replace(/^v/, '');
  const [core, pre = ''] = clean.split('-', 2);
  const parts = core.split('.').map((n) => Number.parseInt(n, 10));
  if (parts.length < 3 || parts.some(Number.isNaN)) return null;
  return { major: parts[0], minor: parts[1], patch: parts[2], pre };
}

/** Positive if `a > b`, negative if `a < b`, 0 if equal. */
export function compareSemver(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  if (!pa || !pb) return a.localeCompare(b, undefined, { numeric: true });
  if (pa.major !== pb.major) return pa.major - pb.major;
  if (pa.minor !== pb.minor) return pa.minor - pb.minor;
  if (pa.patch !== pb.patch) return pa.patch - pb.patch;
  if (!pa.pre && !pb.pre) return 0;
  if (!pa.pre) return 1;
  if (!pb.pre) return -1;
  const x = pa.pre.split('.');
  const y = pb.pre.split('.');
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    const xi = x[i];
    const yi = y[i];
    if (xi === undefined) return -1;
    if (yi === undefined) return 1;
    const nx = /^\d+$/.test(xi) ? Number(xi) : null;
    const ny = /^\d+$/.test(yi) ? Number(yi) : null;
    if (nx !== null && ny !== null) {
      if (nx !== ny) return nx - ny;
    } else if (nx !== null) return -1;
    else if (ny !== null) return 1;
    else if (xi !== yi) return xi.localeCompare(yi);
  }
  return 0;
}

export type InstallableRelease = MarketplaceRelease & { id: string };

/** The highest version that can be installed, whatever order the service lists them in. */
export function latestRelease(releases: MarketplaceRelease[] | null): InstallableRelease | null {
  return (releases ?? [])
    .filter((release): release is InstallableRelease => !!release.id)
    .reduce<InstallableRelease | null>((best, release) =>
      best && compareSemver(best.version, release.version) >= 0 ? best : release, null);
}

export function marketplaceError(reason: unknown) {
  if (reason === 'unsupported' || reason === 'marketplace.unsupported') return 'marketplace.unsupported';
  if (reason === 'busy' || reason === 'marketplace.busy') return 'marketplace.busy';
  if (reason === 'notFound' || reason === 'marketplace.listingMissing') return 'marketplace.listingMissing';
  return 'marketplace.unavailable';
}

export function appendListings(previous: MarketplaceListing[], page: MarketplaceListing[]): MarketplaceListing[] {
  const entries = new Map(previous.map(item => [item.id, item]));
  for (const item of page) entries.set(item.id, item);
  return [...entries.values()];
}

export function searchListings(listings: MarketplaceListing[], query: string): MarketplaceListing[] {
  const term = query.trim().toLocaleLowerCase();
  return listings.filter(item => !term || [
    item.name, item.summary, item.category, ...item.tags, ...item.authors.map(author => author.name)
  ].join(' ').toLocaleLowerCase().includes(term));
}
