import { describe, expect, it } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import Harness from './parts.harness.svelte';

const part = (name: string) => document.querySelector(`[data-part="${name}"]`);

describe('ui styling hooks', () => {
	it('marks each component with a stable data-part and its options', async () => {
		await render(Harness);

		const button = part('ui.button');
		expect(button?.getAttribute('data-variant')).toBe('outline');
		expect(button?.getAttribute('data-size')).toBe('sm');
		expect(part('ui.badge')?.getAttribute('data-variant')).toBe('secondary');
		for (const name of [
			'ui.input',
			'ui.select.trigger',
			'ui.card',
			'ui.card.header',
			'ui.card.title',
			'ui.tabs',
			'ui.tabs.list',
			'ui.tabs.trigger',
			'ui.tabs.content',
			'ui.table',
			'ui.table.row',
			'ui.table.cell'
		]) {
			expect(part(name), name).not.toBeNull();
		}
		// A trigger wrapper's ui part does not replace the button's; a page's own part does.
		expect(
			document.querySelector('[data-testid="trigger-button"]')?.getAttribute('data-part')
		).toBe('ui.button');
		expect(part('page.button')?.getAttribute('data-variant')).toBe('default');
		await expect.poll(() => part('ui.dialog.content')).not.toBeNull();
		expect(part('ui.dialog.overlay')).not.toBeNull();
	});
});
