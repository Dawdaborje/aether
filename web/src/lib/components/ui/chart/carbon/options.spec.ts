import { describe, expect, it } from 'vite-plus/test';
import type {
	DistributionCard,
	NumberCard,
	SankeyCard,
	SeriesCard
} from '$lib/components/widgets/board/types';
import { carbonData, emptyText, percent, pickOf } from './options';

const COLORS = ['c1', 'c2', 'c3', 'c4', 'c5', 'c6', 'c7', 'c8'];

const series = (over: Partial<SeriesCard> = {}): SeriesCard => ({
	kind: 'radar',
	title: 'Skills',
	categories: ['Speed', 'Care'],
	keys: ['speed', 'care'],
	series: [
		{ name: 'Ann', key: 'ann', measure: 'score', values: [3, 5] },
		{ name: 'Bo', key: 'bo', measure: 'score', values: [4, 2] }
	],
	dimensions: ['skill', 'person'],
	...over
});

const number = (over: Partial<NumberCard> = {}): NumberCard => ({
	kind: 'gauge',
	title: 'Sales',
	readings: [{ name: 'sales', label: 'Sales', value: 30, previous: 20, change: 0.5 }],
	target: 120,
	...over
});

const dist = (over: Partial<DistributionCard> = {}): DistributionCard => ({
	kind: 'boxplot',
	title: 'Deal size',
	groups: [
		{ name: 'North', key: 'n', values: [1, 2, 3] },
		{ name: 'South', key: 's', values: [4, 5] }
	],
	measure: 'amount',
	dimensions: ['region'],
	...over
});

const flow: SankeyCard = {
	kind: 'alluvial',
	title: 'Flow',
	nodes: [
		{ level: 0, field: 'from', key: 'a', name: 'A', value: 3 },
		{ level: 1, field: 'to', key: 'a', name: 'A', value: 3 }
	],
	links: [{ source: 0, target: 1, value: 3 }],
	measure: 'count',
	dimensions: ['from', 'to']
};

describe('carbonData', () => {
	it('sets the shared options', () => {
		const { options } = carbonData(series(), 'light', COLORS);
		expect(options.theme).toBe('white');
		expect(options.height).toBe('260px');
		expect(options.toolbar).toEqual({ enabled: false });
		expect(options.data).toEqual({ loading: false });
	});

	it('follows the colour mode (RF 2)', () => {
		expect(carbonData(series(), 'dark', COLORS).options.theme).toBe('g100');
	});

	it('maps groups to the palette in order, cycling after eight (RF 3)', () => {
		const many = series({
			kind: 'combo',
			series: Array.from({ length: 10 }, (_, i) => ({
				name: `S${i}`,
				measure: 'n',
				values: [1, 2]
			}))
		});
		const scale = (
			carbonData(many, 'light', COLORS).options.color as { scale: Record<string, string> }
		).scale;
		expect(scale.S0).toBe('c1');
		expect(scale.S7).toBe('c8');
		expect(scale.S8).toBe('c1');
		expect(scale.S9).toBe('c2');
	});

	it('draws radar from tabular rows and picks by axis name', () => {
		const spec = carbonData(series(), 'light', COLORS);
		expect(spec.component).toBe('RadarChart');
		expect(spec.data[0]).toMatchObject({ group: 'Ann', key: 'Speed', value: 3 });
		expect(spec.data).toHaveLength(4);
		expect(pickOf(spec, 'Care')).toEqual({ segment: { skill: 'care' }, summary: 'Care' });
		expect(pickOf(spec, spec.data[3])).toEqual({
			segment: { skill: 'care', person: 'bo' },
			summary: 'Care · Bo'
		});
	});

	it('lollipop and word cloud read the series shape', () => {
		expect(carbonData(series({ kind: 'lollipop' }), 'light', COLORS).component).toBe(
			'LollipopChart'
		);
		const cloud = carbonData(series({ kind: 'wordcloud' }), 'light', COLORS);
		expect(cloud.data).toEqual([
			expect.objectContaining({ word: 'Speed', value: 3 }),
			expect.objectContaining({ word: 'Care', value: 5 })
		]);
	});

	it('combo draws the first series as bars and the rest as lines unless marked', () => {
		const types = (card: SeriesCard) =>
			carbonData(card, 'light', COLORS).options.comboChartTypes as unknown[];
		expect(types(series({ kind: 'combo' }))).toEqual([
			{ type: 'simple-bar', correspondingDatasets: ['Ann'] },
			{ type: 'line', correspondingDatasets: ['Bo'] }
		]);
		const marked = series({ kind: 'combo' });
		marked.series[1].mark = 'bar';
		expect(types(marked)).toEqual([{ type: 'grouped-bar', correspondingDatasets: ['Ann', 'Bo'] }]);
	});

	it('gauge shows progress, else value / target, with the change as delta', () => {
		expect(carbonData(number(), 'light', COLORS).data).toEqual([
			{ group: 'value', value: 25 },
			{ group: 'delta', value: 50 }
		]);
		expect(percent(number({ progress: 0.4 }))).toBe(40);
		expect(emptyText(number({ target: null }))).toBe('Set a goal to draw this chart.');
	});

	it('meter and bullet read the first reading against the target', () => {
		expect(carbonData(number({ kind: 'meter' }), 'light', COLORS).data).toEqual([
			{ group: 'Sales', value: 25 }
		]);
		const bullet = carbonData(number({ kind: 'bullet' }), 'light', COLORS);
		expect(bullet.data[0]).toMatchObject({ title: 'Sales', value: 30, marker: 120 });
	});

	it('box plot and histogram send raw values per group', () => {
		const box = carbonData(dist(), 'light', COLORS);
		expect(box.component).toBe('BoxplotChart');
		expect(box.data).toHaveLength(5);
		expect(pickOf(box, { group: 'South' })).toEqual({ segment: { region: 's' }, summary: 'South' });
		const hist = carbonData(
			dist({ kind: 'histogram', groups: [dist().groups[0]] }),
			'light',
			COLORS
		);
		expect(hist.component).toBe('HistogramChart');
		expect(hist.data.map((r) => r.value)).toEqual([1, 2, 3]);
	});

	it('alluvial keeps node names unique and picks links and nodes', () => {
		const spec = carbonData(flow, 'light', COLORS);
		const nodes = (spec.options.alluvial as { nodes: { name: string }[] }).nodes;
		expect(nodes.map((n) => n.name)).toEqual(['A (from)', 'A (to)']);
		expect(spec.data[0]).toMatchObject({ source: 'A (from)', target: 'A (to)', value: 3 });
		expect(pickOf(spec, spec.data[0])?.segment).toEqual({ from: 'a', to: 'a' });
		expect(pickOf(spec, { name: 'A (to)' })?.segment).toEqual({ to: 'a' });
	});
});

describe('emptyText (RF 1)', () => {
	it('reports empty and all-zero cards', () => {
		const zero = series();
		zero.series.forEach((s) => (s.values = [0, 0]));
		expect(emptyText(zero)).toBe('No data for this selection');
		expect(emptyText(series({ series: [] }))).toBe('No data for this selection');
		expect(emptyText(dist({ groups: [] }))).toBe('No data for this selection');
		expect(emptyText(number({ readings: [] }))).toBe('No data for this selection');
		expect(emptyText(series())).toBeNull();
	});
});
