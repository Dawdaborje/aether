/** Where to send someone after login, or when the page they asked for does not exist. */

import { themeStore } from '$lib/theme/themeStore.svelte';

/** The slice of the user object that decides where they land. */
export type LandingUser = { is_developer: boolean };

/**
 * A developer (superuser) lands on the desk's Apps page; everyone else on the app
 * launcher (empty until plugins are installed for their organization).
 */
export function landingPath(user: LandingUser | null | undefined): '/desk/apps' | '/apps' {
	return user?.is_developer ? '/desk/apps' : '/apps';
}

/**
 * The organization's home page: the theme's `home.route` when it names one, else the
 * app launcher. `/` itself is never a home: that is the page that sends people here.
 */
export function homePath(): string {
	const route = themeStore.theme.shell?.home?.route;
	return route && route !== '/' ? route : '/apps';
}

/**
 * Send someone to their landing area. Members go to the theme's home page, so the
 * organization's theme is loaded first (right after login it may still be the
 * visitor fallback).
 */
export async function gotoLanding(
	user: LandingUser | null | undefined,
	options: NavigateOptions = {}
): Promise<void> {
	if (user?.is_developer) {
		await goto(resolve('/desk/apps'), options);
		return;
	}
	if (themeStore.theme.source !== 'organization') await themeStore.loadFromApi();
	const home = homePath();
	if (home === '/apps') await goto(resolve('/apps'), options);
	else await gotoPluginPage(home.slice(1), options);
}

/**
 * Validate a `?next=` value so login can only send people to a path inside
 * this app: it must be an absolute path, and not a protocol-relative URL
 * (`//host`) or contain a backslash or a control character. Returns the slug for
 * the page route, with its query string, or null when `next` is absent or unsafe.
 */
export function nextSlug(next: string | null): string | null {
	// eslint-disable-next-line no-control-regex -- browsers drop tabs and newlines from URLs
	if (!next || !next.startsWith('/') || next.startsWith('//') || /[\\\x00-\x1f]/.test(next)) {
		return null;
	}
	const [path, ...query] = next.slice(1).split('?');
	return [path.replace(/\/+$/, ''), ...query].join('?');
}

import { goto } from '$app/navigation';
import { base, resolve } from '$app/paths';

/** What `goto` accepts; `replaceState` keeps a redirect out of the back button's history. */
type NavigateOptions = { replaceState?: boolean };

/**
 * Go to the login page and come back to `next` (an app-relative path such as
 * `/chat/general`) afterwards. The URL is built here, once, because it carries
 * a query string that `resolve()` cannot express.
 */
export function gotoLogin(next: string): Promise<void> {
	// The path comes from resolve(); only a query string is appended.
	// eslint-disable-next-line svelte/no-navigation-without-resolve
	return goto(`${resolve('/login')}?next=${encodeURIComponent(next)}`);
}

/** Go to an app-relative page path for a plugin page (the `[...slug]` route). */
export function gotoPluginPage(slug: string, options: NavigateOptions = {}): Promise<void> {
	// `slug` is a validated app path (see nextSlug); `base` is the app's mount point.
	// eslint-disable-next-line svelte/no-navigation-without-resolve
	return goto(slug ? `${base}/${slug}` : base || '/', options);
}
