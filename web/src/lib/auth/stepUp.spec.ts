import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';

const requestStepUp = vi.fn<(need: string) => Promise<boolean>>();
vi.mock('$lib/auth/stepUp.svelte', () => ({
	requestStepUp: (need: string) => requestStepUp(need)
}));

import { apiFetch } from '$lib/api/client';

const refused = () =>
	Response.json(
		{ error: { code: 'step_up', message: 'confirm it is you', mfa: 'step_up' } },
		{ status: 403 }
	);

describe('step-up', () => {
	beforeEach(() => {
		requestStepUp.mockReset();
		vi.stubGlobal('location', { pathname: '/web/admin' });
	});
	afterEach(() => vi.unstubAllGlobals());

	it('asks for the factor, then repeats the request', async () => {
		const fetch = vi.fn().mockResolvedValueOnce(refused()).mockResolvedValueOnce(Response.json({}));
		requestStepUp.mockResolvedValue(true);
		const response = await apiFetch('/api/x', {}, fetch);
		expect(response.status).toBe(200);
		expect(fetch).toHaveBeenCalledTimes(2);
		expect(requestStepUp).toHaveBeenCalledWith('step_up');
	});

	it('repeats only once, and hands the caller a plain message', async () => {
		const fetch = vi.fn(async () => refused());
		requestStepUp.mockResolvedValue(true);
		const response = await apiFetch('/api/x', {}, fetch);
		expect(fetch).toHaveBeenCalledTimes(2);
		expect(requestStepUp).toHaveBeenCalledTimes(1);
		await expect(response.json()).resolves.toEqual({ error: 'confirm it is you', mfa: 'step_up' });
	});

	it('does not repeat when the person cancels', async () => {
		const fetch = vi.fn(async () => refused());
		requestStepUp.mockResolvedValue(false);
		expect((await apiFetch('/api/x', {}, fetch)).status).toBe(403);
		expect(fetch).toHaveBeenCalledTimes(1);
	});
});
