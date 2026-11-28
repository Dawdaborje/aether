import { apiFetch } from '$lib/api/client';
import type { ThemeApiResponse } from './types';

/**
 * Theme edits: the organization's changes to its active theme's tokens, kept as a draft and
 * published as versions (`facets/core_api/src/theme_customize_api.rs`). Needs `ui.customize`.
 */

/** A part of a theme's tokens; only the groups the server lists may appear. */
export type ThemeEdit = Record<string, unknown>;

export interface EditProblem {
	/** JSON pointer into the edit (`/light/primary`). */
	path: string;
	message: string;
}

export interface EditVersion {
	version: number;
	action: 'publish' | 'revert' | 'reset';
	author: string;
	reason: string | null;
	date: string | null;
}

export interface ThemeEditState {
	/** The theme's name, or `_builtin` for the built-in default. */
	theme: string;
	label: string;
	builtin: boolean;
	/** The theme's own tokens, before any edit. */
	base: Record<string, unknown>;
	groups: string[];
	draft: ThemeEdit | null;
	published: ThemeEdit;
	version: number;
	published_by: string | null;
	published_at: string | null;
	versions: EditVersion[];
}

/** A refused edit: the server's problems, each with where it is. */
export class EditRefused extends Error {
	constructor(readonly problems: EditProblem[]) {
		super(problems.map((p) => `${p.path || 'edit'}: ${p.message}`).join('; '));
	}
}

async function answer<T>(res: Response, fallback: string): Promise<T> {
	const body = await res.json().catch(() => ({}));
	if (res.status === 422 && Array.isArray(body.errors)) throw new EditRefused(body.errors);
	if (!res.ok) throw new Error(body.error ?? fallback);
	return body as T;
}

function send(path: string, method: string, body?: unknown) {
	return apiFetch(path, {
		method,
		headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
		body: body === undefined ? undefined : JSON.stringify(body)
	});
}

export async function fetchThemeEdit(): Promise<ThemeEditState> {
	return answer(await apiFetch('/api/ui/customize/theme'), 'The theme edit could not be loaded.');
}

export async function saveDraft(document: ThemeEdit): Promise<void> {
	await answer(
		await send('/api/ui/customize/theme/draft', 'PUT', { document }),
		'The draft could not be saved.'
	);
}

export async function discardDraft(): Promise<void> {
	await answer(
		await send('/api/ui/customize/theme/draft', 'DELETE'),
		'The draft could not be discarded.'
	);
}

export async function previewEdit(document: ThemeEdit): Promise<ThemeApiResponse> {
	return answer(
		await send('/api/ui/customize/theme/preview', 'POST', { document }),
		'The preview failed.'
	);
}

export async function publishDraft(reason: string): Promise<number> {
	const body = await answer<{ version: number }>(
		await send('/api/ui/customize/theme/publish', 'POST', { reason: reason || null }),
		'The draft could not be published.'
	);
	return body.version;
}

/** Publish `version` again; 0 goes back to the theme with no edit. */
export async function revertTo(version: number, reason = ''): Promise<number> {
	const body = await answer<{ version: number }>(
		await send('/api/ui/customize/theme/revert', 'POST', { version, reason: reason || null }),
		'The theme could not be restored.'
	);
	return body.version;
}
