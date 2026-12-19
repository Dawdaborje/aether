import { describe, expect, it } from 'vite-plus/test';
import { find, fresh, insert, move, remove, update, type Block } from './tree';

const b = (id: string, extra = {}): Block => ({ id, type: 'line', ...extra });
const tree = (): Block[] => [
	b('a'),
	b('c', { type: 'columns', left: [b('l')], right: [] }),
	b('z')
];
const ids = (blocks: Block[]): unknown[] =>
	blocks.map((x) =>
		Array.isArray(x.left) ? [x.id, ids(x.left as Block[]), ids(x.right as Block[])] : x.id
	);

describe('editing blocks', () => {
	it('finds, changes and removes one inside a column', () => {
		expect(find(tree(), 'l')?.id).toBe('l');
		expect(find(update(tree(), 'l', { text: 'x' }), 'l')?.text).toBe('x');
		expect(ids(remove(tree(), 'l'))).toEqual(['a', ['c', [], []], 'z']);
	});

	it('removes a setting given as undefined', () => {
		expect('text' in find(update([b('a', { text: 'x' })], 'a', { text: undefined }), 'a')!).toBe(
			false
		);
	});

	it('inserts before a block, at the end, and in a column', () => {
		expect(ids(insert(tree(), [b('n')], { before: 'z' }))).toEqual([
			'a',
			['c', ['l'], []],
			'n',
			'z'
		]);
		expect(ids(insert(tree(), [b('n')], {}))).toEqual(['a', ['c', ['l'], []], 'z', 'n']);
		expect(ids(insert(tree(), [b('n')], { parent: 'c', side: 'right' }))).toEqual([
			'a',
			['c', ['l'], ['n']],
			'z'
		]);
		expect(ids(insert(tree(), [b('n')], { parent: 'c', side: 'left', before: 'l' }))).toEqual([
			'a',
			['c', ['n', 'l'], []],
			'z'
		]);
	});

	it('moves one step within its own list, and stops at the ends', () => {
		expect(ids(move(tree(), 'z', -1))).toEqual(['a', 'z', ['c', ['l'], []]]);
		expect(ids(move(tree(), 'a', -1))).toEqual(ids(tree()));
		expect(ids(move(tree(), 'l', 1))).toEqual(ids(tree()));
	});

	it('gives copies names nobody has, inside columns too', () => {
		const page = tree();
		const [copy] = fresh([page[1]], page);
		const all = [copy.id, (copy.left as Block[])[0].id];
		expect(new Set([...all, 'a', 'c', 'l', 'z']).size).toBe(6);
	});

	it('leaves the original as it was', () => {
		const page = tree();
		insert(remove(update(page, 'l', { x: 1 }), 'a'), [b('n')], { parent: 'c', side: 'left' });
		expect(page).toEqual(tree());
	});
});
