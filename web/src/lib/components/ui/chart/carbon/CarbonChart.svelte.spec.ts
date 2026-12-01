import { afterEach, describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type { DistributionCard, SeriesCard } from '$lib/components/widgets/board/types';
import ChartView from '../ChartView.svelte';

const radar: SeriesCard = {
	kind: 'radar',
	title: 'Skills',
	categories: ['Speed', 'Care', 'Reach'],
	keys: ['speed', 'care', 'reach'],
	series: [{ name: 'Ann', key: 'ann', measure: 'score', values: [3, 5, 4] }],
	dimensions: ['skill']
};

/** Waits until `check` passes; Carbon loads and draws asynchronously. */
async function until(check: () => boolean, ms = 8000) {
	const end = Date.now() + ms;
	while (!check()) {
		if (Date.now() > end) throw new Error('timed out');
		await new Promise((r) => setTimeout(r, 50));
	}
}

const holder = () => document.querySelector<HTMLElement>('.cds--chart-holder');

describe('CarbonChart', () => {
	afterEach(() => document.documentElement.classList.remove('dark'));

	it('mounts a Carbon radar once the library has loaded', async () => {
		const view = await render(ChartView, { card: radar, onsegment: vi.fn() });
		await until(() => !!holder()?.querySelector('svg'));
		expect(document.body.textContent).not.toContain('could not be shown');
		view.unmount();
	});

	it('switches to the dark Carbon theme with the colour mode (RF 2)', async () => {
		const view = await render(ChartView, { card: radar });
		await until(() => holder()?.getAttribute('data-carbon-theme') === 'white');
		document.documentElement.classList.add('dark');
		await until(() => holder()?.getAttribute('data-carbon-theme') === 'g100');
		expect(holder()?.getAttribute('data-carbon-theme')).toBe('g100');
		view.unmount();
	});

	it('drills into the clicked bar with the same segment as LayerChart', async () => {
		const onsegment = vi.fn();
		const bar: SeriesCard = { ...radar, kind: 'bar', renderer: 'carbon' };
		const view = await render(ChartView, { card: bar, onsegment });
		await until(() => document.querySelectorAll('.cds--chart-holder path.bar').length === 3);
		const second = document.querySelectorAll('.cds--chart-holder path.bar')[1];
		second.dispatchEvent(new MouseEvent('click', { bubbles: true }));
		expect(onsegment).toHaveBeenCalledWith({ skill: 'care' }, 'Care');
		view.unmount();
	});

	it('shows the empty state for all-zero data (RF 1)', async () => {
		const box: DistributionCard = {
			kind: 'boxplot',
			title: 'Deal size',
			groups: [],
			measure: 'amount',
			dimensions: ['region']
		};
		const view = await render(ChartView, { card: box });
		expect(document.body.textContent).toContain('No data for this selection');
		view.unmount();
	});
});
