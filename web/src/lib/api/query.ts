import { browser } from '$app/environment';
import { QueryClient } from '@tanstack/svelte-query';

/**
 * The one TanStack Query cache for the app. Components reach it through
 * `QueryClientProvider` in the root layout; stores outside components import it.
 */
export const queryClient = new QueryClient({
	defaultOptions: {
		queries: {
			// Pages are prerendered: fetch only in the browser, where the session cookie is.
			enabled: browser,
			staleTime: 30_000,
			retry: 1,
			// Editors copy query data into local state; a refetch on focus would overwrite edits.
			refetchOnWindowFocus: false
		}
	}
});
