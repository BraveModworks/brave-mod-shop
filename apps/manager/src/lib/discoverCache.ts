// The first page of Discover as it was last time, so it shows without waiting for
// the network. It is display text only: installing always asks the service again.
import { rememberListingIcons, type MarketplaceListing } from './marketplace';

const KEY = 'bmw.lastListings';
const MAX = 20;
const texts = ['id', 'name', 'summary', 'description', 'category', 'repository_url', 'license'] as const;

const valid = (item: unknown): item is MarketplaceListing => {
  if (!item || typeof item !== 'object') return false;
  const listing = item as Record<string, unknown>;
  return texts.every((key) => typeof listing[key] === 'string') && Array.isArray(listing.tags) &&
    Array.isArray(listing.authors) && listing.authors.every((author) => typeof author?.name === 'string');
};

export function lastListings(): MarketplaceListing[] {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    if (!Array.isArray(saved) || saved.length > MAX || !saved.every(valid)) return [];
    rememberListingIcons(saved);
    return saved;
  } catch { return []; }
}

export function rememberListings(listings: MarketplaceListing[]) {
  try { localStorage.setItem(KEY, JSON.stringify(listings.slice(0, MAX))); }
  catch { /* Discover then waits for the service, as it did before. */ }
}
