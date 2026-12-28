import { describe, expect, it } from 'vite-plus/test';
import { OTHER_CATEGORY, categoriesOf, categoryLabel, labelCounts } from './categories';

describe('labelCounts', () => {
	it('counts an app under each of its categories and puts Other last', () => {
		const apps = [
			{ categories: ['Sales', 'Finance'] },
			{ categories: ['Sales'] },
			{ categories: [] },
			{}
		];
		expect(labelCounts(apps, categoriesOf)).toEqual([
			{ label: 'Finance', count: 1 },
			{ label: 'Sales', count: 2 },
			{ label: OTHER_CATEGORY, count: 2 }
		]);
	});
});

describe('categoryLabel', () => {
	it('returns Other for empty workspace', () => {
		expect(categoryLabel(null)).toBe(OTHER_CATEGORY);
		expect(categoryLabel('')).toBe(OTHER_CATEGORY);
	});

	it('title-cases ordinary words', () => {
		expect(categoryLabel('base')).toBe('Base');
		expect(categoryLabel('number_sequence')).toBe('Number Sequence');
	});

	it('uppercases known acronyms', () => {
		expect(categoryLabel('crm')).toBe('CRM');
		expect(categoryLabel('erp')).toBe('ERP');
		expect(categoryLabel('erp_sales')).toBe('ERP Sales');
		expect(categoryLabel('hr')).toBe('HR');
	});

	it("shows the workspace's own label instead of its id", () => {
		expect(categoryLabel('ae_themes', 'Aether Themes')).toBe('Aether Themes');
		expect(categoryLabel('ae_themes', '  ')).toBe('Ae Themes');
	});
});
