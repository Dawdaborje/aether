import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';

const apiFetch = vi.fn();
vi.mock('$lib/api/client', () => ({ apiFetch: (...args: unknown[]) => apiFetch(...args) }));

const { importable } = await import('./imports');

const answer = (body: unknown, ok = true) => Promise.resolve({ ok, json: () => Promise.resolve(body) });

describe('importable', () => {
	beforeEach(() => apiFetch.mockReset());

	it('asks the kernel once per model and remembers the answer', async () => {
		apiFetch.mockReturnValue(answer({ importable: true }));
		expect(await importable('hr', 'employee')).toBe(true);
		expect(await importable('hr', 'employee')).toBe(true);
		expect(apiFetch).toHaveBeenCalledTimes(1);
		expect(apiFetch.mock.calls[0]![0]).toBe('/api/plugins/hr/kernel.import_ready');
	});

	it('reads a refusal or a failure as no', async () => {
		apiFetch.mockReturnValueOnce(answer({ error: 'no' }, false));
		expect(await importable('hr', 'leave_request')).toBe(false);
		apiFetch.mockReturnValueOnce(Promise.reject(new Error('offline')));
		expect(await importable('hr', 'skill')).toBe(false);
	});
});
