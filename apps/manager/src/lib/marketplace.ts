import { invoke } from '@tauri-apps/api/core';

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
};

export type MarketplacePage = {
  listings: MarketplaceListing[];
  nextOffset: number | null;
};

export type MarketplaceDetails = {
  listing: MarketplaceListing;
  releases: { version: string; changelog: string | null }[] | null;
};

// Service responses are display metadata and availability signals.
export const marketplacePage = (offset: number) => invoke<MarketplacePage>('marketplace_page', { offset });
export const marketplaceListing = (id: string) => invoke<MarketplaceDetails>('marketplace_listing', { id });
export const marketplaceStatus = () => invoke<{ distributionAdvertised: boolean }>('marketplace_status');

export function marketplaceError(reason: unknown) {
  if (reason === 'unsupported') return 'marketplace.unsupported';
  if (reason === 'busy') return 'marketplace.busy';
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
