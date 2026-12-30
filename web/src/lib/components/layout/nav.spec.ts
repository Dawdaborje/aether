import { describe, expect, it } from 'vite-plus/test';
import type { AppTileData } from '$lib/components/apps/types';
import {
	activeInstalledApp,
	adminNav,
	appsWithNavLinks,
	builtInNav,
	collapseDeskLinks,
	deskNav,
	developerNav,
	isMenuCurrent,
	manageNavItems,
	pathUnderApp
} from './nav';

describe('builtInNav', () => {
	it('links someone who is no super user but manages users or roles to Administration', () => {
		const admin = (items: { label: string; href?: string }[]) => items.find((i) => i.label === 'Administration');
		expect(admin(builtInNav(false, true, false, false, false, 'main').items)?.href).toBe(
			'/system-administration/organizations/main/members'
		);
		expect(admin(builtInNav(false, false, false, false, true, 'main').items)?.href).toBe(
			'/system-administration/organizations/main/roles'
		);
		expect(admin(builtInNav(false, true).items)).toBeUndefined();
		expect(admin(builtInNav(true, true, false, false, false, 'main').items)?.href).toBe('/system-administration');
	});

	it('gives super users no organization pages without the roles for them', () => {
		const hrefs = builtInNav(true).items.map((item) => item.href);
		expect(hrefs).not.toContain('/system-administration/users');
		expect(hrefs).not.toContain('/users');
		expect(hrefs).not.toContain('/desk/settings');
	});

	it('offers org Users and Roles when canManageUsers', () => {
		expect(builtInNav(false, true, false, false, true).items.map((item) => item.href)).toEqual([
			'/users',
			'/roles'
		]);
	});

	it('offers Settings when canManageOrg', () => {
		expect(builtInNav(false, true, true, false, true).items.map((item) => item.href)).toEqual([
			'/users',
			'/roles',
			'/desk/settings'
		]);
	});

	it('offers Schedules and Developer tools to developers of the current org only', () => {
		expect(builtInNav(false, false, false, true).items.map((item) => item.href)).toEqual([
			'/schedules',
			'/desk/studio'
		]);
		expect(
			builtInNav(false, true, true, false).items.some((item) => item.href === '/schedules')
		).toBe(false);
	});

	it('hides Users for plain members', () => {
		expect(builtInNav(false, false).items.some((item) => item.label === 'Users')).toBe(false);
	});
});

describe('manageNavItems', () => {
	it('lists the desk tools of the whole server for super users', () => {
		expect(manageNavItems(true).map((item) => item.href)).toEqual([
			'/desk',
			'/system-administration',
			'/desk/apps',
			'/desk/schedules',
			'/desk/mantle',
			'/desk/health',
			'/desk/requests',
			'/desk/bridges'
		]);
	});

	it('lists org Users and Roles for managers only', () => {
		expect(manageNavItems(false, true, false, false, true).map((item) => item.href)).toEqual([
			'/users',
			'/roles'
		]);
		expect(manageNavItems(false, true).map((item) => item.href)).toEqual(['/users']);
		expect(manageNavItems(false, false, false, false, true).map((item) => item.href)).toEqual([
			'/roles'
		]);
		expect(manageNavItems(false, false)).toEqual([]);
	});

	it('lists Users, Roles and Settings for org admins', () => {
		expect(manageNavItems(false, true, true, false, true).map((item) => item.href)).toEqual([
			'/users',
			'/roles',
			'/desk/settings'
		]);
		expect(manageNavItems(false, false, true).map((item) => item.href)).toEqual(['/desk/settings']);
	});

	it('adds the developer pages after the rest for a developer', () => {
		expect(manageNavItems(false, true, true, true, true).map((item) => item.href)).toEqual([
			'/users',
			'/roles',
			'/desk/settings',
			'/schedules',
			'/desk/studio'
		]);
	});

	it('adds the organization pages a super user holds the roles for', () => {
		const hrefs = manageNavItems(true, true, true, true, true).map((item) => item.href);
		expect(hrefs).toEqual([
			'/desk',
			'/system-administration',
			'/desk/apps',
			'/desk/schedules',
			'/desk/mantle',
			'/desk/health',
			'/desk/requests',
			'/desk/bridges',
			'/users',
			'/roles',
			'/desk/settings'
		]);
	});
});

describe('developerNav', () => {
	it('has only the pages limited to the developer\'s own organization', () => {
		expect(developerNav('acme').items.map((item) => item.href)).toEqual([
			'/desk/studio',
			'/schedules',
			'/desk/mantle',
			'/desk/plugin-activity',
			'/system-administration/organizations/acme/audit'
		]);
		expect(developerNav(null).items.some((item) => item.label === 'Audit log')).toBe(false);
	});
});

