import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import { companyStore } from '$lib/company/companyStore.svelte';
import Harness from './MemberScopedRoles.harness.svelte';

vi.mock('$lib/org/api', () => ({
	fetchScopedRoles: async () => [
		{ role: 'hr.manager', scope: 'company.company:a' },
		{ role: 'hr.user', scope: 'company.company:b' },
		{ role: 'hr.user', scope: 'company.company:z', name: 'Zeta' }
	],
	grantMemberRole: async () => {},
	revokeMemberRole: async () => {}
}));

describe('MemberScopedRoles', () => {
	it('shows the working company and the roles held in it', async () => {
		companyStore.available = true;
		companyStore.companies = [
			{ id: 'company:a', name: 'Acme', is_default: true },
			{ id: 'company:b', name: 'Beta', is_default: false }
		];
		companyStore.current = companyStore.companies[0]!;
		await render(Harness, {
			db: 'org',
			userId: 'u1',
			catalog: [
				{ name: 'hr.manager', label: 'hr.manager', description: '', is_system: false, holders: [] },
				{ name: 'hr.user', label: 'hr.user', description: '', is_system: false, holders: [] },
				{ name: 'employee', label: 'Employee', description: '', is_system: false, holders: [] }
			],
			assigned: ['employee']
		});

		const on = (label: string) => document.querySelector(`[aria-label="${label}"]`);
		// Given for Acme: on, and can be taken away. Held everywhere: on, and locked.
		await vi.waitFor(() => expect(on('Revoke hr.manager')).not.toBeNull());
		expect(on('Revoke Employee')!.hasAttribute('disabled')).toBe(true);
		// Given only for Beta, so off in Acme.
		expect(on('Grant hr.user')).not.toBeNull();
		expect(document.body.textContent).toContain('Roles in Acme');
		// A company the viewer is not in still goes by its name.
		expect(document.body.textContent).toContain('in Zeta');
		companyStore.reset();
	});
});
