/** Filtering rows in the browser, for lists whose source returns every row and knows nothing of `q` or `filter`. */

type Row = Record<string, unknown>;

const text = (value: unknown): string =>
	value === null || value === undefined
		? ''
		: typeof value === 'object'
			? JSON.stringify(value)
			: String(value as string | number | boolean);

/** Free text: any value of the row, not only the shown columns. */
export function matchesText(row: Row, needle: string): boolean {
	const n = needle.trim().toLowerCase();
	return !n || Object.values(row).some((v) => text(v).toLowerCase().includes(n));
}

function compare(a: unknown, b: unknown): number {
	const x = Number(a);
	const y = Number(b);
	if (a !== '' && b !== '' && Number.isFinite(x) && Number.isFinite(y)) return x - y;
	return text(a).localeCompare(text(b));
}

function matchesOp(actual: unknown, op: string, value: unknown): boolean {
	const a = text(actual).toLowerCase();
	const v = text(value).toLowerCase();
	const raw: unknown[] = Array.isArray(value) ? value : [];
	const list = raw.map((x) => text(x).toLowerCase());
	switch (op) {
		case 'null':
			return (actual === null || actual === undefined || actual === '') === (value !== false);
		case 'ne':
			return a !== v;
		case 'like':
			return a.includes(v);
		case 'nlike':
			return !a.includes(v);
		case 'starts':
			return a.startsWith(v);
		case 'ends':
			return a.endsWith(v);
		case 'in':
			return list.includes(a);
		case 'nin':
			return !list.includes(a);
		case 'between':
			return raw.length === 2 && compare(actual, raw[0]) >= 0 && compare(actual, raw[1]) <= 0;
		case 'gt':
			return compare(actual, value) > 0;
		case 'gte':
			return compare(actual, value) >= 0;
		case 'lt':
			return compare(actual, value) < 0;
		case 'lte':
			return compare(actual, value) <= 0;
		default:
			// An unknown operator never hides a row: the list stays usable.
			return true;
	}
}

/** Evaluate a kernel filter (`chipsToFilter`'s output: `and` / `or` / `not`, `{ field: value }`, `{ field: { op: value } }`). */
export function matchesFilter(
	row: Row,
	filter: Record<string, unknown> | null | undefined
): boolean {
	if (!filter) return true;
	return Object.entries(filter).every(([key, clause]) => {
		if (key === 'and' || key === 'or') {
			const parts = Array.isArray(clause) ? (clause as Row[]) : [];
			if (parts.length === 0) return true;
			return key === 'and'
				? parts.every((p) => matchesFilter(row, p))
				: parts.some((p) => matchesFilter(row, p));
		}
		if (key === 'not') return !matchesFilter(row, clause as Row);
		if (clause !== null && typeof clause === 'object' && !Array.isArray(clause)) {
			return Object.entries(clause as Row).every(([op, value]) => matchesOp(row[key], op, value));
		}
		return clause === null ? matchesOp(row[key], 'null', true) : text(row[key]) === text(clause);
	});
}
