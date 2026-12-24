import { describe, expect, it } from 'vite-plus/test';
import { orgCrumbs, settingsCrumbs } from './crumbs';

const org = (pathname: string, single = false) =>
	orgCrumbs({ single, name: 'Acme', db: 'acme', pathname });

describe('orgCrumbs', () => {
	it('stops at the organization on its overview', () => {
		expect(org('/system-administration/organizations/acme/overview')).toEqual([
			{ label: 'Organizations', href: '/system-administration/organizations' },
			{ label: 'Acme' }
		]);
	});
	it('adds the section', () => {
		expect(org('/system-administration/organizations/acme/members').map((c) => c.label)).toEqual([
			'Organizations',
			'Acme',
			'Members'
		]);
		expect(org('/system-administration/organizations/acme/members')[1].href).toBe(
			'/system-administration/organizations/acme/overview'
		);
	});
	it('adds the role', () => {
		const role = org('/system-administration/organizations/acme/roles/sales%20lead');
		expect(role.map((c) => c.label)).toEqual(['Organizations', 'Acme', 'Roles', 'sales lead']);
		expect(role[2].href).toBe('/system-administration/organizations/acme/roles');
	});
	it('never names the organization on a single-organization install', () => {
		expect(org('/system-administration/organizations/acme/plugins', true).map((c) => c.label)).toEqual(['Plugins']);
		expect(org('/system-administration/organizations/acme/overview', true).map((c) => c.label)).toEqual([
			'Organization'
		]);
		expect(org('/system-administration/organizations/acme/roles/editor', true).map((c) => c.label)).toEqual([
			'Roles',
			'editor'
		]);
	});
	it('names the audit log', () => {
		expect(org('/system-administration/organizations/acme/audit').at(-1)?.label).toBe('Audit log');
	});
	it('works under a base path', () => {
		expect(org('/web/system-administration/organizations/acme/schedules').at(-1)?.label).toBe('Schedules');
	});
});

describe('settingsCrumbs', () => {
	const groups = [{ slug: 'mail', label: 'Email' }];
	const own = { label: 'Acme settings', href: '/desk/settings' };
	const global = { label: 'Global settings', href: '/system-administration/settings' };
	it('names the level and the group', () => {
		expect(settingsCrumbs('/desk/settings/mail', groups, own)).toEqual([own, { label: 'Email' }]);
		expect(settingsCrumbs('/web/system-administration/settings/mail', groups, global)).toEqual([
			global,
			{ label: 'Email' }
		]);
		expect(settingsCrumbs('/desk/settings/appearance', groups, own).at(-1)?.label).toBe(
			'Appearance'
		);
		expect(settingsCrumbs('/desk/settings/edge', groups, own).at(-1)?.label).toBe('Edge');
	});
	it('is just the level on the index', () => {
		expect(settingsCrumbs('/desk/settings', groups, own)).toEqual([{ label: 'Acme settings' }]);
	});
});
