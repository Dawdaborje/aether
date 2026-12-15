/** Day arithmetic for a `gantt` view. Days are counted in UTC from 1970-01-01. */

import { keyOf } from '$lib/pages/pageContext.svelte';
import type { Row } from '../tree/tree';

export type Scale = 'day' | 'week' | 'month';
/** Pixels per day at each scale. */
export const DAY_WIDTH: Record<Scale, number> = { day: 32, week: 12, month: 4 };

const MS = 86_400_000;

export function dayOf(value: unknown): number | null {
	if (value === null || value === undefined || value === '') return null;
	const time = Date.parse(String(value));
	return Number.isNaN(time) ? null : Math.floor(time / MS);
}

/** `value` moved by whole days, written the way it came (a date, or a date with its time). */
export function shift(value: unknown, days: number): string {
	const text = String(value);
	const moved = new Date(Date.parse(text) + days * MS).toISOString();
	return text.length === 10 ? moved.slice(0, 10) : moved;
}

export interface Bar {
	id: string;
	label: string;
	row: Row;
	start: number;
	end: number;
	depth: number;
	progress: number;
	depends: string[];
}

/** Rows with dates, each parent followed by its children. Rows without a start are left out. */
export function bars(rows: Row[]): Bar[] {
	const made = rows.flatMap((row): (Bar & { parent: string })[] => {
		const start = dayOf(row.start);
		if (start === null) return [];
		return [
			{
				id: keyOf(row.id),
				label: String(row.label ?? keyOf(row.id)),
				row,
				start,
				end: Math.max(start, dayOf(row.end) ?? start),
				depth: 0,
				progress: Math.min(100, Math.max(0, Number(row.progress) || 0)),
				depends: Array.isArray(row.depends_on) ? row.depends_on.map(keyOf) : [],
				parent: row.parent ? keyOf(row.parent) : ''
			}
		];
	});
	const ids = new Set(made.map((b) => b.id));
	const out: Bar[] = [];
	const seen = new Set<string>();
	const walk = (parent: string, depth: number) => {
		for (const bar of made) {
			if ((ids.has(bar.parent) ? bar.parent : '') !== parent || seen.has(bar.id)) continue;
			seen.add(bar.id);
			out.push({ ...bar, depth });
			walk(bar.id, depth + 1);
		}
	};
	walk('', 0);
	return out;
}

/** The labelled marks of the time axis between two days. */
export function ticks(from: number, to: number, scale: Scale): { day: number; label: string }[] {
	const out: { day: number; label: string }[] = [];
	for (let day = from; day <= to; day++) {
		const date = new Date(day * MS);
		const wanted =
			scale === 'day' || (scale === 'week' ? date.getUTCDay() === 1 : date.getUTCDate() === 1);
		if (!wanted) continue;
		out.push({
			day,
			label: date.toLocaleDateString(undefined, {
				timeZone: 'UTC',
				day: scale === 'month' ? undefined : 'numeric',
				month: scale === 'day' ? undefined : 'short',
				year: scale === 'month' ? 'numeric' : undefined
			})
		});
	}
	return out;
}
