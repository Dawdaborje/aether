/** The flat rows of a `tree` view, arranged by their `parent`. */

import { keyOf } from '$lib/pages/pageContext.svelte';

export type Row = Record<string, unknown>;

export interface TreeLine {
	id: string;
	parent: string | null;
	row: Row;
	depth: number;
	/** It has rows under it, loaded or not. */
	branch: boolean;
	open: boolean;
}

export const parentOf = (row: Row, field: string): string | null =>
	row[field] === null || row[field] === undefined || row[field] === '' ? null : keyOf(row[field]);

/** The visible lines, top to bottom. A row whose parent is not among the rows is a root. */
export function lines(rows: Row[], field: string, open: Set<string>): TreeLine[] {
	const ids = new Set(rows.map((r) => keyOf(r.id)));
	const children = new Map<string | null, Row[]>();
	for (const row of rows) {
		const parent = parentOf(row, field);
		const key = parent && ids.has(parent) ? parent : null;
		children.set(key, [...(children.get(key) ?? []), row]);
	}
	const out: TreeLine[] = [];
	const seen = new Set<string>();
	const walk = (parent: string | null, depth: number) => {
		for (const row of children.get(parent) ?? []) {
			const id = keyOf(row.id);
			if (seen.has(id)) continue;
			seen.add(id);
			const branch = children.has(id) || row.has_children === true;
			const isOpen = branch && open.has(id);
			out.push({ id, parent, row, depth, branch, open: isOpen });
			if (isOpen) walk(id, depth + 1);
		}
	};
	walk(null, 0);
	return out;
}

/** Whether `id` may move under `target`: not onto itself, its own branch or where it already is. */
export function canMove(rows: Row[], field: string, id: string, target: string | null): boolean {
	const parents = new Map(rows.map((r) => [keyOf(r.id), parentOf(r, field)]));
	if ((parents.get(id) ?? null) === target) return false;
	const seen = new Set<string>();
	for (let at = target; at && !seen.has(at); at = parents.get(at) ?? null) {
		if (at === id) return false;
		seen.add(at);
	}
	return true;
}
