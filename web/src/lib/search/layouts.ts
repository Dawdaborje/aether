/** The ways a list can be drawn. `table` is the default and the only one that needs nothing else. */
export const LAYOUTS = ['table', 'rows', 'grid', 'gallery'] as const;
export type Layout = (typeof LAYOUTS)[number];

/** What a card shows (`view.card` of the model); every name is a field of the model. */
export interface CardSpec {
	title?: string;
	subtitle?: string;
	image?: string;
	badge?: string;
	fields?: string[];
}

/** Where a person's choice of layout for a model is kept (`uiPrefs`). */
export function layoutPrefKey(model: string): string {
	return `list.layout:${model}`;
}

export const needsCard = (layout: Layout): boolean => layout === 'grid' || layout === 'gallery';

function one(raw: unknown): Layout | null {
	const name = typeof raw === 'string' ? raw.trim().toLowerCase() : '';
	return (LAYOUTS as readonly string[]).includes(name) ? (name as Layout) : null;
}

/** `["table","grid"]` or `"table, grid"` (a page attribute): the layouts named, in order, once each, unknown names dropped. */
export function parseLayouts(raw: unknown): Layout[] {
	const items = Array.isArray(raw) ? raw : typeof raw === 'string' ? raw.split(',') : [];
	const out: Layout[] = [];
	for (const item of items) {
		const layout = one(item);
		if (layout && !out.includes(layout)) out.push(layout);
	}
	return out;
}

/**
 * The layouts a person can switch between: the page's `layouts`, else the model's, else all of them.
 * `grid` and `gallery` are left out when there is no card to draw.
 */
export function offeredLayouts(input: {
	page?: unknown;
	model?: unknown;
	hasCard: boolean;
}): Layout[] {
	const named = parseLayouts(input.page);
	const base = named.length > 0 ? named : parseLayouts(input.model);
	const wanted = base.length > 0 ? base : [...LAYOUTS];
	const drawable = wanted.filter((layout) => input.hasCard || !needsCard(layout));
	return drawable.length > 0 ? drawable : ['table'];
}

/**
 * The layout a list opens in: the person's own choice, then the page's `layout`, then the model's,
 * then `table`. A choice that is not on offer (any more) is passed over.
 */
export function chooseLayout(input: {
	offered: Layout[];
	pref?: unknown;
	page?: unknown;
	model?: unknown;
}): Layout {
	for (const raw of [input.pref, input.page, input.model, 'table']) {
		const layout = one(raw);
		if (layout && input.offered.includes(layout)) return layout;
	}
	return input.offered[0] ?? 'table';
}

/** At most this many extra fields on a card. */
export const CARD_FIELDS = 4;
