import type { ColumnChoice } from '$lib/pages/pageChrome.svelte';

/**
 * The declared columns of a list, reordered and filtered by a person's or a view's choice.
 * A choice names fields; one the list does not declare (any more) is ignored, and a declared
 * column the choice does not mention is shown at the end, so a column a plugin adds later
 * appears. If the choice would hide every column, all are shown.
 */
export function applyColumnChoice<T extends { field: string }>(
	declared: T[],
	choice: ColumnChoice[] | null | undefined
): T[] {
	if (!choice || choice.length === 0) return declared;
	const byField = new Map(declared.map((column) => [column.field, column]));
	const mentioned = new Set<string>();
	const ordered: T[] = [];
	for (const entry of choice) {
		const column = byField.get(entry.field);
		if (!column || mentioned.has(entry.field)) continue;
		mentioned.add(entry.field);
		if (entry.visible) ordered.push(column);
	}
	for (const column of declared) {
		if (!mentioned.has(column.field)) ordered.push(column);
	}
	return ordered.length > 0 ? ordered : declared;
}

/** The full choice for the Columns menu: every declared field, in the chosen order. */
export function choiceFor(
	declared: { field: string }[],
	choice: ColumnChoice[] | null | undefined
): ColumnChoice[] {
	const known = new Set(declared.map((column) => column.field));
	const kept = (choice ?? []).filter((entry) => known.has(entry.field));
	const named = new Set(kept.map((entry) => entry.field));
	return [
		...kept,
		...declared
			.filter((column) => !named.has(column.field))
			.map((column) => ({ field: column.field, visible: true }))
	];
}

/** Where a person's column choice for a model is kept (`uiPrefs`). */
export function columnsPrefKey(model: string): string {
	return `list.columns:${model}`;
}
