import { apiFetch } from '$lib/api/client';
import { buildPage } from '$lib/dsl';
import type { PageNode } from '$lib/dsl/types';

/** The tabs plugins add to the screen at `path` (`/users/<id>`); none when the server serves no such page. */
export async function fetchPluginTabs(path: string): Promise<PageNode[]> {
	const res = await apiFetch(`/api/ui/pages${path}`);
	if (!res.ok) return [];
	const body = (await res.json()) as { page: unknown };
	const notebook = buildPage(body.page).page.children?.find((node) => node.type === 'notebook');
	return notebook?.children ?? [];
}
