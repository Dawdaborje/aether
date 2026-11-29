export type Renderer = 'layerchart' | 'carbon' | 'd3';

const L = { renderer: 'layerchart' } as const;
const LC = { renderer: 'layerchart', carbon: true } as const;
const C = { renderer: 'carbon' } as const;

/** Default renderer per chart kind; `carbon: true` means a `renderer: "carbon"` override is allowed. */
export const KINDS: Record<string, { renderer: Renderer; carbon?: boolean }> = {
	bar: LC,
	stacked_bar: LC,
	row: L,
	line: LC,
	area: LC,
	pie: LC,
	donut: LC,
	scatter: LC,
	bubble: LC,
	heatmap: LC,
	sankey: LC, // Carbon draws it as alluvial
	treemap: LC,
	map: L,
	radar: C,
	gauge: C,
	meter: C,
	bullet: C,
	boxplot: C,
	histogram: C,
	lollipop: C,
	wordcloud: C,
	alluvial: C,
	combo: C,
	funnel: { renderer: 'd3' }
};

export function rendererFor(kind: string, override?: string | null): Renderer | null {
	const entry = KINDS[kind];
	if (!entry) return null;
	if (entry.carbon && (override === 'carbon' || override === 'layerchart')) return override;
	return entry.renderer;
}

/** The eight resolved `--chart-n` colours, for libraries that need literal values. */
export function chartColors(el: Element = document.documentElement): string[] {
	const style = getComputedStyle(el);
	return Array.from({ length: 8 }, (_, i) => style.getPropertyValue(`--chart-${i + 1}`).trim());
}
