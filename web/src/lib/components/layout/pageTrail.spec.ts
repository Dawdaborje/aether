import { describe, expect, it } from 'vite-plus/test';
import { pageName, tabTitle } from './pageTrail.svelte';

describe('the browser tab', () => {
	it('names the record, what it is and the application', () => {
		expect(tabTitle(pageName([{ label: 'Ada Example', kind: 'Employee' }]), 'Acme')).toBe(
			'Ada Example - Employee | Acme'
		);
		expect(pageName([{ label: 'Ada Example *', kind: 'Employee' }])).toBe('Ada Example - Employee');
	});
	it('names a page once, and after what it belongs to', () => {
		expect(pageName([{ label: 'Employees', kind: 'Employees' }])).toBe('Employees');
		expect(pageName([{ label: 'Employee *', kind: 'Employee' }])).toBe('Employee');
		expect(pageName([{ label: 'Acme' }, { label: 'Members' }])).toBe('Members - Acme');
	});
	it('says it is loading until the page has a name', () => {
		expect(tabTitle(null, 'Aether')).toBe('Loading...');
		expect(tabTitle('', '')).toBe('Loading...');
		expect(tabTitle('', 'Acme')).toBe('Acme');
		expect(tabTitle('Employees', '')).toBe('Employees');
	});
	it('gets a name from every page, or from a layout above it', () => {
		const files = import.meta.glob('/src/routes/**/+{page,layout}.svelte', {
			query: '?raw',
			import: 'default',
			eager: true
		}) as Record<string, string>;
		const names = (path: string) =>
			/<ControlPanel|titleCrumb\(|tabName\(|<SettingsShell|<PageRenderer/.test(files[path] ?? '');
		const unnamed = Object.keys(files).filter((path) => {
			if (!path.endsWith('+page.svelte') || names(path)) return false;
			const parts = path.split('/').slice(0, -1);
			return !parts.some((_, i) => names(`${parts.slice(0, i + 1).join('/')}/+layout.svelte`));
		});
		// The start page only sends people on.
		expect(unnamed).toEqual(['/src/routes/+page.svelte']);
	});
});
