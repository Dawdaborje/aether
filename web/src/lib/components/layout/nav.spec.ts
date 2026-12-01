import { describe, expect, it } from 'vite-plus/test';
import type { AppTileData } from '$lib/components/apps/types';
import {
	activeInstalledApp,
	appsWithNavLinks,
	builtInNav,
	collapseDeskLinks,
	deskNav,
	isMenuCurrent,
	manageNavItems,
	pathUnderApp,
	singleOrgNav
} from './nav';

describe('builtInNav', () => {
	it('gives developers no organization pages without the roles for them', () => {
		const hrefs = builtInNav(true).items.map((item) => item.href);
		expect(hrefs).not.toContain('/desk/users');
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

	it('offers Schedules to developers of the current org only', () => {
		expect(builtInNav(false, false, false, true).items.map((item) => item.href)).toEqual([
			'/schedules'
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
	it('lists the platform desk tools for developers', () => {
		expect(manageNavItems(true).map((item) => item.href)).toEqual([
			'/desk',
			'/desk/organizations',
			'/desk/apps',
			'/desk/schedules',
			'/desk/mantle',
			'/desk/health',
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

	it('adds Schedules after the rest for an org developer', () => {
		expect(manageNavItems(false, true, true, true, true).map((item) => item.href)).toEqual([
			'/users',
			'/roles',
			'/desk/settings',
			'/schedules'
		]);
	});

	it('adds the organization pages a developer holds the roles for', () => {
		const hrefs = manageNavItems(true, true, true, true, true).map((item) => item.href);
		expect(hrefs).toEqual([
			'/desk',
			'/desk/organizations',
			'/desk/apps',
			'/desk/schedules',
			'/desk/mantle',
			'/desk/health',
			'/desk/bridges',
			'/users',
			'/roles',
			'/desk/settings'
		]);
	});
});

describe('deskNav', () => {
	it('leaves out the organization pages (they go by roles)', () => {
		for (const href of ['/desk/users', '/desk/settings']) {
			expect(deskNav.items.some((item) => item.href === href)).toBe(false);
		}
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

describe('singleOrgNav', () => {
	it('links the org pages directly instead of the organizations list', () => {
		const items = singleOrgNav(builtInNav(true).items, 'main');
		const hrefs = items.map((item) => item.href);
		expect(hrefs).not.toContain('/desk/organizations');
		// "Organization", not "Company": companies are records inside the organization.
		expect(items.find((item) => item.href === '/desk/organizations/main/overview')?.label).toBe(
			'Organization'
		);
		expect(hrefs.slice(0, 5)).toEqual([
			'/desk',
			'/desk/organizations/main/overview',
			'/desk/organizations/main/plugins',
			'/desk/organizations/main/audit',
			'/desk/organizations/main/plugin-activity'
		]);
	});

	it('drops the organization entry when the org is not known yet', () => {
		const hrefs = singleOrgNav(builtInNav(true).items, null).map((item) => item.href);
		expect(hrefs.some((href) => href?.startsWith('/desk/organizations'))).toBe(false);
	});

	it('does not repeat Roles when the nav already has it', () => {
		const items = singleOrgNav(builtInNav(false, true, false, false, true).items, 'main');
		expect(items.filter((item) => item.label === 'Roles')).toHaveLength(1);
	});
});

describe('collapseDeskLinks', () => {
	it('replaces the desk tools with one Desk link, keeping organization pages and the rest', () => {
		const items = [
			...builtInNav(true, true, true, false, true, [{ label: 'Companies', href: '/companies' }])
				.items
		];
		const out = collapseDeskLinks(items);
		expect(out.map((i) => i.label)).toEqual([
			'Desk',
			'Schedules',
			'Users',
			'Roles',
			'Settings',
			'Companies'
		]);
		expect(out[0].href).toBe('/desk');
	});

	it('leaves a list without desk links alone', () => {
		const items = [{ label: 'Roles', href: '/roles' }];
		expect(collapseDeskLinks(items)).toEqual(items);
	});
});