describe('deskNav', () => {
	it('leaves out the organization pages (they go by roles)', () => {
		for (const href of ['/system-administration/users', '/desk/settings']) {
			expect(deskNav.items.some((item) => item.href === href)).toBe(false);
		}
	});

	it('leaves out system administration (the organization and its people)', () => {
		expect(deskNav.items.some((item) => item.href?.startsWith('/system-administration'))).toBe(false);
	});

	it('has the plugin tools, which belong to the desk, not to administration', () => {
		const hrefs = deskNav.items.map((item) => item.href);
		expect(hrefs).toContain('/desk/plugins');
		expect(hrefs).toContain('/desk/plugin-activity');
	});

	it('includes Mantle and Schedules', () => {
		expect(deskNav.items.some((item) => item.href === '/desk/mantle')).toBe(true);
		expect(deskNav.items.some((item) => item.href === '/desk/schedules')).toBe(true);
	});
});

const apps: AppTileData[] = [
	{
		plugin: 'country',
		label: 'Countries',
		icon: 'globe',
		route: '/base/countries',
		description: null,
		menus: [{ label: 'Countries', href: '/base/countries' }]
	},
	{
		plugin: 'company',
		label: 'Companies',
		icon: 'building',
		route: '/base/companies',
		description: null
	},
	{
		plugin: 'party',
		label: 'Parties',
		icon: 'users',
		route: '/base/parties',
		description: null
	}
];

describe('activeInstalledApp', () => {
	it('matches the app entry route', () => {
		expect(activeInstalledApp(apps, '/web/base/countries')?.plugin).toBe('country');
	});

	it('matches pages under the app route including /new', () => {
		expect(activeInstalledApp(apps, '/web/base/countries/new')?.label).toBe('Countries');
		expect(activeInstalledApp(apps, '/web/base/countries/abc')?.plugin).toBe('country');
	});

	it('prefers the page plugin when several routes could match', () => {
		const nested: AppTileData[] = [
			...apps,
			{
				plugin: 'country_setup',
				label: 'Country setup',
				icon: null,
				route: '/base/countries/setup',
				description: null
			}
		];
		expect(activeInstalledApp(nested, '/web/base/countries/setup', 'country_setup')?.plugin).toBe(
			'country_setup'
		);
		expect(activeInstalledApp(nested, '/web/base/countries/setup')?.plugin).toBe('country_setup');
	});

	it('returns null when nothing matches', () => {
		expect(activeInstalledApp(apps, '/web/apps')).toBeNull();
		expect(activeInstalledApp([], '/web/base/countries')).toBeNull();
		expect(activeInstalledApp(null, '/web/base/countries')).toBeNull();
	});

	it('picks the page plugin over a sibling in the same workspace folder', () => {
		const hrms: AppTileData[] = [
			{
				plugin: 'hr',
				category: 'hrms',
				label: 'Employees',
				icon: 'users',
				route: '/hr/employees',
				description: null,
				menus: [{ label: 'Employees', href: '/hr/employees' }]
			},
			{
				plugin: 'hr_attendance',
				category: 'hrms',
				label: 'Attendance',
				icon: 'clock',
				route: '/hr/attendance',
				description: null,
				menus: [{ label: 'Attendance', href: '/hr/attendance' }]
			}
		];
		expect(activeInstalledApp(hrms, '/web/hr/attendance', 'hr_attendance')?.plugin).toBe(
			'hr_attendance'
		);
		expect(activeInstalledApp(hrms, '/web/hr/attendance')?.plugin).toBe('hr_attendance');
		expect(activeInstalledApp(hrms, '/web/hr/employees')?.plugin).toBe('hr');
	});

	it('gives a nav app with pages its own menu, not the parent app covering its path', () => {
		const hr: AppTileData[] = [
			{
				plugin: 'hr',
				label: 'Human Resources',
				icon: 'users',
				route: '/hr',
				description: null,
				menus: [{ label: 'Employees', href: '/hr/employees' }]
			}
		];
		const links = [
			{
				plugin: 'hr_config',
				label: 'HR Configuration',
				icon: 'settings',
				href: '/hr/config',
				menus: [{ label: 'Tax rules', href: '/hr/config/payroll/tax-rules' }]
			},
			{ plugin: 'billing', label: 'Billing', icon: null, href: '/billing' }
		];
		const apps = appsWithNavLinks(hr, links);
		expect(apps?.map((app) => app.plugin)).toEqual(['hr', 'hr_config']);
		expect(
			activeInstalledApp(apps, '/web/hr/config/payroll/tax-rules/1', 'hr_config')?.plugin
		).toBe('hr_config');
		expect(activeInstalledApp(apps, '/web/hr/employees', 'hr')?.plugin).toBe('hr');
		expect(appsWithNavLinks(hr, [links[1]])).toBe(hr);
	});

	it('resolves a folded thin app to the workspace host that owns the menu', () => {
		// API folds single-menu apps into the host; hr_attendance is no longer a tile.
		const folded: AppTileData[] = [
			{
				plugin: 'hr',
				category: 'hrms',
				label: 'Human Resources',
				icon: 'users',
				route: '/hr/employees',
				description: null,
				menus: [
					{ label: 'Employees', href: '/hr/employees', group: null },
					{ label: 'Attendance', href: '/hr/attendance', group: 'Attendance' }
				]
			}
		];
		expect(activeInstalledApp(folded, '/web/hr/attendance', 'hr_attendance')?.plugin).toBe('hr');
		expect(activeInstalledApp(folded, '/web/hr/attendance')?.menus?.map((m) => m.href)).toContain(
			'/hr/attendance'
		);
	});
});

