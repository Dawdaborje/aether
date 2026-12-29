import { apiFetch } from '$lib/api/client';
import { queryClient } from '$lib/api/query';

export interface OrgChoice {
	/** The organization's database name: what identifies it to the API. */
	db_name: string;
	name: string;
	/** The user belongs to it. */
	member: boolean;
	/** Uploaded logo URL when present; the UI shows a default mark otherwise. */
	logo_url?: string | null;
}

interface Overview {
	organizations: OrgChoice[];
	current: string | null;
}

async function fetchOverview(): Promise<Overview | null> {
	const res = await apiFetch('/api/auth/orgs');
	return res.ok ? ((await res.json()) as Overview) : null;
}

/** The installation's one organization. */
class OrgStore {
	organizations = $state<OrgChoice[]>([]);
	current = $state<string | null>(null);
	loaded = $state(false);

	/** The organizations the user belongs to. */
	get memberships(): OrgChoice[] {
		return this.organizations.filter((org) => org.member);
	}

	/** An installation has exactly one organization. Kept so pages can say so plainly. */
	get isSingle(): boolean {
		return true;
	}

	/** The organization whose own pages Administration opens. */
	get administered(): string | null {
		return this.current;
	}

	get currentName(): string | null {
		return this.organizations.find((org) => org.db_name === this.current)?.name ?? null;
	}

	/** The current organization's uploaded logo, if it has one. */
	get currentLogo(): string | null {
		return this.organizations.find((org) => org.db_name === this.current)?.logo_url ?? null;
	}

	/** Learn the installation's organization. */
	async load(): Promise<void> {
		const overview = await queryClient.fetchQuery({
			queryKey: ['auth', 'orgs'],
			queryFn: fetchOverview,
			staleTime: 0,
			retry: false
		});
		if (!overview) return;
		this.organizations = overview.organizations;
		this.current = overview.current;
		this.loaded = true;
	}
}

export const orgStore = new OrgStore();
