export type Renderer = 'layerchart' | 'carbon' | 'tanstack' | 'd3';

const L = { renderer: 'layerchart' } as const;
const LC = { renderer: 'layerchart', carbon: true } as const;
const LCT = { renderer: 'layerchart', carbon: true, tanstack: true } as const;
const LT = { renderer: 'layerchart', tanstack: true } as const;
const C = { renderer: 'carbon' } as const;

/** Default renderer per chart kind; `carbon` / `tanstack` mean that `renderer` override is allowed. */
export const KINDS: Record<string, { renderer: Renderer; carbon?: boolean; tanstack?: boolean }> = {
	bar: LCT,
	stacked_bar: LCT,
	row: LT,
	line: LCT,
	area: LCT,
	pie: LCT,
	donut: LCT,
	scatter: LCT,
	bubble: LCT,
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
	if (override === 'carbon' && entry.carbon) return override;
	if (override === 'tanstack' && entry.tanstack) return override;
	if (override === 'layerchart' && (entry.carbon || entry.tanstack)) return override;
	return entry.renderer;
}

/** The eight resolved `--chart-n` colours, for libraries that need literal values. */
export function chartColors(el: Element = document.documentElement): string[] {
	const style = getComputedStyle(el);
	return Array.from({ length: 8 }, (_, i) => style.getPropertyValue(`--chart-${i + 1}`).trim());
}
