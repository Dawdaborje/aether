import { describe, expect, it } from 'vite-plus/test';
import {
	LAYOUTS,
	cardFromColumns,
	chooseLayout,
	layoutPrefKey,
	offeredLayouts,
	parseLayouts
} from './layouts';

it('builds a card from the columns when the model has none', () => {
	const columns = [
		{ field: 'name', kind: '' },
		{ field: 'status', kind: 'badge' },
		{ field: 'due', kind: 'date' }
	];
	expect(cardFromColumns(columns)).toEqual({
		title: 'name',
		image: undefined,
		badge: 'status',
		date: 'due',
		fields: ['due']
	});
	expect(cardFromColumns([])).toBeNull();
	const company = [
		{ field: 'logo', kind: 'avatar' },
		{ field: 'is_default', kind: 'boolean' },
		{ field: 'name', kind: '' }
	];
	expect(cardFromColumns(company)).toMatchObject({
		title: 'name',
		image: 'logo',
		badge: undefined,
		fields: ['is_default']
	});
});

describe('parseLayouts', () => {
	it('takes a list or a comma-separated attribute, once each, dropping unknown names', () => {
		expect(parseLayouts(['grid', 'table', 'grid', 'nope'])).toEqual(['grid', 'table']);
		expect(parseLayouts('Table, grid ,nope')).toEqual(['table', 'grid']);
		expect(parseLayouts(undefined)).toEqual([]);
	});
});

describe('offeredLayouts', () => {
	it('offers every layout when nobody names any, but only the drawable ones without a card', () => {
		expect(offeredLayouts({ hasCard: true, hasBadge: true, hasDate: true })).toEqual([...LAYOUTS]);
		expect(offeredLayouts({ hasCard: true })).toEqual(['table', 'rows', 'list', 'grid', 'gallery', 'feed']);
		expect(offeredLayouts({ hasCard: false })).toEqual(['table', 'rows']);
	});

	it('lets the page narrow what the model offers', () => {
		expect(offeredLayouts({ page: 'grid,table', model: ['table', 'rows'], hasCard: true })).toEqual(
			['grid', 'table']
		);
		expect(offeredLayouts({ model: ['table', 'gallery'], hasCard: true })).toEqual([
			'table',
			'gallery'
		]);
	});

	it('falls back to the table when nothing named can be drawn', () => {
		expect(offeredLayouts({ page: 'grid', hasCard: false })).toEqual(['table']);
	});
});

describe('chooseLayout', () => {
	const offered = parseLayouts(['table', 'grid']);

	it('prefers the person, then the page, then the model, then the table', () => {
		expect(chooseLayout({ offered, pref: 'grid', page: 'table', model: 'table' })).toBe('grid');
		expect(chooseLayout({ offered, page: 'grid', model: 'table' })).toBe('grid');
		expect(chooseLayout({ offered, model: 'grid' })).toBe('grid');
		expect(chooseLayout({ offered })).toBe('table');
	});

	it('passes over a choice that is not on offer any more', () => {
		expect(chooseLayout({ offered, pref: 'gallery', model: 'grid' })).toBe('grid');
		expect(chooseLayout({ offered: ['grid'], pref: 'gallery' })).toBe('grid');
	});
});

it('keeps the choice per model', () => {
	expect(layoutPrefKey('contact')).toBe('list.layout:contact');
});
