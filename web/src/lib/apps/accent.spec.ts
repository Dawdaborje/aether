import { describe, expect, it } from 'vite-plus/test';
import { appAccent } from './accent';

describe('appAccent', () => {
	it('is stable per id and always one of the five chart colours', () => {
		expect(appAccent('crm')).toBe(appAccent('crm'));
		const used = new Set(['crm', 'sales', 'hr', 'inventory', 'helpdesk', 'a', ''].map(appAccent));
		for (const colour of used) expect(colour).toMatch(/^var\(--chart-[1-5]\)$/);
		expect(used.size).toBeGreaterThan(1);
	});
});
