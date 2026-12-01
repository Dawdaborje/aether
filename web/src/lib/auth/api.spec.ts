import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { loginLocal, ServerUnavailableError } from './api';

describe('loginLocal', () => {
	beforeEach(() => {
		vi.stubGlobal('document', { cookie: '' });
	});

	afterEach(() => {
		vi.unstubAllGlobals();
	});

	it('reports the server as unavailable when the request cannot be sent', async () => {
		vi.stubGlobal('fetch', vi.fn(async () => Promise.reject(new TypeError('Failed to fetch'))));
		await expect(loginLocal('a', 'b')).rejects.toBeInstanceOf(ServerUnavailableError);
	});

	it('reports the server as unavailable on a bare 5xx from the proxy', async () => {
		vi.stubGlobal('fetch', vi.fn(async () => new Response('', { status: 502 })));
		await expect(loginLocal('a', 'b')).rejects.toBeInstanceOf(ServerUnavailableError);
	});

	it("keeps the backend's own error message", async () => {
		vi.stubGlobal(
			'fetch',
			vi.fn(async () => Response.json({ error: 'invalid credentials' }, { status: 401 }))
		);
		await expect(loginLocal('a', 'b')).rejects.toThrow('invalid credentials');
	});
});
