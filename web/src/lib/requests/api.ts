import { apiFetch } from '$lib/api/client';

export type RequestPeriod = 'hour' | 'day' | 'week';

/** Times are in milliseconds; null when nothing was counted. */
export type Figures = {
	count: number;
	refused: number;
	errors: number;
	average_ms: number | null;
	median_ms: number | null;
	p95_ms: number | null;
	p99_ms: number | null;
	max_ms: number;
	database_ms: number | null;
	database_calls: number | null;
};

export type FigureRow = Figures & { name: string; label: string | null };

/** One request: among the slowest, or one that failed. `status` 0 is work outside a request. */
export type SeenRequest = {
	at: number;
	request_id: string;
	method: string;
	route: string;
	status: number;
	ms: number;
	db_ms: number;
	user: string;
	org: string | null;
	cause: string | null;
};

export type RequestReport = {
	from: number;
	counted_from: number | null;
	requests: Figures;
	database: Figures;
	people: number;
	points: { at: number; requests: Figures; database: Figures }[];
	routes: FigureRow[];
	users: FigureRow[];
	orgs: FigureRow[];
	commands: FigureRow[];
	slowest: SeenRequest[];
	failures: SeenRequest[];
};

export async function fetchRequests(period: RequestPeriod): Promise<RequestReport> {
	const res = await apiFetch(`/api/desk/requests?period=${period}`);
	if (!res.ok) throw new Error(`requests ${res.status}`);
	return (await res.json()) as RequestReport;
}

/** `0.4 ms`, `31 ms`, `11.8 s`; a dash without a figure. */
export function formatMs(ms: number | null | undefined): string {
	if (ms === null || ms === undefined || !Number.isFinite(ms)) return '–';
	if (ms >= 999.5) return `${(ms / 1000).toFixed(ms >= 99_950 ? 0 : 1)} s`;
	return `${ms > 0 && ms < 9.95 ? ms.toFixed(1) : Math.round(ms)} ms`;
}

/** `part` of `whole` as a percent; small shares are not rounded away to 0%. */
export function formatShare(part: number, whole: number): string {
	if (!whole) return '–';
	const percent = (part / whole) * 100;
	if (percent > 0 && percent < 0.1) return '<0.1%';
	return `${percent < 10 ? Number(percent.toFixed(1)) : Math.round(percent)}%`;
}

const PLACEHOLDERS: Record<string, string> = {
	'(visitor)': 'Visitors, not signed in',
	'(none)': 'No user: routers, webhooks, jobs, sign-in',
	'(others)': 'All others together',
	'(no such address)': 'An address that does not exist'
};

/** A name for people: the user's, or what a placeholder stands for. */
export function rowName(name: string, label: string | null = null): string {
	if (label) return label;
	for (const [placeholder, words] of Object.entries(PLACEHOLDERS)) {
		if (name.endsWith(placeholder)) return name.replace(placeholder, words);
	}
	return name;
}

export type SortKey =
	| 'name'
	| 'count'
	| 'average_ms'
	| 'p95_ms'
	| 'max_ms'
	| 'database_ms'
	| 'refused'
	| 'errors';

/** Highest first, a missing figure last; names from A to Z. */
export function sortRows(rows: FigureRow[], key: SortKey): FigureRow[] {
	if (key === 'name') {
		return rows.toSorted((a, b) =>
			rowName(a.name, a.label).localeCompare(rowName(b.name, b.label))
		);
	}
	return rows.toSorted((a, b) => (b[key] ?? -1) - (a[key] ?? -1) || b.count - a.count);
}

/** The words under a point of the chart. */
export function pointLabel(at: number, period: RequestPeriod): string {
	const time = new Date(at * 1000);
	const clock = time.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
	if (period !== 'week') return clock;
	return `${time.toLocaleDateString(undefined, { weekday: 'short' })} ${clock}`;
}
