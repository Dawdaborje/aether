import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type { BubbleCard, SeriesCard } from '$lib/components/widgets/board/types';
import TanStackChart from './TanStackChart.svelte';

const card = (over: Partial<SeriesCard> = {}): SeriesCard => ({
	kind: 'bar',
	title: 'Deals',
	categories: ['North', 'South', 'West'],
	keys: ['n', 's', 'w'],
	series: [
		{ name: 'Won', key: 'won', measure: 'amount', values: [4, 7, 2] },
		{ name: 'Lost', key: 'lost', measure: 'amount', values: [1, 2, 3] }
	],
	dimensions: ['region', 'stage'],
	target: 5,
	guide: 'average',
	...over
});

const surface = () => document.querySelector<SVGElement>('[data-part="chart.tanstack"] svg');

/** Keyboard activation: the chart focuses its first point, Enter selects it. */
async function selectFirst() {
	const el = document.querySelector<HTMLElement>('[data-part="chart.tanstack"] [tabindex="0"]')!;
	el.focus();
	el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
	await new Promise((r) => setTimeout(r, 50));
}

describe('TanStackChart', () => {
	for (const kind of ['bar', 'stacked_bar', 'row', 'line', 'area', 'pie', 'donut'] as const) {
		it(`draws ${kind} and selecting a mark drills down`, async () => {
			const onsegment = vi.fn();
			await render(TanStackChart, { card: card({ kind }), onsegment });
			await vi.waitFor(() =>
				expect(surface()?.querySelectorAll('path, rect, circle').length).toBeGreaterThan(0)
			);
			await selectFirst();
			expect(onsegment).toHaveBeenCalled();
			expect(onsegment.mock.calls[0][0]).toHaveProperty('region');
		});
	}

	for (const kind of ['scatter', 'bubble'] as const) {
		it(`draws ${kind}`, async () => {
			const points: BubbleCard = {
				kind,
				title: 'Deals',
				points: [
					{ label: 'North', key: 'n', x: 1, y: 2, size: 3 },
					{ label: 'South', key: 's', x: 4, y: 5, size: 9 }
				],
				axes: { x: 'count', y: 'value', size: 'deals' },
				dimensions: ['region']
			};
			const onsegment = vi.fn();
			await render(TanStackChart, { card: points, onsegment });
			await vi.waitFor(() =>
				expect(surface()?.querySelectorAll('circle, path').length).toBeGreaterThan(1)
			);
			await selectFirst();
			expect(onsegment.mock.calls[0]?.[0]).toHaveProperty('region');
		});
	}

	it('says so when there is nothing to draw', async () => {
		const screen = await render(TanStackChart, { card: card({ categories: [], series: [] }) });
		await expect.element(screen.getByText('No data for this selection')).toBeInTheDocument();
	});
});
