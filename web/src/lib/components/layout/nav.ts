import { base } from '$app/paths';
import type { AppNavLink, AppTileData } from '$lib/components/apps/types';
import type { NavItem, ThemeNav } from '$lib/theme/types';

/**
 * Role-gated management links for the home menu's Navigate section (and the
 * fallback theme nav when the organization theme does not supply one).
 *
 * - Super users: the desk tools of the whole server (organizations, apps, schedules, Mantle, health, bridges), plus
 *   whatever their roles open below; being a super user opens no organization page by itself.
 * - Org admins (owner / org_admin): Users + Roles + Settings for the current org.
 * - User managers: Users + Roles for the current org. Users needs `members.manage`, Roles needs `roles.manage`.
 * - Developers of the current org: its Schedules and Developer tools (super users get the desk's instead).
 * - Plain members: nothing — Navigate stays hidden.
 */
export function builtInNav(
	isSuperUser: boolean,
	canManageUsers = false,
	canManageOrg = false,
	isDeveloper = false,
	canManageRoles = false,
	orgDb: string | null = null
): ThemeNav {
	return {
		header: 'Aether',
		items: manageNavItems(
			isSuperUser,
			canManageUsers,
			canManageOrg,
			isDeveloper,
			canManageRoles,
			orgDb
		)
	};
}

/** Links shown under Home → Navigate, filtered by what the signed-in user may do. */
export function manageNavItems(
	isSuperUser: boolean,
	canManageUsers = false,
	canManageOrg = false,
	isDeveloper = false,
	canManageRoles = false,
	orgDb: string | null = null
): NavItem[] {
	const items = baseManageItems(
		isSuperUser,
		canManageUsers,
		canManageOrg,
		isDeveloper,
		canManageRoles,
		orgDb
	);
	return items;
}

/** Plugin `[app] nav = true` entries as nav items (Companies, Parties, …). */
export function pluginNavItems(links: AppNavLink[]): NavItem[] {
	return links.map((link) => ({
		label: link.label,
		href: link.href,
		icon: link.icon ?? undefined
	}));
}

function baseManageItems(
	isSuperUser: boolean,
	canManageUsers: boolean,
	canManageOrg: boolean,
	isDeveloper: boolean,
	canManageRoles: boolean,
	orgDb: string | null
): NavItem[] {
	const items: NavItem[] = isSuperUser
		? [
				{ label: 'Desk', href: '/desk', icon: 'wrench' },
				{ label: 'Administration', href: '/system-administration', icon: 'building-2' },
				{ label: 'Apps', href: '/desk/apps', icon: 'layout-grid' },
				{ label: 'Schedules', href: '/desk/schedules', icon: 'clock' },
				{ label: 'Mantle', href: '/desk/mantle', icon: 'flame' },
				{ label: 'System health', href: '/desk/health', icon: 'heart-pulse' },
				{ label: 'Requests', href: '/desk/requests', icon: 'chart-column' },
				{ label: 'Bridges', href: '/desk/bridges', icon: 'plug' }
			]
		: [];
	// Not a super user: Administration opens the organization's Members (or Roles) page, the only ones their roles allow.
	if (!isSuperUser && orgDb && (canManageUsers || canManageRoles)) {
		const page = canManageUsers ? 'members' : 'roles';
		items.push({
			label: 'Administration',
			href: `/system-administration/organizations/${encodeURIComponent(orgDb)}/${page}`,
			icon: 'building-2'
		});
	}
	if (canManageUsers) {
		items.push({ label: 'Users', href: '/users', icon: 'users' });
	}
	if (canManageRoles) {
		items.push({ label: 'Roles', href: '/roles', icon: 'shield' });
	}
	if (canManageOrg) {
		items.push({ label: 'Organization settings', href: '/desk/settings', icon: 'settings' });
	}
	// A super user already has the desk's, which cover every organization.
	if (isDeveloper && !isSuperUser) {
		items.push(
			{ label: 'Schedules', href: '/schedules', icon: 'clock' },
			{ label: 'Developer tools', href: '/desk/studio', icon: 'wrench' }
		);
	}
	return items;
}

