/** Turns a `report::query` answer into the cards the board's renderers already draw. */

import type { PivotCard, SeriesCard } from '../board/types';

export type Row = Record<string, unknown>;

export interface ReportData {
	rows: Row[];
	total: Row;
}

/** What a view offers to pick from: `"region, closed_at:Month closed"` (name, optional label). */
export function choices(attr: unknown): { name: string; label: string }[] {
	if (typeof attr !== 'string') return [];
	return attr
		.split(',')
		.map((part) => {
			const [name, label] = part.split(':').map((s) => s.trim());
			return { name, label: label || name.replaceAll('_', ' ') };
		})
		.filter((c) => c.name);
}

export function reportData(data: unknown): ReportData {
	const d = (data ?? {}) as { rows?: unknown; total?: unknown };
	return {
		rows: Array.isArray(d.rows) ? (d.rows as Row[]) : [],
		total: (d.total ?? {}) as Row
	};
}

const num = (v: unknown): number => (Number.isFinite(Number(v)) ? Number(v) : 0);
const label = (v: unknown): string => (v === null || v === undefined || v === '' ? '(none)' : String(v));

/** The distinct values of `field`, in the order the rows have them. */
function keysOf(rows: Row[], field: string): unknown[] {
	const seen = new Map<string, unknown>();
	for (const row of rows) seen.set(JSON.stringify(row[field] ?? null), row[field] ?? null);
	return [...seen.values()];
}

function matrixOf(rows: Row[], down: string, rowKeys: unknown[], across: string, colKeys: unknown[], measure: string) {
	const at = (list: unknown[], v: unknown) =>
		list.findIndex((k) => JSON.stringify(k) === JSON.stringify(v ?? null));
	const matrix = rowKeys.map(() => colKeys.map(() => 0));
	for (const row of rows) {
		const r = at(rowKeys, row[down]);
		const c = across ? at(colKeys, row[across]) : 0;
		if (r >= 0 && c >= 0) matrix[r][c] = num(row[measure]);
	}
	return matrix;
}

/**
 * `cells` is grouped by rows and columns; `rowTotals` and `colTotals` are the same measure grouped
 * by one of them, so averages total correctly. Without `across`, `cells` is its own row total.
 */
export function pivotCard(
	cells: ReportData,
	rowTotals: ReportData | null,
	colTotals: ReportData | null,
	down: string,
	across: string,
	measure: { name: string; label: string }
): PivotCard {
	const rowKeys = keysOf(cells.rows, down);
	const colKeys = across ? keysOf(cells.rows, across) : [null];
	const totalFor = (from: ReportData | null, field: string, key: unknown) =>
		num(from?.rows.find((r) => JSON.stringify(r[field] ?? null) === JSON.stringify(key))?.[measure.name]);
	return {
		kind: 'pivot',
		title: measure.label,
		rows: rowKeys.map(label),
		row_keys: rowKeys,
		columns: across ? colKeys.map(label) : [measure.label],
		column_keys: colKeys,
		matrix: matrixOf(cells.rows, down, rowKeys, across, colKeys, measure.name),
		row_totals: rowKeys.map((k) => totalFor(rowTotals, down, k)),
		column_totals: across ? colKeys.map((k) => totalFor(colTotals, across, k)) : [],
		grand: num(cells.total[measure.name]),
		measure: measure.name,
		dimensions: [down, across || null]
	};
}

/** One category per value of `down`; one series per value of `across`, or one per measure without it. */
export function seriesCard(
	data: ReportData,
	kind: SeriesCard['kind'],
	down: string,
	across: string,
	measures: { name: string; label: string }[]
): SeriesCard {
	const rowKeys = keysOf(data.rows, down);
	const colKeys = across ? keysOf(data.rows, across) : [];
	const series = across
		? colKeys.map((key) => ({
				name: label(key),
				key,
				measure: measures[0].name,
				values: matrixOf(
					data.rows.filter((r) => JSON.stringify(r[across] ?? null) === JSON.stringify(key)),
					down,
					rowKeys,
					'',
					[null],
					measures[0].name
				).map((r) => r[0])
			}))
		: measures.map((m) => ({
				name: m.label,
				measure: m.name,
				values: matrixOf(data.rows, down, rowKeys, '', [null], m.name).map((r) => r[0])
			}));
	return {
		kind,
		title: measures.map((m) => m.label).join(', '),
		categories: rowKeys.map(label),
		keys: rowKeys,
		series,
		dimensions: [down, across || null]
	};
}
