import { describe, expect, it } from 'vite-plus/test';
import {
	TOKEN_SECTIONS,
	appControls,
	clearPath,
	parseControlValue,
	readPath,
	writePath
} from './tokenGroups';

describe('token groups', () => {
	it('writes and reads nested values without touching the original', () => {
		const doc = { radius: '4px' };
		const next = writePath(doc, ['type', 'roles', 'metric', 'weight'], 300);
		expect(readPath(next, ['type', 'roles', 'metric', 'weight'])).toBe(300);
		expect(doc).toEqual({ radius: '4px' });
	});

	it('clears a value and the objects it leaves empty', () => {
		const doc = { type: { roles: { metric: { weight: 300 } }, scale: { sm: '1rem' } } };
		expect(clearPath(doc, ['type', 'roles', 'metric', 'weight'])).toEqual({
			type: { scale: { sm: '1rem' } }
		});
		expect(clearPath({ field: { style: 'outline' } }, ['field', 'style'])).toEqual({});
		expect(clearPath({ a: 1 }, ['missing', 'x'])).toEqual({ a: 1 });
	});

	it('only offers groups the server accepts', () => {
		const groups = new Set(TOKEN_SECTIONS.map((section) => section.group));
		for (const group of groups) {
			expect(['shape', 'type', 'elevation', 'motion', 'focus', 'apps', 'field', 'table']).toContain(
				group
			);
		}
	});

	it('offers app colours for the apps the theme names', () => {
		expect(appControls({})).toBeNull();
		const section = appControls({ apps: { crm: {}, accounting: {} } })!;
		expect(section.controls.map((c) => c.path.join('.'))).toContain('apps.crm.primary');
		expect(section.controls[0].path[1]).toBe('accounting');
	});

	it('keeps weights as numbers', () => {
		const weight = { path: ['type', 'roles', 'body', 'weight'], label: '' };
		expect(parseControlValue(weight, '600')).toBe(600);
		expect(parseControlValue({ path: ['focus', 'width'], label: '' }, ' 2px ')).toBe('2px');
	});
});
