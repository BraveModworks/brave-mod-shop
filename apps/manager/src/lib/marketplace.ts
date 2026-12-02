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

// Display metadata only. No download, signature, compatibility, or activation API.
export const marketplacePage = (offset: number) => invoke<MarketplacePage>('marketplace_page', { offset });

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
