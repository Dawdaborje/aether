import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type { SeriesCard } from '$lib/components/widgets/board/types';
import SeriesChart from './SeriesChart.svelte';

const card = (over: Partial<SeriesCard> = {}): SeriesCard => ({
	kind: 'bar',
	title: 'Deals',
	categories: ['North', 'South', 'West'],
	keys: ['n', 's', 'w'],
	series: [{ name: 'Amount', measure: 'amount', values: [4, 7, 2] }],
	dimensions: ['region', null],
	...over
});

const tick = () => new Promise((r) => setTimeout(r, 50));
const marks = () => [...document.querySelectorAll<SVGElement>('[data-part="chart.mark"]')];

describe('SeriesChart', () => {
	it('clicking the 2nd bar drills into its category', async () => {
		const onsegment = vi.fn();
		await render(SeriesChart, { card: card(), onsegment });
		await tick();
		const bar = marks().find((m) => m.getAttribute('aria-label') === 'South: 7')!;
		expect(bar).toBeTruthy();
		bar.dispatchEvent(new MouseEvent('click', { bubbles: true }));
		expect(onsegment).toHaveBeenCalledWith({ region: 's' }, 'South');
	});

	it('clicking a stacked part drills into its category and series', async () => {
		const onsegment = vi.fn();
		await render(SeriesChart, {
			card: card({
				kind: 'stacked_bar',
				dimensions: ['region', 'stage'],
				series: [
					{ name: 'Won', key: 'won', measure: 'amount', values: [4, 7, 2] },
					{ name: 'Lost', key: 'lost', measure: 'amount', values: [1, 2, 3] }
				]
			}),
			onsegment
		});
		await tick();
		const part = marks().find((m) => m.getAttribute('aria-label') === 'South: Lost · 2')!;
		part.dispatchEvent(new MouseEvent('click', { bubbles: true }));
		expect(onsegment).toHaveBeenCalledWith({ region: 's', stage: 'lost' }, 'South · Lost');
	});

	it('clicking a pie slice drills into its category', async () => {
		const onsegment = vi.fn();
		await render(SeriesChart, { card: card({ kind: 'pie' }), onsegment });
		await tick();
		const slice = marks().find((m) => m.getAttribute('aria-label') === 'West: 2')!;
		slice.dispatchEvent(new MouseEvent('click', { bubbles: true }));
		expect(onsegment).toHaveBeenCalledWith({ region: 'w' }, 'West');
	});

	it('clicking a line point drills into its category', async () => {
		const onsegment = vi.fn();
		await render(SeriesChart, { card: card({ kind: 'line' }), onsegment });
		await tick();
		const point = marks().find((m) => m.getAttribute('aria-label') === 'North: 4')!;
		point.dispatchEvent(new MouseEvent('click', { bubbles: true }));
		expect(onsegment).toHaveBeenCalledWith({ region: 'n' }, 'North');
	});

	it('gives each category of a dense line one wide hit band', async () => {
		const onsegment = vi.fn();
		const n = 30;
		await render(SeriesChart, {
			card: card({
				kind: 'line',
				categories: Array.from({ length: n }, (_, i) => `Day ${i + 1}`),
				keys: Array.from({ length: n }, (_, i) => i + 1),
				series: [
					{
						name: 'A',
						key: 'a',
						measure: 'amount',
						values: Array.from({ length: n }, (_, i) => i)
					},
					{ name: 'B', key: 'b', measure: 'amount', values: Array.from({ length: n }, () => 3) }
				],
				dimensions: ['day', 'stage']
			}),
			onsegment
		});
		await tick();
		const hits = marks();
		expect(hits).toHaveLength(n);
		const band = hits[1].getBoundingClientRect().left - hits[0].getBoundingClientRect().left;
		for (const hit of hits) {
			expect(hit.getBoundingClientRect().width).toBeGreaterThanOrEqual(Math.min(10, band) - 0.5);
		}
		expect(document.querySelectorAll('circle[aria-hidden="true"]')).toHaveLength(n * 2);
		hits[11].dispatchEvent(new MouseEvent('click', { bubbles: true }));
		expect(onsegment).toHaveBeenCalledWith({ day: 12 }, 'Day 12');
	});

	it('draws a target and a guide', async () => {
		await render(SeriesChart, { card: card({ target: 10, guide: 'average' }) });
		await tick();
		expect(document.querySelector('[data-part="chart.target"]')).not.toBeNull();
		expect(document.querySelector('[data-part="chart.guide"]')).not.toBeNull();
	});

	it('says so when there is nothing to draw', async () => {
		const empty = await render(SeriesChart, { card: card({ series: [] }) });
		expect(document.body.textContent).toContain('No data for this selection');
		empty.unmount();
		await render(SeriesChart, {
			card: card({ series: [{ name: 'Amount', measure: 'amount', values: [0, 0, 0] }] })
		});
		expect(document.body.textContent).toContain('No data for this selection');
	});

	it('draws a negative bar below zero and clips a long label', async () => {
		const long = 'مبيعات'.repeat(34).slice(0, 200);
		const { container } = await render(SeriesChart, {
			card: card({
				categories: ['North', long, 'West'],
				series: [{ name: 'Amount', measure: 'amount', values: [4, -3, 2] }]
			})
		});
		await tick();
		const neg = marks().find((m) => m.getAttribute('aria-label')?.endsWith(': -3'))!;
		const pos = marks().find((m) => m.getAttribute('aria-label') === 'North: 4')!;
		// The positive bar ends at the zero line; the negative one starts there.
		expect(neg.getBoundingClientRect().top).toBeGreaterThanOrEqual(
			pos.getBoundingClientRect().bottom - 1
		);
		const box = container.getBoundingClientRect();
		for (const text of container.querySelectorAll('text')) {
			const r = text.getBoundingClientRect();
			expect(r.left).toBeGreaterThanOrEqual(box.left - 1);
			expect(r.right).toBeLessThanOrEqual(box.right + 1);
		}
		expect(container.textContent).not.toContain(long);
	});

	it('a line stops where values are missing instead of falling to zero', async () => {
		const { container } = await render(SeriesChart, {
			card: card({
				kind: 'line',
				series: [{ name: 'Amount', measure: 'amount', values: [4, 7, null as unknown as number] }]
			})
		});
		await tick();
		expect(container.querySelectorAll('circle')).toHaveLength(2);
		const path = container.querySelector('path[stroke-width="2"], path.lc-spline-line')!;
		expect(path.getAttribute('d')).not.toContain('NaN');
	});
});
