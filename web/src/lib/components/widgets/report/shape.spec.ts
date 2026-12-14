import { describe, expect, it } from 'vite-plus/test';
import { choices, pivotCard, reportData, seriesCard } from './shape';

const cells = reportData({
	rows: [
		{ region: 'north', stage: 'won', amount: 10 },
		{ region: 'north', stage: null, amount: 30 },
		{ region: 'south', stage: 'won', amount: 5 }
	],
	total: { amount: 15 }
});
const measure = { name: 'amount', label: 'Amount' };

describe('report shapes', () => {
	it('reads the offered choices', () => {
		expect(choices('region, closed_at:Month closed,')).toEqual([
			{ name: 'region', label: 'region' },
			{ name: 'closed_at', label: 'Month closed' }
		]);
		expect(choices(undefined)).toEqual([]);
	});

	it('pivots rows into a matrix, with totals taken from their own groupings', () => {
		const card = pivotCard(
			cells,
			reportData({ rows: [{ region: 'north', amount: 20 }, { region: 'south', amount: 5 }] }),
			reportData({ rows: [{ stage: 'won', amount: 7.5 }, { stage: null, amount: 30 }] }),
			'region',
			'stage',
			measure
		);
		expect(card.columns).toEqual(['won', '(none)']);
		expect(card.matrix).toEqual([
			[10, 30],
			[5, 0]
		]);
		expect(card.row_totals).toEqual([20, 5]);
		expect(card.column_totals).toEqual([7.5, 30]);
		expect(card.grand).toBe(15);
	});

	it('draws one series per column value, or one per measure', () => {
		const split = seriesCard(cells, 'bar', 'region', 'stage', [measure]);
		expect(split.series.map((s) => [s.name, s.values])).toEqual([
			['won', [10, 5]],
			['(none)', [30, 0]]
		]);
		const plain = seriesCard(
			reportData({ rows: [{ region: 'north', amount: 40 }] }),
			'line',
			'region',
			'',
			[measure]
		);
		expect(plain.series[0].values).toEqual([40]);
		expect(plain.categories).toEqual(['north']);
	});
});
