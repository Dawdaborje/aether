import type { PageChrome } from '$lib/pages/pageChrome.svelte';
import { chipsFromFilterJson } from './urlState';
import type { SavedView } from './viewsApi';

/** Put a saved view's search, order and columns on the page. */
export function applyView(chrome: PageChrome, view: SavedView) {
	chrome.setOrder(view.order ?? null);
	if (view.columns && view.columns.length > 0) chrome.setColumns(view.columns);
	chrome.groupBy = view.group_by ?? [];
	chrome.setChips(chipsFromFilterJson(view.filter, view.q));
}
