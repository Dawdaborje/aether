import { describe, expect, it } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type { OrgRole } from '$lib/org/api';
import MemberRoles from './MemberRoles.svelte';

const role = (name: string, workspace: string): OrgRole => ({
	name,
	label: name,
	description: '',
	is_system: true, // with a dotted name, a plugin role
	holders: [],
	plugin: name.split('.')[0],
	workspace,
	workspace_label: workspace.toUpperCase()
});

describe('MemberRoles workspace sidebar', () => {
	it('counts held roles per workspace and filters to the one picked', async () => {
		await render(MemberRoles, {
			catalog: [role('crm.user', 'sales'), role('crm.manager', 'sales'), role('hr.user', 'people')],
			assigned: ['crm.user'],
			onGrant: () => {},
			onRevoke: () => {}
		});

		const nav = document.querySelector('nav[aria-label="Workspaces"]')!;
		const entries = [...nav.querySelectorAll('button')].map((b) =>
			b.textContent!.replace(/\s+/g, ' ').trim()
		);
		expect(entries).toEqual(['All workspaces 1/3', 'PEOPLE 0/1', 'SALES 1/2']);

		(nav.querySelectorAll('button')[1] as HTMLButtonElement).click();
		await new Promise((r) => setTimeout(r));
		const labels = [...document.querySelectorAll('li label')].map((l) => l.textContent);
		expect(labels.some((t) => t?.includes('hr.user'))).toBe(true);
		expect(labels.some((t) => t?.includes('crm.manager'))).toBe(false);
	});

	it('shows a role that comes with a held one as held, and locked', async () => {
		await render(MemberRoles, {
			catalog: [
				{ ...role('crm.crm_user', 'crm'), label: 'CRM user' },
				{ ...role('crm_lead.crm_user', 'crm'), label: 'Leads user', granted_with: ['crm.crm_user'] }
			],
			assigned: ['crm.crm_user'],
			onGrant: () => {},
			onRevoke: () => {}
		});
		const lead = document.querySelector<HTMLButtonElement>('[aria-label="Revoke Leads user"]');
		expect(lead?.getAttribute('aria-checked')).toBe('true');
		expect(lead?.disabled).toBe(true);
		expect(document.body.textContent).toContain('Comes with CRM user');
	});

	it('gives a workspace every role the member lacks, never the administrator', async () => {
		let given: string[] = [];
		await render(MemberRoles, {
			catalog: [
				role('crm.user', 'sales'),
				role('crm.manager', 'sales'),
				role('hr.user', 'people'),
				{ ...role('org_admin', 'sales'), plugin: null }
			],
			assigned: ['crm.user'],
			canManageAdmin: true,
			onGrant: () => {},
			onRevoke: () => {},
			onGrantAll: (names) => {
				given = names;
			}
		});
		const button = document.querySelector<HTMLButtonElement>('[aria-label="Give all 1 SALES roles"]');
		expect(button).not.toBeNull();
		button!.click();
		expect(given).toEqual(['crm.manager']);
	});
});
