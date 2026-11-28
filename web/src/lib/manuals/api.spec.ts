import { describe, expect, it } from 'vite-plus/test';
import { manualPath, parseManualLink } from './api';

describe('manual links', () => {
	it('reads the links the server writes', () => {
		expect(parseManualLink('manual:crm/contacts')).toEqual({ plugin: 'crm', slug: 'contacts', anchor: '' });
		expect(parseManualLink('manual:crm/guides/import#csv')).toEqual({
			plugin: 'crm',
			slug: 'guides/import',
			anchor: 'csv'
		});
		expect(parseManualLink('manual:crm/contacts.md#a')?.slug).toBe('contacts');
	});

	it('ignores anything else', () => {
		for (const href of ['https://x.test', '/crm', 'javascript:alert(1)', 'manual:', 'manual:crm', '#top']) {
			expect(parseManualLink(href), href).toBeNull();
		}
	});

	it('builds the page path', () => {
		expect(manualPath('crm', 'guides/import', 'csv')).toBe('/manuals/crm/guides/import#csv');
	});
});
