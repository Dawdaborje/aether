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
});
