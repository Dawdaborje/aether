import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

vi.mock('./themeStore.svelte', () => ({ themeStore: { userMode: null } }));

import { carbonThemeFor, syncCarbonMode } from './carbonMode.svelte';

describe('carbonThemeFor', () => {
	it('maps the viewer mode and the system preference to a Carbon theme', () => {
		expect(carbonThemeFor('light', true)).toBe('white');
		expect(carbonThemeFor('dark', false)).toBe('g100');
		expect(carbonThemeFor(null, true)).toBe('g100');
		expect(carbonThemeFor(null, false)).toBe('white');
	});
});

describe('syncCarbonMode', () => {
	afterEach(() => vi.unstubAllGlobals());

	it('follows a live prefers-color-scheme change while on system mode', () => {
		const attrs: Record<string, string> = {};
		vi.stubGlobal('document', {
			documentElement: { setAttribute: (k: string, v: string) => (attrs[k] = v) }
		});
		const mq = new EventTarget() as EventTarget & { matches: boolean };
		mq.matches = false;
		vi.stubGlobal(
			'matchMedia',
			vi.fn((q: string) => {
				expect(q).toBe('(prefers-color-scheme: dark)');
				return mq;
			})
		);

		const stop = syncCarbonMode();
		expect(attrs.theme).toBe('white');

		mq.matches = true;
		mq.dispatchEvent(new Event('change'));
		expect(attrs.theme).toBe('g100');

		stop();
		mq.matches = false;
		mq.dispatchEvent(new Event('change'));
		expect(attrs.theme).toBe('g100');
	});
});
