import { getContext, setContext } from 'svelte';
import { apiFetch } from '$lib/api/client';
import { authSession } from '$lib/auth/session.svelte';

const PAGE = Symbol('aether.page');
const FORM = Symbol('aether.form');

/** What kind of failure a call was: drives the title of the error modal. */
export type ErrorKind =
	| 'validation'
	| 'server'
	| 'network'
	| 'permission'
	| 'not_found'
	| 'rate_limit'
	| 'client'
	| 'plugin_load';

/** What calling a plugin function came back with. */
export interface CallResult {
	ok: boolean;
	status: number;
	data: unknown;
	/** The message to show when it failed: the plugin's own when it wrote one. */
	error: string | null;
	/** Set when it failed. */
	kind: ErrorKind | null;
}

export interface PageError {
	kind: ErrorKind;
	status: number;
	message: string;
	plugin: string;
	fn: string;
	/** What went wrong inside the plugin; the server only sends it to developers. */
	detail?: string;
}

/** The failure the error modal is showing, if any. */
export const pageError = $state<{ current: PageError | null }>({ current: null });

export function classifyStatus(status: number): ErrorKind {
	if (status === 0) return 'network';
	if (status === 400 || status === 409 || status === 422) return 'validation';
	if (status === 401 || status === 403) return 'permission';
	if (status === 404) return 'not_found';
	if (status === 429) return 'rate_limit';
	if (status >= 500) return 'server';
	return 'client';
}

/**
 * The page being shown: which plugin it belongs to, the values its route captured, and a way
 * to call that plugin's functions. Widgets read it so a page can be written as XML that names
 * functions (`source="list_notes"`, `function="add_note"`) without any script.
 */
export class PageState {
	plugin = $state('');
	/** The address of the page, as the server resolves it. */
	route = $state('');
	/** The model the page is about (`<page model="note">`), when it names one. */
	model = $state('');
	params = $state<Record<string, string>>({});
	/** On a record page, the whole id of the record whose key the address carries. */
	record = $state('');
	/**
	 * The query-string values the page declared (`<page query="thread">`), from `?thread=…`. Others are ignored,
	 * so an unrelated `?utm=…` never reaches a plugin function.
	 */
	query = $state<Record<string, string>>({});

	/** What a function that fills the page is called with: the route values, and `query` when there is any. */
	get args(): Record<string, unknown> {
		return Object.keys(this.query).length > 0
			? { ...this.params, query: { ...this.query } }
			: { ...this.params };
	}

	/** Values a `{name}` or `{query.name}` in an attribute may name. */
	get vars(): Record<string, string> {
		const vars: Record<string, string> = { ...this.params };
		// `{me}`: the key of the signed-in person, for per-person topics such as `inbox.{me}`.
		const me = String(authSession.me?.user?.id ?? '');
		if (me) vars.me = me.includes(':') ? me.slice(me.indexOf(':') + 1) : me;
		for (const [name, value] of Object.entries(this.query)) vars[`query.${name}`] = value;
		return vars;
	}
	/**
	 * The last row a `<composer>` sent and the function returned as `row`, with the topic it belongs to, so the
	 * `<messages>` of that topic show it at once even when the plugin does not publish to the sender.
	 */
	posted = $state<{ topic: string; row: Record<string, unknown>; n: number } | null>(null);
	/** The message a `<composer reply="true">` is answering, chosen with a `<messages reply="true">` of the same topic. */
	replyTo = $state<{ topic: string; id: string; name: string; body: string } | null>(null);
	/** Goes up whenever something changed data, so lists on the page load again. */
	tick = $state(0);
	/**
	 * The named `<modal name="…">` widgets of this page (a tab another plugin adds has its own), so a list with
	 * `edit="…"` can open one on the row that was clicked.
	 */
	modals = new Map<string, (row: Record<string, unknown>) => void>();

	refresh(): void {
		this.tick += 1;
	}

	/**
	 * Call one of this plugin's functions as the person looking at the page. `crm.search_stages`
	 * names a function of another plugin (a picker for a record that plugin owns); the server
	 * still checks the person may call it, exactly as for a call made any other way.
	 */
	async call(
		fn: string,
		payload: Record<string, unknown> = {},
		options: { quiet?: boolean } = {}
	): Promise<CallResult> {
		if (this.record) payload = wholeIds(payload, this.record);
		const dot = fn.indexOf('.');
		if (dot > 0) return callPlugin(fn.slice(0, dot), fn.slice(dot + 1), payload, options);
		return callPlugin(this.plugin, fn, payload, options);
	}
}

export function setPageState(state: PageState): void {
	setContext(PAGE, state);
}

export function getPageState(): PageState | undefined {
	return getContext<PageState | undefined>(PAGE);
}

/** The values of a form's fields, shared with the fields inside it. */
export class FormState {
	values = $state<Record<string, unknown>>({});
	/** Saves the form (what its Save button does); set by the form view. */
	save = $state<(() => Promise<boolean>) | null>(null);
	saving = $state(false);
	/** The form's own Save label (`submit="…"`). */
	saveLabel = $state('Save');
}

export function setFormState(state: FormState): void {
	setContext(FORM, state);
}

