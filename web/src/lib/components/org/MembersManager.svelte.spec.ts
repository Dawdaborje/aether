import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import { authSession } from '$lib/auth/session.svelte';
import { fetchOwnershipTransfers } from '$lib/org/api';
import Harness from './MembersManager.harness.svelte';

vi.mock('$lib/org/api', () => ({
	fetchOrganizationMembers: async () => [
		{ user_id: 'u1', username: 'ada', display_name: 'Ada Example', roles: [], is_owner: true, is_active: true }
	],
	fetchOrganizationRoles: async () => [],
	fetchOwnershipTransfers: vi.fn(async () => [])
}));
vi.mock('$lib/auth/signUp', () => ({ fetchInvitations: async () => [] }));

async function open(me: { is_owner?: boolean; user: { is_super_user: boolean } }) {
	authSession.principal = { status: 'user', me } as unknown as typeof authSession.principal;
	await render(Harness, { db: 'acme', ownership: true });
	await vi.waitFor(() => expect(document.body.textContent).toContain('Ada Example'));
}
const transfer = () =>
	[...document.querySelectorAll('button')].some((b) => b.textContent?.includes('Transfer ownership'));

describe('the members of an organization', () => {
	beforeEach(() => vi.mocked(fetchOwnershipTransfers).mockClear());

	it('ask nothing an administrator may not see', async () => {
		await open({ user: { is_super_user: false } });
		expect(fetchOwnershipTransfers).not.toHaveBeenCalled();
		expect(document.querySelector('[role="alert"]')).toBeNull();
		expect(transfer()).toBe(false);
	});

	it('let the owner hand it over', async () => {
		await open({ is_owner: true, user: { is_super_user: false } });
		expect(fetchOwnershipTransfers).not.toHaveBeenCalled();
		expect(transfer()).toBe(true);
	});

	it('show a super user the ownership history', async () => {
		await open({ user: { is_super_user: true } });
		expect(fetchOwnershipTransfers).toHaveBeenCalled();
		expect(transfer()).toBe(true);
	});
});
