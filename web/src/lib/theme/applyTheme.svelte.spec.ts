import { afterEach, describe, expect, it } from 'vite-plus/test';
import { applyTheme } from './applyTheme';
import { defaultTheme } from './default';
import type { ThemeConfig } from './types';

const custom: ThemeConfig = {
	...defaultTheme,
	name: 'soft',
	source: 'organization',
	tokens: {
		...defaultTheme.tokens,
		light: { ...defaultTheme.tokens.light, primary: '#7c3aed' },
		field: { style: 'outline' },
		table: { header: 'plain', rows: 'zebra' }
	},
	shell: { css: "[data-part='ui.card'] { box-shadow: 0 4px 18px black }" }
};

describe('applyTheme', () => {
	afterEach(() => {
		document.getElementById('late-app-css')?.remove();
		applyTheme(defaultTheme);
	});

	it("keeps the theme's styles after stylesheets added later, so its tokens win", () => {
		applyTheme(defaultTheme);
		// In dev, Vite injects the app's own CSS after the first applyTheme.
		const late = document.createElement('style');
		late.id = 'late-app-css';
		document.head.appendChild(late);

		applyTheme(custom);
		const order = [...document.head.children].map((el) => el.id);
		expect(order.indexOf('aether-theme')).toBeGreaterThan(order.indexOf('late-app-css'));
		expect(order.indexOf('aether-theme-css')).toBeGreaterThan(order.indexOf('late-app-css'));
	});

	it('leaves nothing of a custom theme behind when switching back to the default', () => {
		applyTheme(custom);
		expect(document.getElementById('aether-theme-css')).not.toBeNull();
		expect(document.documentElement.dataset.field).toBe('outline');

		applyTheme(defaultTheme);
		expect(document.getElementById('aether-theme-css')).toBeNull();
		expect(document.getElementById('aether-theme')?.textContent).not.toContain('#7c3aed');
		const { field, tableHeader, tableRows, tableDensity } = document.documentElement.dataset;
		expect([field, tableHeader, tableRows, tableDensity]).toEqual([
			undefined,
			undefined,
			undefined,
			undefined
		]);
	});
});
