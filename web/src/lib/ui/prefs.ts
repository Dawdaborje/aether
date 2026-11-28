import { apiFetch } from '$lib/api/client';
import { queryClient } from '$lib/api/query';

export const DEFAULT_LIST_PAGE_SIZE = 10;
export const LIST_PAGE_SIZE_CHOICES = [10, 25, 50, 100] as const;

export type UiPrefs = {
	list_page_size: number;
	list_page_size_choices: number[];
};

function normalize(size: unknown): number {
	const n = typeof size === 'number' ? size : typeof size === 'string' ? Number(size) : NaN;
	if (LIST_PAGE_SIZE_CHOICES.includes(n as (typeof LIST_PAGE_SIZE_CHOICES)[number])) return n;
	return DEFAULT_LIST_PAGE_SIZE;
}

/** Default list page size for the current org (global fallback). Cached per session. */
export async function fetchListPageSize(): Promise<number> {
	const prefs = await fetchUiPrefs();
	return prefs.list_page_size;
}

const DEFAULT_PREFS = (): UiPrefs => ({
	list_page_size: DEFAULT_LIST_PAGE_SIZE,
	list_page_size_choices: [...LIST_PAGE_SIZE_CHOICES]
});

/** Read once per session through the query cache; a failure is not kept, so the next call asks again. */
export async function fetchUiPrefs(): Promise<UiPrefs> {
	try {
		return await queryClient.fetchQuery({
			queryKey: ['ui', 'prefs'],
			queryFn: async () => {
				const res = await apiFetch('/api/ui/prefs');
				if (!res.ok) throw new Error(`prefs ${res.status}`);
				const body = (await res.json()) as Partial<UiPrefs>;
				const choices = Array.isArray(body.list_page_size_choices)
					? body.list_page_size_choices
							.map((n) => Number(n))
							.filter((n) =>
								LIST_PAGE_SIZE_CHOICES.includes(n as (typeof LIST_PAGE_SIZE_CHOICES)[number])
							)
					: [...LIST_PAGE_SIZE_CHOICES];
				return {
					list_page_size: normalize(body.list_page_size),
					list_page_size_choices: choices.length > 0 ? choices : [...LIST_PAGE_SIZE_CHOICES]
				};
			},
			staleTime: Infinity,
			retry: false
		});
	} catch {
		return DEFAULT_PREFS();
	}
}

/** Clear cached prefs (e.g. after org switch). */
export function clearUiPrefsCache(): void {
	queryClient.removeQueries({ queryKey: ['ui', 'prefs'] });
}