/** The desk for a developer of one organization: only its own pages, each limited to it by the server. */
export function developerNav(orgDb: string | null): ThemeNav {
	const items: NavItem[] = [
		{ label: 'Developer tools', href: '/desk/studio', icon: 'wrench' },
		{ label: 'Schedules', href: '/schedules', icon: 'clock' },
		{ label: 'Mantle', href: '/desk/mantle', icon: 'flame' },
		{ label: 'Plugin activity', href: '/desk/plugin-activity', icon: 'history' }
	];
	if (orgDb) {
		items.push({
			label: 'Audit log',
			href: `/system-administration/organizations/${encodeURIComponent(orgDb)}/audit`,
			icon: 'clipboard-list'
		});
	}
	return { header: 'Aether', items };
}

/**
 * The super users' desk under `/desk`. Each top-level item is reached from the home
 * menu; an app with children shows them as the top bar's menus. The member-facing
 * app launcher stays at `/apps`.
 */
export const deskNav: ThemeNav = {
	header: 'Aether',
	items: [
		{ label: 'Apps', href: '/desk/apps', icon: 'layout-grid' },
		{ label: 'Plugins', href: '/desk/plugins', icon: 'puzzle' },
		{ label: 'Plugin activity', href: '/desk/plugin-activity', icon: 'history' },
		{ label: 'Bridges', href: '/desk/bridges', icon: 'plug' },
		{ label: 'Schedules', href: '/desk/schedules', icon: 'clock' },
		{ label: 'Mantle', href: '/desk/mantle', icon: 'flame' },
		{ label: 'System health', href: '/desk/health', icon: 'heart-pulse' },
		{ label: 'Requests', href: '/desk/requests', icon: 'chart-column' },
		{ label: 'Developer tools', href: '/desk/studio', icon: 'wrench' }
	]
};

/**
 * The top-level item the current page belongs to (an "app"): the item
 * itself, or the one holding the page among its children.
 */
export function activeApp(nav: ThemeNav, pathname: string): NavItem | null {
	const inside = (item: NavItem): boolean =>
		isActive(item, pathname) || (item.children ?? []).some(inside);
	return nav.items.find(inside) ?? null;
}

/**
 * The installed `[app]` for the current path: longest matching `route` / menu.
 * When `plugin` is set (from the page API), prefer that plugin's tile when it
 * still exists. Thin workspace apps are often folded into a host tile — then we
 * resolve by path so the host's merged menus still drive the sidebar.
 */
/**
 * The installed apps plus the `[app] nav = true` ones that have pages, as tiles, so a page of a nav
 * app (HR Configuration) gets its own app menu instead of a parent app's that covers the same path.
 */
export function appsWithNavLinks(
	apps: AppTileData[] | null | undefined,
	links: AppNavLink[] | null | undefined
): AppTileData[] | null {
	const extra: AppTileData[] = (links ?? [])
		.filter((link) => (link.menus?.length ?? 0) > 0)
		.map((link) => ({
			plugin: link.plugin,
			label: link.label,
			icon: link.icon,
			route: link.href,
			description: null,
			menus: link.menus
		}));
	return extra.length ? [...(apps ?? []), ...extra] : (apps ?? null);
}

export function activeInstalledApp(
	apps: AppTileData[] | null | undefined,
	pathname: string,
	plugin?: string | null
): AppTileData | null {
	if (!apps?.length) return null;
	// A page listed in another app's sidebar (`menu_app`) belongs to that app, not to its own plugin's.
	const listing = apps.filter((app) => app.menus?.some((item) => navHref(item.href) === pathname));
	if (listing[0] && !listing.some((app) => app.plugin === plugin)) return listing[0];
	if (plugin) {
		const byPlugin = apps.find((app) => app.plugin === plugin);
		// Prefer the page's own tile when it still exposes menus (or owns the path).
		if (byPlugin && ((byPlugin.menus?.length ?? 0) > 0 || appCoversPath(byPlugin, pathname))) {
			return byPlugin;
		}
	}
	const matching = apps.filter((app) => appCoversPath(app, pathname));
	if (matching.length === 0) return null;
	matching.sort((a, b) => {
		const aScore = Math.max(a.route.length, ...(a.menus ?? []).map((m) => m.href.length));
		const bScore = Math.max(b.route.length, ...(b.menus ?? []).map((m) => m.href.length));
		return bScore - aScore;
	});
	return matching[0] ?? null;
}

/** True when the installed app owns this path (its entry route or one of its menus). */
export function appCoversPath(app: AppTileData, pathname: string): boolean {
	if (pathUnderApp(pathname, app.route)) return true;
	return (app.menus ?? []).some((item) => pathUnderApp(pathname, item.href));
}

