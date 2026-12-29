import { beforeEach, describe, expect, it } from 'vite-plus/test';
import { authSession } from '$lib/auth/session.svelte';
import { orgStore } from './orgStore.svelte';

const signIn = (is_super_user: boolean) => {
	authSession.principal = { status: 'user', me: { user: { is_super_user } } } as unknown as typeof authSession.principal;
};

describe('the organization Administration opens', () => {
	beforeEach(() => {
		orgStore.current = 'acme';
	});

	it('is the current one for its own administrators', () => {
		signIn(false);
		expect(orgStore.administered).toBe('acme');
	});
});
