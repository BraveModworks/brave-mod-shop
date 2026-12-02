import { tr, type Message } from './i18n.svelte';
import type { Category, Level, Author } from './sample';

const categories = {
  tabs: 'catalog.cat.tabs', toolbar: 'catalog.cat.toolbar', appearance: 'catalog.cat.appearance',
  productivity: 'catalog.cat.productivity', accessibility: 'catalog.cat.accessibility', other: 'catalog.cat.other'
} as const satisfies Record<Category, Message>;
const regions: Record<string, Message> = {
  vtabs: 'catalog.region.vtabs', tabs: 'catalog.region.tabs', toolbar: 'catalog.region.toolbar',
  address: 'catalog.region.address', ntp: 'catalog.region.ntp', sidebar: 'catalog.region.sidebar',
  downloads: 'catalog.region.downloads', shields: 'catalog.region.shields', reader: 'catalog.region.reader'
};
const levels = { Standard: 'catalog.level.standard', Sensitive: 'catalog.level.sensitive', 'High risk': 'catalog.level.high' } as const satisfies Record<Level, Message>;
const roles = { maintainer: 'catalog.role.maintainer', contributor: 'catalog.role.contributor' } as const;

export const categoryLabel = (category: Category) => tr(categories[category]);
export const regionLabel = (region: string) => tr(Object.hasOwn(regions, region) ? regions[region] : 'catalog.region.browser');
export const levelLabel = (level: Level) => tr(levels[level]);
export function authorLabel(author: Author): string {
  return author.role === 'author' ? author.name : `${author.name} (${tr(roles[author.role])})`;
}
