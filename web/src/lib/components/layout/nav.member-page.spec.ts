import { describe, expect, it } from 'vite-plus/test';
import { activeApp, adminNav, navHref } from './nav';

describe('member detail page', () => {
	it('belongs to the Users link, so the sidebar stays', () => {
		const nav = adminNav('acme', { developer: false, users: true, roles: true });
		expect(activeApp(nav, navHref('/system-administration/users/u1'))?.label).toBe('Users');
	});
});
