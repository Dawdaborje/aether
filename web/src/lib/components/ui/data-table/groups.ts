/**
 * Rows are already in group order. Each row gets a heading per field in `fields` where its value
 * starts a new group; headings can be folded and show how many rows they hold.
 */
export interface Groups<T> {
	fields: string[];
	title: (field: string) => string;
	value: (row: T, field: string) => string;
}

export interface GroupHeadingItem {
	kind: 'heading';
	id: string;
	depth: number;
	title: string;
	label: string;
	count: number;
}

export type GroupItem<R> = GroupHeadingItem | { kind: 'row'; row: R };

/** What is on screen: headings and rows, without whatever sits under a folded heading. */
export function groupItems<R, T>(
	rows: R[],
	dataOf: (row: R) => T,
	groups: Groups<T> | undefined,
	folded: Record<string, boolean>
): GroupItem<R>[] {
	if (!groups) return rows.map((row) => ({ kind: 'row', row }));
	const idOf = (path: string[], depth: number) => path.slice(0, depth + 1).join('\u0000');
	const paths = rows.map((row) => groups.fields.map((field) => groups.value(dataOf(row), field)));
	const counts = new Map<string, number>();
	for (const path of paths) {
		for (let d = 0; d < path.length; d++) {
			counts.set(idOf(path, d), (counts.get(idOf(path, d)) ?? 0) + 1);
		}
	}
	const out: GroupItem<R>[] = [];
	let previous: string[] = [];
	rows.forEach((row, i) => {
		const path = paths[i]!;
		let start = 0;
		while (start < path.length && path[start] === previous[start]) start++;
		// A heading or row hides while any group above it is folded.
		const hiddenBelow = (depth: number) =>
			path.slice(0, depth).some((_, d) => folded[idOf(path, d)]);
		for (let d = start; d < path.length; d++) {
			if (hiddenBelow(d)) break;
			out.push({
				kind: 'heading',
				id: idOf(path, d),
				depth: d,
				title: groups.title(groups.fields[d]!),
				label: path[d]!,
				count: counts.get(idOf(path, d)) ?? 0
			});
		}
		previous = path;
		if (!hiddenBelow(path.length)) out.push({ kind: 'row', row });
	});
	return out;
}
