import { apiFetch } from '$lib/api/client';
import { answer, send } from './overlaysApi';

/**
 * Save hooks: scripts that run when the organization's records are saved
 * (`/api/ui/customize/hooks`, `facets/core_api/src/hooks_api.rs`). Needs `ui.customize` and
 * `hook.manage`. A refused hook throws `OverlayRefused` with the problems' paths.
 */

export type HookEvent = 'before_save' | 'after_save';
export type HookLanguage = 'rhai' | 'lua';

export interface Hook {
	id: string;
	label: string;
	model: string;
	event: HookEvent;
	language: HookLanguage;
	capabilities: string[];
	enabled: boolean;
	sort: number;
	version: number;
	errors: number;
	disabled_reason: string | null;
	updated_by: string;
	date_updated: string;
	/** Only when one hook is read. */
	source?: string;
}

export interface HookVersion {
	version: number;
	action: string;
	author: string;
	reason: string | null;
	date: string;
}

export interface HookRun {
	version: number;
	record: string | null;
	actor: string;
	outcome: 'ok' | 'refused' | 'error';
	message: string | null;
	ms: number;
	date: string;
}

export interface HookList {
	hooks: Hook[];
	error_limit: number;
	/** Capabilities an administrator may approve for a hook. */
	capabilities: string[];
}

export async function fetchHooks(): Promise<HookList> {
	return answer<HookList>(
		await apiFetch('/api/ui/customize/hooks'),
		'The hooks could not be loaded.'
	);
}

export async function fetchHook(
	id: string
): Promise<{ hook: Hook; versions: HookVersion[]; runs: HookRun[] }> {
	return answer(
		await apiFetch(`/api/ui/customize/hooks/${encodeURIComponent(id)}`),
		'The hook could not be loaded.'
	);
}

export async function createHook(hook: {
	label: string;
	model: string;
	event: HookEvent;
	language: HookLanguage;
	source: string;
	capabilities: string[];
}): Promise<string> {
	const body = await answer<{ id: string }>(
		await send('/api/ui/customize/hooks', 'POST', hook),
		'The hook could not be made.'
	);
	return body.id;
}

export async function saveHook(
	id: string,
	changes: { label?: string; source?: string; capabilities?: string[]; reason?: string }
): Promise<number> {
	const body = await answer<{ version: number }>(
		await send(`/api/ui/customize/hooks/${encodeURIComponent(id)}`, 'PUT', changes),
		'The hook could not be saved.'
	);
	return body.version;
}

export async function switchHook(id: string, on: boolean, reason = ''): Promise<void> {
	await answer(
		await send(
			`/api/ui/customize/hooks/${encodeURIComponent(id)}/${on ? 'enable' : 'disable'}`,
			'POST',
			{ reason }
		),
		on ? 'The hook could not be enabled.' : 'The hook could not be disabled.'
	);
}

/** A starting script for a new hook. */
export function starter(event: HookEvent, language: HookLanguage): string {
	if (language === 'lua') {
		return event === 'before_save'
			? '-- input: event, model, id, is_new, record, changes, actor { id, kind, roles }\nfunction before_save(input)\n  -- fail("message") refuses the save; return a table of fields to set more values\n  return nil\nend\n'
			: 'function after_save(input)\n  return nil\nend\n';
	}
	return event === 'before_save'
		? '// input: event, model, id, is_new, record, changes, actor { id, kind, roles }\nfn before_save(input) {\n    // fail("message") refuses the save; return #{ field: value } to set more values\n    ()\n}\n'
		: 'fn after_save(input) {\n    ()\n}\n';
}

export interface HookPreview {
	outcome: 'ok' | 'refused' | 'error';
	/** What the script returned (the fields a before_save hook would set). */
	result?: unknown;
	message?: string;
	ms: number;
}

/** Run a script once on a sample record, without saving anything or reading the database. */
export async function previewHook(preview: {
	event: HookEvent;
	language: HookLanguage;
	source: string;
	record: Record<string, unknown>;
	is_new: boolean;
	roles: string[];
}): Promise<HookPreview> {
	return answer<HookPreview>(
		await send('/api/ui/customize/hooks/preview', 'POST', preview),
		'The hook could not be tried.'
	);
}
