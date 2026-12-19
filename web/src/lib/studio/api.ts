import { apiFetch } from '$lib/api/client';

export interface MigrationRow {
	version: string;
	/** `changed`: applied, but the file shipped now differs; `unknown`: applied, not shipped by this build. */
	state: 'applied' | 'pending' | 'changed' | 'unknown';
	applied_at: string | null;
}

export interface DatabaseSchema {
	label: string;
	namespace: string;
	database: string;
	migrations: MigrationRow[];
	tables: string[];
}

export interface Schema {
	databases: DatabaseSchema[];
}

async function failure(res: Response, fallback: string): Promise<Error> {
	const body = (await res.json().catch(() => null)) as { error?: string } | null;
	return new Error(body?.error ?? `${fallback} (${res.status}).`);
}

/** Migrations and tables: the organization's database, and for super users the core one too. */
export async function fetchSchema(org: string): Promise<Schema> {
	const res = await apiFetch(`/api/ui/schema?org=${encodeURIComponent(org)}`);
	if (!res.ok) throw await failure(res, 'Could not read the schema');
	return (await res.json()) as Schema;
}

export interface CallOutcome {
	status: number;
	/** Round trip, in milliseconds. */
	ms: number;
	/** The parsed JSON answer, or the raw text when it is not JSON. */
	body: unknown;
}

/**
 * `POST /api/plugins/<plugin>/<function>` as the signed-in person, under their roles and the rules.
 * Unlike `callPlugin`, a failure is just an outcome to show: no page error is raised.
 */
export async function callFunction(
	plugin: string,
	fn: string,
	payload: unknown
): Promise<CallOutcome> {
	const started = performance.now();
	const res = await apiFetch(
		`/api/plugins/${encodeURIComponent(plugin)}/${encodeURIComponent(fn)}`,
		{
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(payload)
		}
	);
	const text = await res.text();
	let body: unknown = text;
	try {
		body = text ? JSON.parse(text) : null;
	} catch {
		// Not JSON: show the text as it came.
	}
	return { status: res.status, ms: Math.round(performance.now() - started), body };
}