/** True when `pathname` is the app's entry route or a page under it. */
export function pathUnderApp(pathname: string, route: string): boolean {
	if (!route.startsWith('/')) return false;
	const target = navHref(route);
	return pathname === target || pathname.startsWith(`${target}/`);
}

/** App paths are served under the app's base path; absolute URLs are left alone. */
export function navHref(href: string): string {
	return href.startsWith('/') ? `${base}${href}` : href;
}

/** True when `pathname` is the item's page or inside it. */
export function isActive(item: NavItem, pathname: string): boolean {
	if (!item.href || !item.href.startsWith('/')) return false;
	const target = navHref(item.href);
	// A member's page is addressed outside their organization's pages, but belongs to its Users link.
	const memberPage =
		/^\/system-administration\/organizations(\/[^/]+\/members)?$/.test(item.href) &&
		pathname.startsWith(navHref('/system-administration/users/'));
	if (memberPage || pathname === target || pathname.startsWith(`${target}/`)) {
		// Prefer the longest matching sibling so a short prefix (Employees) does not stay
		// current when a longer menu path is the real page (only when both are in `children`).
		return true;
	}
	return false;
}

/**
 * Among sibling menu links, mark current only the longest href that covers `pathname`
 * (avoids Employees + New employee both showing as current).
 */
export function isMenuCurrent(item: NavItem, pathname: string, siblings: NavItem[] = []): boolean {
	if (!isActive(item, pathname)) return false;
	const longer = siblings.some(
		(other) =>
			other !== item &&
			other.href &&
			other.href.length > (item.href?.length ?? 0) &&
			isActive(other, pathname)
	);
	return !longer;
}

/**
 * On a single-organization installation a super user gets one "Desk" link instead of the whole list of
 * desk tools (Organizations, Apps, …): the desk has its own navigation. Other links (Users, Roles,
 * Settings from the roles held, plugin links) stay where they are.
 */
export function collapseDeskLinks(items: NavItem[]): NavItem[] {
	const isDesk = (item: NavItem) =>
		item.href === '/desk' || (item.href?.startsWith('/desk/') ?? false);
	const first = items.findIndex(isDesk);
	if (first < 0) return items;
	// Settings is an organization page and Schedules is used daily: both stay as direct links.
	const keep = ['/desk/settings', '/desk/schedules'];
	const rest = items.filter((item) => !isDesk(item) || keep.includes(item.href ?? ''));
	rest.splice(first, 0, { label: 'Desk', href: '/desk', icon: 'wrench' });
	return rest;
}

/**
 * System administration (`/system-administration`): the organization and its people, apart from the
 * desk. On a single-organization installation the organization is never shown as a list: its
 * pages are direct links. Each link appears only for who may open it (the access rules are in
 * `routes/(app)/(system)/+layout.svelte`).
 */
export function adminNav(
	orgDb: string | null,
	can: { superUser: boolean; developer: boolean; users: boolean; roles: boolean; signUp: boolean },
	pluginLinks: NavItem[] = []
): ThemeNav {
	const header = 'System administration';
	const signUp: NavItem[] = can.signUp
		? [{ label: 'Sign-up', href: '/system-administration/sign-up', icon: 'user' }]
		: [];
	const wholeServer: NavItem[] = [
		{
			label: 'Super users',
			href: '/system-administration/super-users',
			icon: 'shield-check'
		},
		{
			label: 'Global settings',
			href: '/system-administration/settings',
			icon: 'settings'
		}
	];
	if (!orgDb) {
		const list: NavItem[] = can.superUser
			? [
					{
						label: 'Organizations',
						href: '/system-administration/organizations',
						icon: 'building-2'
					},
					...signUp,
					...wholeServer
				]
			: [];
		return { header, items: [...list, ...pluginLinks] };
	}
	const org = `/system-administration/organizations/${encodeURIComponent(orgDb)}`;
	const items: NavItem[] = [];
	if (can.superUser) items.push({ label: 'Organization', href: `${org}/overview`, icon: 'building-2' });
	if (can.users) items.push({ label: 'Users', href: `${org}/members`, icon: 'users' });
	if (can.roles) items.push({ label: 'Roles', href: `${org}/roles`, icon: 'shield' });
	items.push(...signUp);
	if (can.developer) items.push({ label: 'Audit log', href: `${org}/audit`, icon: 'clipboard-list' });
	if (can.superUser) items.push(...wholeServer);
	// What plugins provide (HR configuration, parties, …): once the Modules page, now the sidebar.
	return { header, items: [...items, ...pluginLinks] };
}
