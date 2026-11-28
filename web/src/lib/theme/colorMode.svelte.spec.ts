import { afterEach, describe, expect, it } from 'vite-plus/test';
import { resolveColorMode } from './applyTheme';
import { defaultTheme } from './default';
import { themeStore } from './themeStore.svelte';

const isDark = () => document.documentElement.classList.contains('dark');

describe('colour mode', () => {
	afterEach(() => {
		themeStore.setUserMode(null);
		themeStore.setTheme(defaultTheme);
	});

	it("uses the viewer's mode, else the theme's forced mode", () => {
		themeStore.setTheme({ ...defaultTheme, colorMode: 'dark' });
		expect(isDark()).toBe(true);
		themeStore.setUserMode('light');
		expect(isDark()).toBe(false);
		themeStore.setUserMode(null);
		expect(isDark()).toBe(true);
	});

	it('follows the OS when the mode is system', () => {
		const osDark = matchMedia('(prefers-color-scheme: dark)').matches;
		expect(resolveColorMode('system')).toBe(osDark ? 'dark' : 'light');
		themeStore.setTheme({ ...defaultTheme, colorMode: 'system' });
		expect(isDark()).toBe(osDark);
	});
});
