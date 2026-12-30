import { describe, expect, it } from 'vite-plus/test';
import { formatMs, formatShare, rowName, sortRows, type FigureRow } from './api';

const row = (name: string, over: Partial<FigureRow> = {}): FigureRow => ({
	name,
	label: null,
	count: 1,
	refused: 0,
	errors: 0,
	average_ms: 1,
	median_ms: 1,
	p95_ms: 1,
	p99_ms: 1,
	max_ms: 1,
	database_ms: null,
	database_calls: null,
	...over
});

describe('request figures', () => {
	it('shows a time in the unit people read', () => {
		expect([0, 0.42, 9.97, 31.4, 999.7, 11_805, null].map(formatMs)).toEqual([
			'0 ms',
			'0.4 ms',
			'10 ms',
			'31 ms',
			'1.0 s',
			'11.8 s',
			'–'
		]);
	});

	it('does not round a few errors away', () => {
		expect(formatShare(3, 100_000)).toBe('<0.1%');
		expect(formatShare(0, 10)).toBe('0%');
		expect(formatShare(1, 40)).toBe('2.5%');
		expect(formatShare(1, 0)).toBe('–');
	});

	it('names users and what is behind a placeholder', () => {
		expect(rowName('users:1', 'Ada')).toBe('Ada');
		expect(rowName('(visitor)')).toBe('Visitors, not signed in');
		expect(rowName('GET (no such address)')).toBe('GET An address that does not exist');
	});

	it('sorts by any column, with missing figures last', () => {
		const rows = [
			row('b', { database_ms: null }),
			row('a', { database_ms: 2 }),
			row('c', { database_ms: 9 })
		];
		const names = (key: Parameters<typeof sortRows>[1]) => sortRows(rows, key).map((r) => r.name);
		expect(names('database_ms')).toEqual(['c', 'a', 'b']);
		expect(names('name')).toEqual(['a', 'b', 'c']);
	});
});
