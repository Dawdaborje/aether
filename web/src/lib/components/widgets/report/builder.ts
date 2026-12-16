/** What the report builder holds, as a `report::query` payload and back, and its answer as cards. */

import type { PivotCard, TableCard } from '../board/types';
import { pivotCard, type ReportData, type Row } from './shape';

export interface Draft {
	model: string;
	/** Group by these, at most two; a date field may have a grain. */
	dimensions: { field: string; grain: string }[];
	fn: 'count' | 'sum' | 'avg' | 'min' | 'max';
	field: string;
	/** `{field: value}` conditions, all of which hold. */
	conditions: { field: string; value: string }[];
	dateField: string;
	period: string;
}

export const emptyDraft = (): Draft => ({
	model: '',
	dimensions: [{ field: '', grain: '' }],
	fn: 'count',
	field: '',
	conditions: [],
	dateField: '',
	period: ''
});

/** The query, or null while something needed is missing. */
export function toQuery(draft: Draft): Record<string, unknown> | null {
	const dimensions = draft.dimensions.filter((d) => d.field);
	if (!draft.model || !dimensions.length || (draft.fn !== 'count' && !draft.field)) return null;
	const filter: Record<string, unknown> = {};
	for (const c of draft.conditions) if (c.field && c.value !== '') filter[c.field] = c.value;
	if (draft.dateField && draft.period) filter[draft.dateField] = { in_period: draft.period };
	return {
		model: draft.model,
		dimensions: dimensions.map((d) => (d.grain ? { field: d.field, grain: d.grain } : d.field)),
		measures: { value: draft.fn === 'count' ? 'count' : { [draft.fn]: draft.field } },
		filter,
		subtotals: dimensions.length > 1
	};
}

export function fromQuery(query: unknown): Draft {
	const q = (query ?? {}) as {
		model?: string;
		dimensions?: (string | { field: string; grain?: string })[];
		measures?: Record<string, unknown>;
		filter?: Record<string, unknown>;
	};
	const draft = emptyDraft();
	draft.model = q.model ?? '';
	const dimensions = (q.dimensions ?? []).map((d) =>
		typeof d === 'string' ? { field: d, grain: '' } : { field: d.field, grain: d.grain ?? '' }
	);
	if (dimensions.length) draft.dimensions = dimensions;
	const measure = Object.values(q.measures ?? {})[0];
	if (measure && typeof measure === 'object') {
		const [fn, field] = Object.entries(measure as Record<string, string>)[0];
		draft.fn = fn as Draft['fn'];
		draft.field = field;
	}
	for (const [field, value] of Object.entries(q.filter ?? {})) {
		const period = (value as { in_period?: string } | null)?.in_period;
		if (period) {
			draft.dateField = field;
			draft.period = period;
		} else draft.conditions.push({ field, value: String(value) });
	}
	return draft;
}

/** Dimension names of a query, in order. */
export const dimensionsOf = (draft: Draft) =>
	draft.dimensions.map((d) => d.field).filter(Boolean);

export function tableCard(data: ReportData, fields: string[], measure: string): TableCard {
	const cell = (row: Row) => Object.fromEntries(fields.map((f) => [f, row[f] ?? '(none)']));
	return {
		kind: 'table',
		title: measure,
		columns: [
			...fields.map((f) => ({ key: f, label: f.replaceAll('_', ' '), type: 'dimension' as const })),
			{ key: 'value', label: measure, type: 'measure' as const }
		],
		rows: data.rows.map((row) => ({
			cells: { ...cell(row), value: row.value },
			keys: Object.fromEntries(fields.map((f) => [f, row[f] ?? null]))
		})),
		totals: { value: data.total.value }
	};
}

/** A two-way table. Column totals are only added up where adding is right. */
export function crossCard(
	data: ReportData,
	rowTotals: ReportData | null,
	fields: string[],
	draft: Draft
): PivotCard {
	const [down, across = ''] = fields;
	const card = pivotCard(data, across ? rowTotals : data, null, down, across, {
		name: 'value',
		label: draft.fn === 'count' ? 'Count' : `${draft.fn} of ${draft.field}`
	});
	if (across) {
		const adds = draft.fn === 'count' || draft.fn === 'sum';
		card.column_totals = card.column_keys.map((_, c) =>
			adds ? card.matrix.reduce((sum, row) => sum + row[c], 0) : (null as unknown as number)
		);
	}
	return card;
}
