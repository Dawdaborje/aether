import { describe, expect, it } from 'vite-plus/test';
import { crossCard, emptyDraft, fromQuery, toQuery } from './builder';
import { reportData } from './shape';

describe('report builder', () => {
	it('waits for what a query needs, and reads a saved one back', () => {
		const draft = emptyDraft();
		draft.model = 'lead';
		expect(toQuery(draft)).toBeNull();
		draft.dimensions = [
			{ field: 'created', grain: 'month' },
			{ field: 'stage', grain: '' }
		];
		draft.fn = 'sum';
		draft.field = 'amount';
		draft.conditions = [{ field: 'team', value: 'north' }];
		draft.dateField = 'created';
		draft.period = 'this_year';
		const query = toQuery(draft);
		expect(query).toMatchObject({
			dimensions: [{ field: 'created', grain: 'month' }, 'stage'],
			measures: { value: { sum: 'amount' } },
			filter: { team: 'north', created: { in_period: 'this_year' } },
			subtotals: true
		});
		expect(fromQuery(query)).toEqual(draft);
	});

	it('adds columns up for sums but not for averages', () => {
		const data = reportData({
			rows: [
				{ a: 'x', b: 'm', value: 2 },
				{ a: 'y', b: 'm', value: 4 }
			],
			total: { value: 6 }
		});
		const draft = { ...emptyDraft(), fn: 'sum' as const, field: 'n' };
		expect(crossCard(data, null, ['a', 'b'], draft).column_totals).toEqual([6]);
		expect(crossCard(data, null, ['a', 'b'], { ...draft, fn: 'avg' }).column_totals).toEqual([null]);
	});
});
