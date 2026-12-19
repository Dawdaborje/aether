/** A block of a page: its settings, and for two columns the blocks in `left` and `right`. */
export interface Block {
	id: string;
	type: string;
	[setting: string]: unknown;
}

export type Side = 'left' | 'right';

/** A place in a page: before a block, or at the end; in a column when `parent` and `side` say so. */
export interface Place {
	parent?: string;
	side?: Side;
	before?: string;
}

const SIDES: Side[] = ['left', 'right'];
const inside = (block: Block, side: Side) =>
	Array.isArray(block[side]) ? (block[side] as Block[]) : null;

/** `change` applied to the page's own list and to every column's, innermost first. */
function each(blocks: Block[], change: (list: Block[], parent?: string, side?: Side) => Block[]) {
	const deep = blocks.map((block) => {
		const sides = SIDES.filter((side) => inside(block, side));
		if (!sides.length) return block;
		return {
			...block,
			...Object.fromEntries(
				sides.map((side) => [side, change(inside(block, side)!, block.id, side)])
			)
		};
	});
	return change(deep);
}

/** Every block, those in columns included. */
export const flat = (blocks: Block[]): Block[] =>
	blocks.flatMap((block) => [block, ...SIDES.flatMap((side) => inside(block, side) ?? [])]);

export const find = (blocks: Block[], id: string | null): Block | undefined =>
	flat(blocks).find((block) => block.id === id);

export const remove = (blocks: Block[], id: string): Block[] =>
	each(blocks, (list) => list.filter((block) => block.id !== id));

export const update = (blocks: Block[], id: string, settings: Record<string, unknown>): Block[] =>
	each(blocks, (list) =>
		list.map((block) =>
			block.id === id
				? (Object.fromEntries(
						Object.entries({ ...block, ...settings }).filter(([, value]) => value !== undefined)
					) as Block)
				: block
		)
	);

export const insert = (blocks: Block[], added: Block[], at: Place): Block[] =>
	each(blocks, (list, parent, side) => {
		if (parent !== at.parent || side !== at.side) return list;
		const index = list.findIndex((block) => block.id === at.before);
		return index < 0 ? [...list, ...added] : list.toSpliced(index, 0, ...added);
	});

export const move = (blocks: Block[], id: string, by: -1 | 1): Block[] =>
	each(blocks, (list) => {
		const from = list.findIndex((block) => block.id === id);
		if (from < 0 || !list[from + by]) return list;
		return list.with(from, list[from + by]).with(from + by, list[from]);
	});

/** Copies with names that no block of `page` has. */
export function fresh(blocks: Block[], page: Block[]): Block[] {
	const taken = new Set(flat(page).map((block) => block.id));
	const name = () => {
		let n = taken.size + 1;
		while (taken.has(`b${n}`)) n++;
		taken.add(`b${n}`);
		return `b${n}`;
	};
	const copy = (block: Block): Block => ({
		...structuredClone(block),
		id: name(),
		...Object.fromEntries(
			SIDES.flatMap((side) => {
				const list = inside(block, side);
				return list ? [[side, list.map(copy)]] : [];
			})
		)
	});
	return blocks.map(copy);
}

/** A table's cells as rows of words; anything else in them is an empty cell. */
export const rowsOf = (value: unknown): string[][] =>
	(Array.isArray(value) ? value : [])
		.filter(Array.isArray)
		.map((row) => row.map((cell) => (typeof cell === 'string' ? cell : '')));

/** The same table with another number of rows and columns. What was typed stays where it was. */
export const resized = (cells: string[][], rows: number, columns: number): string[][] =>
	Array.from({ length: rows }, (_, r) =>
		Array.from({ length: columns }, (_, c) => cells[r]?.[c] ?? '')
	);
