import { apiFetch } from '$lib/api/client';

/** What `/api/ui/manuals/...` answers (see `facets/core/src/manuals_api.rs`). */
export interface ManualSummary {
	plugin: string;
	app: string;
	slug: string;
	title: string;
	summary?: string | null;
}

export interface PanelTerm {
	plugin: string;
	app: string;
	id: string;
	term: string;
	definition_html: string;
}

export interface ForRoute {
	manuals: ManualSummary[];
	terms: PanelTerm[];
}

export interface Library {
	apps: {
		plugin: string;
		app: string;
		manuals: (Omit<ManualSummary, 'plugin' | 'app'> & { pages: string[] })[];
	}[];
}

export interface ManualPage {
	plugin: string;
	app: string;
	version: string;
	slug: string;
	title: string;
	/** Sanitized on the server; insert only through `ManualBody`. */
	html: string;
	headings: { level: number; id: string; text: string }[];
	pages: string[];
}

export interface GlossaryTerm extends PanelTerm {
	aliases: string[];
	see: string[];
	manual: string | null;
}

export interface SearchHit {
	kind: 'manual' | 'term';
	plugin: string;
	slug?: string;
	id?: string;
	title: string;
	snippet: string;
	anchor: string;
}

/** A refusal or failure, with its status (404 for a manual the caller may not read). */
export class ManualsError extends Error {
	constructor(readonly status: number) {
		super(`manuals answered ${status}`);
	}
}

async function get<T>(path: string, fetchFn?: typeof fetch): Promise<T> {
	const response = await apiFetch(path, {}, fetchFn);
	if (!response.ok) throw new ManualsError(response.status);
	return (await response.json()) as T;
}

const q = encodeURIComponent;

export const forRoute = (route: string, f?: typeof fetch) =>
	get<ForRoute>(`/api/ui/manuals/for?route=${q(route)}`, f);
export const library = (f?: typeof fetch) => get<Library>('/api/ui/manuals', f);
export const manual = (plugin: string, slug: string, f?: typeof fetch) =>
	get<ManualPage>(`/api/ui/manuals/${q(plugin)}/${slug.split('/').map(q).join('/')}`, f);
export const glossary = (f?: typeof fetch) =>
	get<{ terms: GlossaryTerm[] }>('/api/ui/manuals/glossary', f);
export const search = (query: string, f?: typeof fetch) =>
	get<{ hits: SearchHit[] }>(`/api/ui/manuals/search?q=${q(query)}`, f);

/** A `manual:<plugin>/<slug>[#anchor]` link, as the server writes it, or null. */
export function parseManualLink(href: string): { plugin: string; slug: string; anchor: string } | null {
	const m = /^manual:([a-z0-9_-]+)\/([^#?]+?)(?:\.md)?(?:#(.*))?$/i.exec(href);
	return m ? { plugin: m[1], slug: m[2].replace(/\/$/, ''), anchor: m[3] ?? '' } : null;
}

/** The app path of a manual (without the base path). */
export const manualPath = (plugin: string, slug: string, anchor = '') =>
	`/manuals/${plugin}/${slug}${anchor ? `#${anchor}` : ''}`;
