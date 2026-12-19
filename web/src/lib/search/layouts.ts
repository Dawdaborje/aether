/** The ways a list can be drawn. `table` is the default and the only one that needs nothing else. */
export const LAYOUTS = [
	'table',
	'rows',
	'list',
	'grid',
	'gallery',
	'feed',
	'board',
	'timeline'
] as const;
export type Layout = (typeof LAYOUTS)[number];

/** What a card shows (`view.card` of the model); every name is a field of the model. */
export interface CardSpec {
	title?: string;
	subtitle?: string;
	image?: string;
	badge?: string;
	/** What `timeline` orders and groups by. */
	date?: string;
	fields?: string[];
}

/** A card for a list whose model declares none, from what its columns are. */
export function cardFromColumns(
	columns: { field: string; kind: string }[],
	titleField?: string
): CardSpec | null {
	const of = (...kinds: string[]) => columns.find((column) => kinds.includes(column.kind))?.field;
	const image = of('image', 'avatar');
	// Not a yes/no: a bare "No" in the corner says nothing without its label.
	const badge = of('badge');
	const usable = columns
		.map((column) => column.field)
		.filter((field) => field !== image && field !== badge);
	// The model's title, else a column called a name, else the first.
	const title = [titleField, 'name', 'title'].find((f) => f && usable.includes(f)) ?? usable[0];
	if (!title) return null;
	const fields = columns
		.map((column) => column.field)
		.filter((field) => field !== title && field !== image && field !== badge)
		.slice(0, CARD_FIELDS);
	return { title, image, badge, date: of('date', 'datetime'), fields };
}

/** Where a person's choice of layout for a model is kept (`uiPrefs`). */
export function layoutPrefKey(model: string): string {
	return `list.layout:${model}`;
}

/** Every layout but the two tables draws cards. */
export const needsCard = (layout: Layout): boolean => layout !== 'table' && layout !== 'rows';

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
 * The card layouts are left out when there is no card; `board` also needs its badge and `timeline` its date.
 */
export function offeredLayouts(input: {
	page?: unknown;
	model?: unknown;
	hasCard: boolean;
	hasBadge?: boolean;
	hasDate?: boolean;
}): Layout[] {
	const named = parseLayouts(input.page);
	const base = named.length > 0 ? named : parseLayouts(input.model);
	const wanted = base.length > 0 ? base : [...LAYOUTS];
	const drawable = wanted.filter(
		(layout) =>
			(input.hasCard || !needsCard(layout)) &&
			(layout !== 'board' || input.hasBadge) &&
			(layout !== 'timeline' || input.hasDate)
	);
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
