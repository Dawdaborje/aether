import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type {
	BubbleCard,
	Card,
	PivotCard,
	SankeyCard,
	SeriesCard,
	TreemapCard
} from '$lib/components/widgets/board/types';
import ChartView from '../ChartView.svelte';

const tick = () => new Promise((r) => setTimeout(r, 50));
const marks = () => [...document.querySelectorAll<SVGElement>('[data-part="chart.mark"]')];
const mark = (label: string) => marks().find((m) => m.getAttribute('aria-label') === label)!;
const click = (el: Element) => el.dispatchEvent(new MouseEvent('click', { bubbles: true }));

async function show(card: Card) {
	const onsegment = vi.fn();
	const view = await render(ChartView, { card, onsegment });
	await tick();
	return { onsegment, view };
}

const bubble = (over: Partial<BubbleCard> = {}): BubbleCard => ({
	kind: 'bubble',
	title: 'Deals',
	points: [
		{ label: 'North', key: 'n', x: 1, y: 4, size: 10 },
		{ label: 'South', key: 's', x: 3, y: 7, size: 2 }
	],
	axes: { x: 'Count', y: 'Amount', size: 'Margin' },
	dimensions: ['region'],
	...over
});

const heatmap = (over: Partial<PivotCard> = {}): PivotCard => ({
	kind: 'heatmap',
	title: 'Deals',
	rows: ['North', 'South'],
	row_keys: ['n', 's'],
	columns: ['Won', 'Lost'],
	column_keys: ['won', 'lost'],
	matrix: [
		[4, 1],
		[7, 2]
	],
	row_totals: [5, 9],
	column_totals: [11, 3],
	grand: 14,
	measure: 'amount',
	dimensions: ['region', 'stage'],
	...over
});

const sankey = (over: Partial<SankeyCard> = {}): SankeyCard => ({
	kind: 'sankey',
	title: 'Flow',
	nodes: [
		{ level: 0, field: 'region', key: 'n', name: 'North', value: 5 },
		{ level: 0, field: 'region', key: 's', name: 'South', value: 3 },
		{ level: 1, field: 'stage', key: 'won', name: 'Won', value: 6 },
		{ level: 1, field: 'stage', key: 'lost', name: 'Lost', value: 2 }
	],
	links: [
		{ source: 0, target: 2, value: 4 },
		{ source: 0, target: 3, value: 1 },
		{ source: 1, target: 2, value: 2 },
		{ source: 1, target: 3, value: 1 }
	],
	measure: 'amount',
	dimensions: ['region', 'stage'],
	...over
});

const treemap = (over: Partial<TreemapCard> = {}): TreemapCard => ({
	kind: 'treemap',
	title: 'Deals',
	categories: ['North', 'South', 'West'],
	keys: ['n', 's', 'w'],
	series: [{ name: 'Amount', measure: 'amount', values: [4, 7, 2] }],
	dimensions: ['region', null],
	...over
});

const map = (over: Partial<SeriesCard> = {}): SeriesCard => ({
	kind: 'map',
	title: 'Customers',
	categories: ['Sweden', 'Norway', 'Mars'],
	keys: ['SE', 'NO', 'mars'],
	series: [{ name: 'Amount', measure: 'amount', values: [5, 2, 1] }],
	dimensions: ['country', null],
	...over
});

describe('bubble and scatter', () => {
	it('clicking a bubble drills into its group', async () => {
		const { onsegment } = await show(bubble());
		const point = mark('South: Count 3, Amount 7, Margin 2');
		const box = point.getBoundingClientRect();
		point.dispatchEvent(
			new PointerEvent('pointerenter', { clientX: box.x + 2, clientY: box.y + 2, bubbles: true })
		);
		await tick();
		expect(document.body.textContent).toContain('South: Count 3, Amount 7, Margin 2');
		click(point);
		expect(onsegment).toHaveBeenCalledWith({ region: 's' }, 'South');
	});

	it('draws scatter points with one size and a hit target of at least 10px', async () => {
		const { onsegment } = await show(bubble({ kind: 'scatter' }));
		const hits = marks();
		expect(hits).toHaveLength(2);
		const sizes = hits.map((h) => h.getBoundingClientRect().width);
		expect(sizes[0]).toBeCloseTo(sizes[1], 1);
		expect(sizes[0]).toBeGreaterThanOrEqual(9.5);
		click(mark('North: Count 1, Amount 4'));
		expect(onsegment).toHaveBeenCalledWith({ region: 'n' }, 'North');
	});
});

describe('heatmap', () => {
	it('clicking a cell drills into its row and column', async () => {
		const { onsegment } = await show(heatmap());
		click(mark('South · Won: 7'));
		expect(onsegment).toHaveBeenCalledWith({ region: 's', stage: 'won' }, 'South · Won');
	});

	it('clicking a row label drills into the row', async () => {
		const { onsegment } = await show(heatmap());
		click(mark('North'));
		expect(onsegment).toHaveBeenCalledWith({ region: 'n' }, 'North');
	});
});

