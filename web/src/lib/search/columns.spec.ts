import { describe, expect, it } from 'vite-plus/test';
import { applyColumnChoice, choiceFor } from './columns';

const declared = [{ field: 'title' }, { field: 'stage' }, { field: 'amount' }];
const fields = (list: { field: string }[]) => list.map((c) => c.field);

describe('column choice', () => {
	it('keeps the declared columns without a choice', () => {
		expect(fields(applyColumnChoice(declared, null))).toEqual(['title', 'stage', 'amount']);
	});

	it('reorders and hides', () => {
		const choice = [
			{ field: 'amount', visible: true },
			{ field: 'title', visible: true },
			{ field: 'stage', visible: false }
		];
		expect(fields(applyColumnChoice(declared, choice))).toEqual(['amount', 'title']);
	});

	it('ignores unknown fields and appends unmentioned ones', () => {
		const choice = [
			{ field: 'gone', visible: true },
			{ field: 'stage', visible: true }
		];
		expect(fields(applyColumnChoice(declared, choice))).toEqual(['stage', 'title', 'amount']);
	});

	it('never hides everything', () => {
		const choice = declared.map((c) => ({ field: c.field, visible: false }));
		expect(fields(applyColumnChoice(declared, choice))).toEqual(['title', 'stage', 'amount']);
	});

	it('lists every declared field for the menu', () => {
		expect(choiceFor(declared, [{ field: 'amount', visible: false }])).toEqual([
			{ field: 'amount', visible: false },
			{ field: 'title', visible: true },
			{ field: 'stage', visible: true }
		]);
	});
});
