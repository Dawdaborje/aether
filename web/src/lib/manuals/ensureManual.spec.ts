import { describe, expect, it } from 'vite-plus/test';
import type { LayoutDef } from '$lib/theme/types';
import { defaultLayout, deskLayout, navbarLayout } from '$lib/components/layout/composed/builtins';
import { ensureManual } from './ensureManual';

const manuals = (def: LayoutDef) =>
	Object.entries(def.regions ?? {}).flatMap(([name, region]) =>
		(region?.blocks ?? []).filter((b) => b.type === 'manual').map(() => name)
	);

describe('ensureManual', () => {
	it('leaves a layout that has a manual block alone', () => {
		const def: LayoutDef = {
			name: 'x',
			chrome: 'composed',
			regions: { sidebar: { blocks: [{ type: 'manual' }] }, topbar: { blocks: [] } }
		};
		expect(ensureManual(def)).toBe(def);
	});

	it('adds one to the first region present among topbar, subbar, banner and sidebar', () => {
		const at = (regions: LayoutDef['regions']) =>
			manuals(ensureManual({ name: 'x', chrome: 'composed', regions }));
		expect(at({ sidebar: { blocks: [] }, topbar: { blocks: [{ type: 'brand' }] } })).toEqual(['topbar']);
		expect(at({ sidebar: { blocks: [] }, banner: { blocks: [] }, subbar: { blocks: [] } })).toEqual(['subbar']);
		expect(at({ sidebar: { blocks: [] }, banner: { blocks: [] } })).toEqual(['banner']);
		expect(at({ footer: { blocks: [] }, sidebar: { blocks: [] } })).toEqual(['sidebar']);
		// No such region: the floating button covers it.
		expect(at({ footer: { blocks: [] } })).toEqual([]);
	});

	it('appends after the existing blocks and does not change the definition it was given', () => {
		const def: LayoutDef = { name: 'x', chrome: 'composed', regions: { topbar: { blocks: [{ type: 'brand' }] } } };
		const out = ensureManual(def);
		expect(out.regions?.topbar?.blocks.map((b) => b.type)).toEqual(['brand', 'manual']);
		expect(def.regions?.topbar?.blocks).toHaveLength(1);
	});

	it('the built-in layouts carry it before the user menu', () => {
		for (const def of [defaultLayout, deskLayout, navbarLayout]) {
			const types = def.regions?.topbar?.blocks.map((b) => b.type) ?? [];
			expect(types.indexOf('manual'), def.name).toBe(types.indexOf('user-menu') - 1);
			expect(ensureManual(def)).toBe(def);
		}
	});
});