describe('sankey', () => {
	it('clicking a node drills into its value', async () => {
		const { onsegment } = await show(sankey());
		click(mark('North: 5'));
		expect(onsegment).toHaveBeenCalledWith({ region: 'n' }, 'North');
	});

	it('clicking a band drills into both ends, on a hit target of at least 10px', async () => {
		const { onsegment } = await show(sankey());
		const band = mark('North to Lost: 1');
		expect(Number(band.getAttribute('stroke-width'))).toBeGreaterThanOrEqual(10);
		click(band);
		expect(onsegment).toHaveBeenCalledWith({ region: 'n', stage: 'lost' }, 'North → Lost');
	});
});

describe('treemap', () => {
	it('clicking a tile drills into its category', async () => {
		const { onsegment } = await show(treemap());
		expect(marks()).toHaveLength(3);
		click(mark('South: 7'));
		expect(onsegment).toHaveBeenCalledWith({ region: 's' }, 'South');
	});

	it('nests the second dimension inside the first', async () => {
		const { onsegment } = await show(
			treemap({
				dimensions: ['region', 'stage'],
				series: [
					{ name: 'Won', key: 'won', measure: 'amount', values: [4, 7, 2] },
					{ name: 'Lost', key: 'lost', measure: 'amount', values: [1, 0, 3] }
				]
			})
		);
		expect(marks()).toHaveLength(5);
		click(mark('West · Lost: 3'));
		expect(onsegment).toHaveBeenCalledWith({ region: 'w', stage: 'lost' }, 'West · Lost');
	});
});

describe('map', () => {
	it('clicking a country drills into it and lists what is not a country', async () => {
		const { onsegment } = await show(map());
		expect(marks()).toHaveLength(2);
		// Same equirectangular frame as before: longitude −180…180 and latitude 84…−58 fill the chart.
		const svg = document.querySelector('svg')!.getBoundingClientRect();
		const se = mark('Sweden: 5').getBoundingClientRect();
		expect(se.x + se.width / 2 - svg.x).toBeCloseTo(((18.6 + 180) / 360) * svg.width, 0);
		expect(se.y + se.height / 2 - svg.y).toBeCloseTo(((84 - 60.1) / 142) * svg.height, 0);
		expect(document.querySelectorAll('path.fill-muted')).toHaveLength(1);
		click(mark('Sweden: 5'));
		expect(onsegment).toHaveBeenCalledWith({ country: 'SE' }, 'Sweden');
		expect(document.body.textContent).toContain(
			'Not shown on the map, because they are not countries: Mars.'
		);
	});
});

describe('empty data', () => {
	it.each([
		['bubble', bubble({ points: [] })],
		['scatter', bubble({ kind: 'scatter', points: [] })],
		['heatmap', heatmap({ rows: [], row_keys: [], matrix: [] })],
		['sankey', sankey({ links: [] })],
		['treemap', treemap({ series: [{ name: 'Amount', measure: 'amount', values: [0, 0, 0] }] })],
		['map', map({ categories: [], keys: [], series: [] })],
		['all-zero bubble', bubble({ points: [{ label: 'North', key: 'n', x: 0, y: 0, size: 0 }] })],
		[
			'all-zero heatmap',
			heatmap({
				matrix: [
					[0, 0],
					[0, 0]
				]
			})
		],
		['all-zero map', map({ series: [{ name: 'Amount', measure: 'amount', values: [0, 0, 0] }] })]
	] as [string, Card][])('%s says so', async (_, card) => {
		const { view } = await show(card);
		expect(document.body.textContent).toContain('No data for this selection');
		expect(document.body.textContent).not.toContain('could not be shown');
		view.unmount();
	});
});

describe('keyboard', () => {
	it('shows a focus ring on a transparent hit target', async () => {
		await show(sankey());
		const band = mark('North to Lost: 1');
		expect(band.getAttribute('stroke')).toBe('transparent');
		band.focus();
		expect(document.activeElement).toBe(band);
		expect(band.getAttribute('class')).toContain('focus-visible:stroke-ring');
	});

	it('Enter and Space on a focused mark drill into it', async () => {
		const { onsegment } = await show(heatmap());
		const row = mark('South');
		row.focus();
		row.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
		expect(onsegment).toHaveBeenLastCalledWith({ region: 's' }, 'South');
		const space = new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true });
		mark('North · Lost: 1').dispatchEvent(space);
		expect(space.defaultPrevented).toBe(true);
		expect(onsegment).toHaveBeenLastCalledWith({ region: 'n', stage: 'lost' }, 'North · Lost');
	});
});
