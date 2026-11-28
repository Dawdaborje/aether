import { apiFetch } from '$lib/api/client';

/**
 * Overlays: an organization's changes to plugin pages (`/api/ui/customize/...`,
 * `facets/core_api/src/overlays_api.rs`). Needs `ui.customize`.
 */

export interface OverlayProblem {
	/** JSON pointer, e.g. `/document/ops/2/set_label/field`. */
	path: string;
	message: string;
}

export class OverlayRefused extends Error {
	constructor(public problems: OverlayProblem[]) {
		super(problems[0]?.message ?? 'The overlay was refused.');
	}
}

export interface CustomizablePage {
	route: string;
	title: string;
	plugin: string;
	model: string;
	overlays: number;
}

export interface ModelField {
	id: string | null;
	name: string;
	label: string | null;
	type: string;
	required: boolean;
	has_default: boolean;
	read_only: boolean;
	sortable: boolean;
	groupable: boolean;
	/** The values of a `select` field. */
	options?: string[];
}

export type OverlayOp = Record<string, unknown>;

export interface OverlayDocument {
	schema_version?: number;
	ops: OverlayOp[];
}

export interface Overlay {
	id: string;
	page: string;
	model: string | null;
	label: string;
	roles: string[];
	sort: number;
	state: 'active' | 'archived';
	draft: OverlayDocument | null;
	published: OverlayDocument | null;
	version: number;
	published_by: string | null;
	published_at: string | null;
	versions?: OverlayVersion[];
}

export interface OverlayVersion {
	version: number;
	action: 'publish' | 'revert' | 'import' | 'archive';
	author: string;
	reason: string | null;
	roles: string[];
	date: string | null;
}

export interface PageMetadata {
	route: string;
	title: string;
	plugin: string;
	plugin_version: string;
	model: { id: string | null; name: string; fields: ModelField[] };
	columns: string[];
	form_fields: string[];
	has_list: boolean;
	has_form: boolean;
	operations: string[];
	roles: string[];
	overlays: Overlay[];
}

export interface PreviewAnswer {
	page: Record<string, unknown>;
	skipped: string[];
}

export async function answer<T>(res: Response, fallback: string): Promise<T> {
	if (res.ok) return (await res.json()) as T;
	let body: { error?: string; errors?: OverlayProblem[] } = {};
	try {
		body = await res.json();
	} catch {
		/* not JSON */
	}
	if (res.status === 422 && body.errors?.length) throw new OverlayRefused(body.errors);
	throw new Error(body.error?.trim() || `${fallback} (${res.status})`);
}

export function send(path: string, method: string, body?: unknown): Promise<Response> {
	return apiFetch(path, {
		method,
		headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
		body: body === undefined ? undefined : JSON.stringify(body)
	});
}

const routePath = (route: string) =>
	route
		.replace(/^\/+/, '')
		.split('/')
		.map((segment) => encodeURIComponent(segment))
		.join('/');

export async function fetchPages(): Promise<CustomizablePage[]> {
	const body = await answer<{ pages: CustomizablePage[] }>(
		await apiFetch('/api/ui/customize/pages'),
		'The pages could not be loaded.'
	);
	return body.pages ?? [];
}

export function fetchPage(route: string): Promise<PageMetadata> {
	return apiFetch(`/api/ui/customize/pages/${routePath(route)}`).then((res) =>
		answer<PageMetadata>(res, 'The page could not be loaded.')
	);
}

export async function createOverlay(page: string, label: string, roles: string[]): Promise<string> {
	const body = await answer<{ id: string }>(
		await send('/api/ui/customize/overlays', 'POST', { page, label, roles }),
		'The overlay could not be made.'
	);
	return body.id;
}

const overlayPath = (id: string) => `/api/ui/customize/overlays/${encodeURIComponent(id)}`;

export async function fetchOverlay(id: string): Promise<Overlay> {
	return answer<Overlay>(await apiFetch(overlayPath(id)), 'The overlay could not be loaded.');
}

export async function updateOverlay(
	id: string,
	change: { label?: string; roles?: string[]; sort?: number; document?: OverlayDocument }
): Promise<void> {
	await answer(await send(overlayPath(id), 'PUT', change), 'The overlay could not be saved.');
}

export async function discardOverlayDraft(id: string): Promise<void> {
	await answer(await send(`${overlayPath(id)}/draft`, 'DELETE'), 'The draft could not be dropped.');
}

export async function previewOverlay(
	id: string,
	document: OverlayDocument,
	role: string | null
): Promise<PreviewAnswer> {
	return answer<PreviewAnswer>(
		await send(`${overlayPath(id)}/preview`, 'POST', { document, role }),
		'The preview failed.'
	);
}

export async function publishOverlay(id: string, reason: string): Promise<number> {
	const body = await answer<{ version: number }>(
		await send(`${overlayPath(id)}/publish`, 'POST', { reason: reason || null }),
		'The overlay could not be published.'
	);
	return body.version;
}

export async function revertOverlay(id: string, version: number): Promise<number> {
	const body = await answer<{ version: number }>(
		await send(`${overlayPath(id)}/revert`, 'POST', { version }),
		'That version could not be restored.'
	);
	return body.version;
}

export async function archiveOverlay(id: string, reason: string): Promise<void> {
	await answer(
		await send(`${overlayPath(id)}/archive`, 'POST', { reason: reason || null }),
		'The overlay could not be archived.'
	);
}

export async function exportOverlays(): Promise<unknown> {
	return answer(await apiFetch('/api/ui/customize/export'), 'The overlays could not be exported.');
}

export async function importOverlays(document: unknown): Promise<number> {
	const body = await answer<{ imported: number }>(
		await send('/api/ui/customize/import', 'POST', document),
		'The overlays could not be imported.'
	);
	return body.imported;
}
