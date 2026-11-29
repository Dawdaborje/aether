import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type { SeriesCard } from '$lib/components/widgets/board/types';
import ChartView from '../ChartView.svelte';

const tick = () => new Promise((r) => setTimeout(r, 50));
const marks = () => [...document.querySelectorAll<SVGGElement>('[data-part="chart.mark"]')];
const shape = (m: Element) => m.querySelector<SVGPathElement>('[data-part="chart.stage"]')!;

const funnel = (values: number[], over: Partial<SeriesCard> = {}): SeriesCard => ({
	kind: 'funnel',
	title: 'Pipeline',
	categories: ['Lead', 'Won', 'Qualified', 'Lost'].slice(0, values.length),
	keys: ['lead', 'won', 'qualified', 'lost'].slice(0, values.length),
	series: [{ name: 'Deals', measure: 'count', values }],
	dimensions: ['stage'],
	...over
});

async function show(card: SeriesCard) {
	const onsegment = vi.fn();
	const view = await render(ChartView, { card, onsegment });
	await tick();
	return { onsegment, view };
}

describe('FunnelChart', () => {
	it('sorts stages from the largest down, one tab stop each', async () => {
		const { view } = await show(funnel([100, 20, 50, 0]));
		const labels = marks().map((m) => m.getAttribute('aria-label'));
		expect(labels).toEqual(['Lead: 100', 'Qualified: 50', 'Won: 20', 'Lost: 0']);
		expect(marks().every((m) => m.getAttribute('tabindex') === '0')).toBe(true);
		view.unmount();
	});

	it("draws each stage as its share of the first, at least 4 %", async () => {
		const { view } = await show(funnel([100, 20, 50, 0]));
		const widths = marks().map((m) => shape(m).getBBox().width);
		expect(widths[1] / widths[0]).toBeCloseTo(0.5, 2);
		expect(widths[2] / widths[0]).toBeCloseTo(0.2, 2);
		expect(widths[3] / widths[0]).toBeCloseTo(0.04, 2);
		view.unmount();
	});

	it('shows the share kept from the stage above', async () => {
		const { view } = await show(funnel([100, 20, 50]));
		const text = document.body.textContent ?? '';
		expect(text).toContain('50%');
		expect(text).toContain('40%');
		view.unmount();
	});

	it('drills into the clicked stage', async () => {
		const { onsegment, view } = await show(funnel([100, 20, 50]));
		marks()[1].dispatchEvent(new MouseEvent('click', { bubbles: true }));
		expect(onsegment).toHaveBeenCalledWith({ stage: 'qualified' }, 'Qualified');
		marks()[2].dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
		expect(onsegment).toHaveBeenLastCalledWith({ stage: 'won' }, 'Won');
		view.unmount();
	});

	it.each([
		['no stages', funnel([])],
		['all-zero stages', funnel([0, 0, 0])]
	])('%s says so', async (_, card) => {
		const { view } = await show(card);
		expect(document.body.textContent).toContain('No data for this selection');
		expect(marks()).toHaveLength(0);
		view.unmount();
	});
});
