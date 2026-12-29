import { apiFetch } from '$lib/api/client';
import { queryClient } from '$lib/api/query';

interface BrandingBody {
	app_name?: string;
	login_headline?: string;
	login_subtitle?: string;
	logo_url?: string | null;
	favicon_url?: string | null;
	development_mode?: boolean;
}

async function fetchBranding(): Promise<BrandingBody | null> {
	const res = await apiFetch('/api/ui/branding');
	return res.ok ? ((await res.json()) as BrandingBody) : null;
}

/** Shown until the server answers, and when no name is set. */
export const DEFAULT_APP_NAME = 'Aether';
export const DEFAULT_LOGIN_HEADLINE = 'Welcome back';
export const DEFAULT_LOGIN_SUBTITLE = 'Sign in to pick up where you left off.';

/**
 * The application's public name (General settings → Application Name): the current
 * organization's own, else the global one. Drives the browser tab and the shell.
 */
class BrandingStore {
	appName = $state(DEFAULT_APP_NAME);
	/** The server has answered, or cannot: until then the name is not known. */
	loaded = $state(false);
	/** Login page text (General settings → Login headline / subtitle). */
	loginHeadline = $state(DEFAULT_LOGIN_HEADLINE);
	loginSubtitle = $state(DEFAULT_LOGIN_SUBTITLE);
	/** The application's logo and favicon (General settings), or an empty string for the Aether ones. */
	logoUrl = $state('');
	faviconUrl = $state('');
	/** The server runs with `is_development_mode = true`: not a production setup. */
	developmentMode = $state(false);

	/** Ask the server for the name that applies to whoever is looking now. */
	async load(): Promise<void> {
		try {
			const body = await queryClient.fetchQuery({
				queryKey: ['branding'],
				queryFn: fetchBranding,
				staleTime: 0,
				retry: false
			});
			if (!body) return;
			const name = body.app_name?.trim();
			this.appName = name || DEFAULT_APP_NAME;
			this.loginHeadline = body.login_headline?.trim() || DEFAULT_LOGIN_HEADLINE;
			this.loginSubtitle = body.login_subtitle?.trim() || DEFAULT_LOGIN_SUBTITLE;
			this.logoUrl = body.logo_url?.trim() || '';
			this.faviconUrl = body.favicon_url?.trim() || '';
			this.developmentMode = body.development_mode === true;
		} catch {
			// Keep what is shown: a missing name must never break the page.
		} finally {
			this.loaded = true;
		}
	}
}

export const brandingStore = new BrandingStore();
