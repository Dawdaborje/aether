import type { LayoutDef, RegionName } from '$lib/theme/types';

/** Where a layout without a `manual` block gets one, in this order. */
const HOSTS: RegionName[] = ['topbar', 'subbar', 'banner', 'sidebar'];

/**
 * The layout with a `manual` block somewhere: unchanged if it has one, else one appended to the first
 * region present among `HOSTS`. Covers theme layouts stored before the block existed.
 */
export function ensureManual(def: LayoutDef): LayoutDef {
	const regions = def.regions ?? {};
	if (Object.values(regions).some((r) => r?.blocks?.some((b) => b.type === 'manual'))) return def;
	const host = HOSTS.find((name) => regions[name]);
	if (!host) return def;
	const region = regions[host]!;
	return {
		...def,
		regions: { ...regions, [host]: { ...region, blocks: [...(region.blocks ?? []), { type: 'manual' }] } }
	};
}
