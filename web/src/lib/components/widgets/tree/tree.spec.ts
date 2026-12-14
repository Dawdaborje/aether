import { describe, expect, it } from 'vite-plus/test';
import { canMove, lines } from './tree';

const rows = [
	{ id: 'a' },
	{ id: 'b', parent: 'a' },
	{ id: 'c', parent: 'b' },
	{ id: 'd', parent: 'gone', has_children: true }
];

describe('tree rows', () => {
	it('shows only open branches, and keeps orphans as roots', () => {
		expect(lines(rows, 'parent', new Set()).map((l) => l.id)).toEqual(['a', 'd']);
		const open = lines(rows, 'parent', new Set(['a', 'b']));
		expect(open.map((l) => [l.id, l.depth])).toEqual([
			['a', 0],
			['b', 1],
			['c', 2],
			['d', 0]
		]);
		expect(open[3].branch).toBe(true);
	});

	it('refuses a move into the row own branch or to where it already is', () => {
		expect(canMove(rows, 'parent', 'a', 'c')).toBe(false);
		expect(canMove(rows, 'parent', 'a', 'a')).toBe(false);
		expect(canMove(rows, 'parent', 'b', 'a')).toBe(false);
		expect(canMove(rows, 'parent', 'c', 'a')).toBe(true);
		expect(canMove(rows, 'parent', 'c', null)).toBe(true);
	});
});