describe('pathUnderApp', () => {
	it('requires an absolute app route', () => {
		expect(pathUnderApp('/web/base/countries', 'base/countries')).toBe(false);
	});
});

describe('isMenuCurrent', () => {
	it('prefers the longer matching sibling', () => {
		const employees = { label: 'Employees', href: '/hr/employees' };
		const hire = { label: 'New employee', href: '/hr/employees/hire' };
		const siblings = [employees, hire];
		expect(isMenuCurrent(hire, '/web/hr/employees/hire', siblings)).toBe(true);
		expect(isMenuCurrent(employees, '/web/hr/employees/hire', siblings)).toBe(false);
		expect(isMenuCurrent(employees, '/web/hr/employees', siblings)).toBe(true);
	});
});

describe('adminNav', () => {
	const everything = { superUser: true, developer: true, users: true, roles: true, signUp: true };
	const none = { superUser: false, developer: false, users: false, roles: false, signUp: false };

	it('links the org pages directly on a single organization', () => {
		const items = adminNav('main', everything).items;
		// "Organization", not "Company": companies are records inside the organization.
		expect(items.find((item) => item.label === 'Organization')?.href).toBe(
			'/system-administration/organizations/main/overview'
		);
		expect(items.map((item) => item.href)).toEqual([
			'/system-administration/organizations/main/overview',
			'/system-administration/organizations/main/members',
			'/system-administration/organizations/main/roles',
			'/system-administration/sign-up',
			'/system-administration/organizations/main/audit',
			'/system-administration/super-users',
			'/system-administration/settings'
		]);
	});

	it('shows Users and Roles only to who holds them', () => {
		const labels = (can: Partial<typeof none>) =>
			adminNav('main', { ...none, ...can }).items.map((item) => item.label);
		expect(labels({ superUser: true, developer: true })).toEqual([
			'Organization',
			'Audit log',
			'Super users',
			'Global settings'
		]);
		expect(labels({ superUser: true, users: true })).toContain('Users');
		expect(labels({ superUser: true, users: true })).not.toContain('Roles');
	});

	it('offers anyone else only the pages their roles open', () => {
		const labels = adminNav('main', { ...none, users: true }).items.map((i) => i.label);
		expect(labels).toEqual(['Users']);
		expect(adminNav('main', none).items).toEqual([]);
		expect(adminNav(null, { ...none, users: true, roles: true }).items).toEqual([]);
	});

	it('offers a developer of the organization its audit log, and nothing of the whole server', () => {
		const can = { ...none, developer: true };
		expect(adminNav('main', can).items.map((i) => i.label)).toEqual(['Audit log']);
		expect(adminNav(null, can).items).toEqual([]);
	});

	it('lists what plugins provide after the organization pages', () => {
		const links = [{ label: 'Companies', href: '/base/companies' }];
		expect(adminNav('main', everything, links).items.at(-1)).toEqual(links[0]);
		expect(adminNav(null, everything, links).items.at(-1)).toEqual(links[0]);
	});

	it('links the organizations list when there is no single organization', () => {
		expect(adminNav(null, everything).items.map((item) => item.href)).toEqual([
			'/system-administration/organizations',
			'/system-administration/sign-up',
			'/system-administration/super-users',
			'/system-administration/settings'
		]);
	});
});

describe('collapseDeskLinks', () => {
	it('replaces the desk tools with one Desk link, keeping administration and the rest', () => {
		const items = [
			...builtInNav(true, true, true, false, true).items,
			{ label: 'Modules', href: '/modules' }
		];
		const out = collapseDeskLinks(items);
		expect(out.map((i) => i.label)).toEqual([
			'Desk',
			'Administration',
			'Schedules',
			'Users',
			'Roles',
			'Organization settings',
			'Modules'
		]);
		expect(out[0].href).toBe('/desk');
	});

	it('leaves a list without desk links alone', () => {
		const items = [{ label: 'Roles', href: '/roles' }];
		expect(collapseDeskLinks(items)).toEqual(items);
	});
});