export function getFormState(): FormState | undefined {
	return getContext<FormState | undefined>(FORM);
}

/**
 * `POST /api/plugins/<plugin>/<function>`. Never throws: a failure is in the result. `quiet` is for
 * calls nobody asked for (a count in the menu): their failures raise no page error.
 */
export async function callPlugin(
	plugin: string,
	fn: string,
	payload: Record<string, unknown> = {},
	{ quiet = false } = {}
): Promise<CallResult> {
	if (!plugin)
		return {
			ok: false,
			status: 0,
			data: null,
			error: 'This page has no plugin to call.',
			kind: 'client'
		};
	try {
		const res = await apiFetch(
			`/api/plugins/${encodeURIComponent(plugin)}/${encodeURIComponent(fn)}`,
			{
				method: 'POST',
				headers: { 'Content-Type': 'application/json' },
				body: JSON.stringify(payload)
			}
		);
		const text = await res.text();
		let data: unknown = null;
		try {
			data = text ? JSON.parse(text) : null;
		} catch {
			data = text;
		}
		if (res.ok) return { ok: true, status: res.status, data, error: null, kind: null };
		const message =
			data && typeof data === 'object' && 'error' in data && typeof data.error === 'string'
				? data.error
				: `The request failed (${res.status}).`;
		const kind = classifyStatus(res.status);
		const detail =
			data && typeof data === 'object' && 'detail' in data && typeof data.detail === 'string'
				? data.detail
				: undefined;
		if (!quiet) pageError.current = { kind, status: res.status, message, plugin, fn, detail };
		return { ok: false, status: res.status, data, error: message, kind };
	} catch {
		const message = 'The server could not be reached.';
		if (!quiet) pageError.current = { kind: 'network', status: 0, message, plugin, fn };
		return { ok: false, status: 0, data: null, error: message, kind: 'network' };
	}
}

/** The rows of a function's answer: a list, or an object holding one under `rows`/`items`/`data`. */
export function rowsOf(data: unknown): Record<string, unknown>[] {
	const list = Array.isArray(data)
		? data
		: data && typeof data === 'object'
			? (['rows', 'items', 'data'] as const)
					.map((key) => (data as Record<string, unknown>)[key])
					.find(Array.isArray)
			: undefined;
	return (list ?? []).filter(
		(row): row is Record<string, unknown> => row !== null && typeof row === 'object'
	);
}

/** Total row count when the function answered with `{ total }` or `{ count }`; otherwise `undefined`. */
export function totalOf(data: unknown): number | undefined {
	if (!data || typeof data !== 'object' || Array.isArray(data)) return undefined;
	const object = data as Record<string, unknown>;
	for (const key of ['total', 'count'] as const) {
		const value = object[key];
		if (typeof value === 'number' && Number.isFinite(value) && value >= 0) {
			return Math.floor(value);
		}
	}
	return undefined;
}

/** `notes_note:abc` is the record `abc` of its table; routes take the key. */
export function keyOf(id: unknown): string {
	const text = String(id ?? '');
	const colon = text.indexOf(':');
	return colon >= 0 ? text.slice(colon + 1) : text;
}

/** What a function is given for a row: the whole id of a record, or the key of a made-up row id. */
export function argOf(id: unknown): string {
	const text = String(id ?? '');
	return /^mdl_[a-z0-9]+:[a-z0-9]+$/.test(text) ? text : keyOf(text);
}

/** `payload` with the record's key, wherever the route put it, replaced by its whole id. */
export function wholeIds(
	payload: Record<string, unknown>,
	record: string
): Record<string, unknown> {
	const key = keyOf(record);
	return Object.fromEntries(
		Object.entries(payload).map(([name, value]) => [name, value === key ? record : value])
	);
}

/** Fill `{field}` placeholders of a route from a row (`/notes/{id}`); `id` becomes the key. */
export function interpolate(template: string, row: Record<string, unknown>): string {
	return template.replace(/\{((?:query\.)?[a-z0-9_]+)\}/g, (_, field: string) =>
		encodeURIComponent(field === 'id' ? keyOf(row[field]) : String(row[field] ?? ''))
	);
}

/** A node attribute as text, or `undefined` when it is missing or empty. */
export function text(value: unknown): string | undefined {
	return typeof value === 'string' && value.trim() !== '' ? value : undefined;
}

/**
 * Whether a `show="…"` condition holds: its `{name}` and `{query.name}` parts are filled from the page, and what is
 * left is true unless it is empty, `false`, `0` or `no`; a leading `!` inverts it.
 */
export function showWhen(condition: unknown, vars: Record<string, string>): boolean {
	if (condition === undefined || condition === null) return true;
	if (typeof condition === 'boolean') return condition;
	let value = String(condition)
		.replace(/\{((?:query\.)?[a-z0-9_]+)\}/g, (_, name: string) => vars[name] ?? '')
		.trim()
		.toLowerCase();
	// A leading `!` turns it round: `show="!{channel}"` is for when no channel is chosen.
	const negate = value.startsWith('!');
	if (negate) value = value.slice(1).trim();
	const truthy = !['', 'false', '0', 'no'].includes(value);
	return negate ? !truthy : truthy;
}
