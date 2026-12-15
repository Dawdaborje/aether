import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { consumeMagicLink, loginLocal } from './api';
import { refusal, verifyChallenge } from './challenge';

describe('sign-in challenge', () => {
	beforeEach(() => {
		vi.stubGlobal('document', { cookie: 'aether_csrf=t' });
	});

	afterEach(() => {
		vi.unstubAllGlobals();
	});

	it('loginLocal reports that a second factor is needed', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async () => Response.json({ mfa: 'code' }))
		);
		await expect(loginLocal('a', 'b')).resolves.toEqual({ mfa: 'code' });
	});

	it('consumeMagicLink reports that a second factor is needed', async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async () => Response.json({ mfa: 'enroll' }))
		);
		await expect(consumeMagicLink('t')).resolves.toEqual({ mfa: 'enroll' });
	});

	it('turns a refused answer into what the page does', () => {
		expect(refusal(401, { recovery_codes: ['a'] })).toEqual({ kind: 'codes', codes: ['a'] });
		expect(refusal(401, { reason: 'attempts' })).toEqual({ kind: 'sign-in', expired: 'attempts' });
		expect(refusal(401, null)).toEqual({ kind: 'sign-in', expired: '1' });
		expect(refusal(422, { error: 'wrong code', attempts_left: 1 })).toEqual({
			kind: 'message',
			text: 'wrong code (1 try left)'
		});
	});

	it('verifyChallenge posts the code to the challenge endpoint', async () => {
		const fetch = vi.fn(async (_input: string, _init?: RequestInit) => Response.json({ ok: true }));
		vi.stubGlobal('fetch', fetch);
		await expect(verifyChallenge('123456')).resolves.toMatchObject({ ok: true });
		const [path, init] = fetch.mock.calls[0];
		expect(path).toBe('/api/auth/mfa/challenge/verify');
		expect(init?.method).toBe('POST');
		expect(JSON.parse(init?.body as string)).toEqual({ code: '123456' });
	});
});
