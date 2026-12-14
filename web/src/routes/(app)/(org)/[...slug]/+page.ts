import { apiFetch } from '$lib/api/client';
import { queryClient } from '$lib/api/query';
import type { PageLoad } from './$types';

// Org slugs are dynamic and resolved at runtime, so this route cannot be
// prerendered. It is served via the SPA fallback (see svelte.config.js).
export const prerender = false;

/** What the page API returns for a page (see `GET /api/ui/pages/{route}`). */
export interface PluginPage {
	route: string;
	title: string;
	public: boolean;
	/** The plugin the page belongs to: its functions are what widgets on the page call. */
	plugin: string;
	/** The layout the page asks for (`<page layout="bare">`), or null for the theme's. */
	layout: string | null;
	/** Values captured by `{param}` segments of the route. */
	params: Record<string, string>;
	/** On a record page, the whole id of the record whose key the address carries. */
	record?: string | null;
	page: unknown;
}

/**
 * Fetch the page before anything renders, so the application shell can pick
 * the page's layout from route data instead of flipping after mount.
 */
export const load: PageLoad = async ({ params, fetch }) => {
	// Through the cache, so the setup dialog and this page share one request for the same page.
	const { status, body } = await queryClient.fetchQuery({
		queryKey: ['pages', 'route', params.slug],
		queryFn: async () => {
			const res = await apiFetch(`/api/ui/pages/${params.slug}`, {}, fetch);
			// A refused or missing page is an answer the page shows, not a failure to retry.
			return {
				status: res.status,
				body: res.ok ? ((await res.json()) as PluginPage) : null
			};
		},
		staleTime: 0,
		retry: false
	});
	return {
		status,
		body,
		layout: body && typeof body.layout === 'string' ? body.layout : null
	};
};
