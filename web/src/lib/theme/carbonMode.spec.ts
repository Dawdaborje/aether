import { afterEach, describe, expect, it, vi } from 'vite-plus/test';

const store = vi.hoisted(() => ({
	userMode: null as 'light' | 'dark' | null,
	theme: { colorMode: 'system' as 'light' | 'dark' | 'system' }
}));
vi.mock('./themeStore.svelte', () => ({ themeStore: store }));

import { carbonThemeFor, syncCarbonMode } from './carbonMode.svelte';

function stubDom(prefersDark: boolean) {
	const attrs: Record<string, string> = {};
	vi.stubGlobal('document', {
		documentElement: { setAttribute: (k: string, v: string) => (attrs[k] = v) }
	});
	const mq = new EventTarget() as EventTarget & { matches: boolean };
	mq.matches = prefersDark;
	vi.stubGlobal(
		'matchMedia',
		vi.fn((q: string) => {
			expect(q).toBe('(prefers-color-scheme: dark)');
			return mq;
		})
	);
	return { attrs, mq };
}

describe('carbonThemeFor', () => {
	it('maps the viewer mode and the system preference to a Carbon theme', () => {
		expect(carbonThemeFor('light', true)).toBe('white');
		expect(carbonThemeFor('dark', false)).toBe('g100');
		expect(carbonThemeFor(null, true)).toBe('g100');
		expect(carbonThemeFor(null, false)).toBe('white');
	});
});

describe('syncCarbonMode', () => {
	afterEach(() => {
		vi.unstubAllGlobals();
		store.userMode = null;
		store.theme.colorMode = 'system';
	});

	it('follows a live prefers-color-scheme change while on system mode', () => {
		const { attrs, mq } = stubDom(false);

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

	it("uses the theme's forced mode when the viewer has no choice", () => {
		store.theme.colorMode = 'dark';
		const { attrs } = stubDom(false);
		const stop = syncCarbonMode();
		expect(attrs.theme).toBe('g100');
		stop();
	});
});
