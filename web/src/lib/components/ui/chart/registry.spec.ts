import { describe, expect, it } from 'vite-plus/test';
import { KINDS, rendererFor } from './registry';

describe('rendererFor', () => {
	it('picks the default renderer per kind', () => {
		expect(rendererFor('bar')).toBe('layerchart');
		expect(rendererFor('radar')).toBe('carbon');
		expect(rendererFor('funnel')).toBe('d3');
	});

	it('honours the override only when both libraries support the kind', () => {
		expect(rendererFor('bar', 'carbon')).toBe('carbon');
		expect(rendererFor('sankey', 'carbon')).toBe('carbon');
		expect(rendererFor('map', 'carbon')).toBe('layerchart');
		expect(rendererFor('funnel', 'carbon')).toBe('d3');
		expect(rendererFor('radar', 'layerchart')).toBe('carbon');
		expect(rendererFor('bar', 'tanstack')).toBe('tanstack');
		expect(rendererFor('row', 'tanstack')).toBe('tanstack');
		expect(rendererFor('row', 'carbon')).toBe('layerchart');
		expect(rendererFor('treemap', 'tanstack')).toBe('layerchart');
	});

	it('returns null for unknown kinds', () => {
		expect(rendererFor('nope')).toBeNull();
	});

	it('lists every kind in the spec table', () => {
		const kinds = {
			layerchart:
				'bar stacked_bar row line area pie donut scatter bubble heatmap sankey treemap map',
			carbon: 'radar gauge meter bullet boxplot histogram lollipop wordcloud alluvial combo',
			d3: 'funnel'
		};
		for (const [renderer, list] of Object.entries(kinds))
			for (const kind of list.split(' ')) expect(KINDS[kind]?.renderer, kind).toBe(renderer);
	});
});
