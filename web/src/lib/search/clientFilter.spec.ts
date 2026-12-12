import { describe, expect, it } from 'vite-plus/test';
import { matchesFilter, matchesText } from './clientFilter';

const row = { id: '1', name: 'Ann Lee', country: 'KE', age: 30, note: null, hidden: 'Zebra' };

describe('clientFilter', () => {
	it('free text looks at every value, not only columns', () => {
		expect(matchesText(row, 'zebra')).toBe(true);
		expect(matchesText(row, 'nope')).toBe(false);
		expect(matchesText(row, '  ')).toBe(true);
	});
	it('applies operators', () => {
		expect(matchesFilter(row, { name: { like: 'lee' } })).toBe(true);
		expect(matchesFilter(row, { country: { in: ['ke', 'ug'] } })).toBe(true);
		expect(matchesFilter(row, { country: { nin: ['KE'] } })).toBe(false);
		expect(matchesFilter(row, { age: { between: [20, 40] } })).toBe(true);
		expect(matchesFilter(row, { age: { gt: 30 } })).toBe(false);
		expect(matchesFilter(row, { note: { null: true } })).toBe(true);
		expect(matchesFilter(row, { country: 'KE' })).toBe(true);
	});
	it('combines and / or / not', () => {
		expect(matchesFilter(row, { or: [{ country: 'UG' }, { name: { starts: 'ann' } }] })).toBe(true);
		expect(matchesFilter(row, { and: [{ country: 'KE' }, { not: { age: 30 } }] })).toBe(false);
		expect(matchesFilter(row, {})).toBe(true);
	});
});
