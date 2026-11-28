import { apiFetch } from '$lib/api/client';
import type { ColumnChoice } from '$lib/pages/pageChrome.svelte';

/**
 * Saved views of a list (`/api/ui/views`, `facets/core_api/src/views_api.rs`): a search, an
 * order and the columns, private or shared with a role or the organization.
 */

/** `private`, `org` or `role:<role>`. */
export type ViewVisibility = string;

export interface SavedView {
	id: string;
	model: string;
	label: string;
	filter: Record<string, unknown>;
	q?: string | null;
	group_by: string[];
	order?: string | null;
	columns?: ColumnChoice[] | null;
	visibility: ViewVisibility;
	is_default: boolean;
	/** The caller made it. */
	mine: boolean;
	/** The caller may change or delete it. */
	can_edit: boolean;
	date_updated?: string | null;
}

export interface ViewInput {
	model: string;
	label: string;
	filter: Record<string, unknown>;
	q?: string | null;
	group_by?: string[];
	order?: string | null;
	columns?: ColumnChoice[] | null;
	visibility?: ViewVisibility;
	is_default?: boolean;
}

async function readError(res: Response, fallback: string): Promise<string> {
	try {
		const body = (await res.json()) as { error?: string };
		return body.error?.trim() || fallback;
	} catch {
		return fallback;
	}
}

/** The views the person may use for `model`, and the id of their default (if any). */
export async function fetchViews(
	model: string
): Promise<{ views: SavedView[]; defaultId: string | null }> {
	const res = await apiFetch(`/api/ui/views?model=${encodeURIComponent(model)}`);
	if (!res.ok) throw new Error(await readError(res, `Views could not be loaded (${res.status}).`));
	const body = (await res.json()) as { views?: SavedView[]; default?: string | null };
	return { views: body.views ?? [], defaultId: body.default ?? null };
}

export async function createView(input: ViewInput): Promise<SavedView> {
	const res = await apiFetch('/api/ui/views', {
		method: 'POST',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify(input)
	});
	if (!res.ok)
		throw new Error(await readError(res, `The view could not be saved (${res.status}).`));
	return ((await res.json()) as { view: SavedView }).view;
}

export async function updateView(id: string, change: Partial<ViewInput>): Promise<SavedView> {
	const res = await apiFetch(`/api/ui/views/${encodeURIComponent(id)}`, {
		method: 'PUT',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify(change)
	});
	if (!res.ok)
		throw new Error(await readError(res, `The view could not be changed (${res.status}).`));
	return ((await res.json()) as { view: SavedView }).view;
}

export async function deleteView(id: string): Promise<void> {
	const res = await apiFetch(`/api/ui/views/${encodeURIComponent(id)}`, { method: 'DELETE' });
	if (!res.ok)
		throw new Error(await readError(res, `The view could not be deleted (${res.status}).`));
}

/** Who a view is for, in words. */
export function audience(visibility: ViewVisibility): string {
	if (visibility === 'org') return 'Everyone';
	if (visibility.startsWith('role:')) return visibility.slice('role:'.length);
	return 'Only me';
}
