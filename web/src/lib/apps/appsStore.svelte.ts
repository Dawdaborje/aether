import { apiFetch } from '$lib/api/client';
import { queryClient } from '$lib/api/query';
import type {
	AppCategory,
	AppNavLink,
	AppPaletteEntry,
	AppSetupStep,
	AppTileData
} from '$lib/components/apps/types';
import { orgStore } from '$lib/org/orgStore.svelte';
import { classifyStatus, pageError } from '$lib/pages/pageContext.svelte';

interface AppsBody {
	apps: AppTileData[];
	categories?: AppCategory[];
	nav_links?: AppNavLink[];
	setup?: AppSetupStep[];
	palette?: AppPaletteEntry[];
}

/** A 404 or 409 is an answer (no organization), not a failure, so it is returned, not thrown. */
async function fetchApps(): Promise<{ status: number; body: AppsBody | null }> {
	const res = await apiFetch('/api/ui/apps');
	return { status: res.status, body: res.ok ? ((await res.json()) as AppsBody) : null };
}

/** Why there is nothing to show, when the list could not be loaded. */
export type AppsProblem = 'organization' | 'none-exist' | 'failed';

/**
 * The apps installed in the current organization. The home menu lists them and the
 * Apps launcher groups them by workspace category.
 */
class AppsStore {
	apps = $state<AppTileData[] | null>(null);
	categories = $state<AppCategory[] | null>(null);
	navLinks = $state<AppNavLink[]>([]);
	setup = $state<AppSetupStep[]>([]);
	/** Palette entries plugins add (`[[app.palette]]`), filtered by role on the server. */
	palette = $state<AppPaletteEntry[]>([]);
	problem = $state<AppsProblem | null>(null);

	async load(): Promise<void> {
		this.apps = null;
		this.categories = null;
		this.navLinks = [];
		this.setup = [];
		this.palette = [];
		this.problem = null;
		const res = await queryClient.fetchQuery({
			queryKey: ['apps'],
			queryFn: fetchApps,
			staleTime: 0,
			retry: false
		});
		if (res.body) {
			const body = res.body;
			this.apps = body.apps;
			this.categories = body.categories ?? [];
			this.navLinks = body.nav_links ?? [];
			this.setup = body.setup ?? [];
			this.palette = body.palette ?? [];
			return;
		}
		if (res.status === 409) {
			this.problem = 'organization';
		} else if (res.status === 404) {
			// A super user who belongs to no organization has not entered one yet,
			// or there is no organization at all.
			this.problem = orgStore.organizations.length === 0 ? 'none-exist' : 'organization';
		} else {
			this.problem = 'failed';
			pageError.current = {
				kind: classifyStatus(res.status),
				status: res.status,
				message: `The apps could not be loaded (${res.status}).`,
				plugin: 'aether',
				fn: ''
			};
		}
		this.apps = [];
		this.categories = [];
	}
}

export const appsStore = new AppsStore();
