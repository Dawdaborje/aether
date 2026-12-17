import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';

const calls: string[] = [];
let answer: (value: unknown) => void;
// The page state outlives a navigation: `plugin` becomes the next page's while requests are still out.
const page = {
	plugin: 'atrium_drive',
	params: {},
	args: {},
	vars: {},
	tick: 0,
	call: (fn: string) => {
		calls.push(fn.includes('.') ? fn : `${page.plugin}.${fn}`);
		return new Promise((resolve) => (answer = resolve));
	}
};
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$lib/pages/pageContext.svelte', () => ({
	getPageState: () => page,
	interpolate: (value: string) => value,
	text: (value: unknown) => (typeof value === 'string' && value ? value : undefined)
}));

const { default: FilesWidget } = await import('./FilesWidget.svelte');

describe('FilesWidget', () => {
	it('never calls its functions on the plugin of the next page', async () => {
		render(FilesWidget, {
			node: { type: 'files', source: 'drive_browse', usage: 'storage_used' }
		});
		await vi.waitFor(() => expect(calls).toEqual(['atrium_drive.drive_browse']));

		page.plugin = 'atrium_forms';
		answer({ ok: true, data: { view: 'mine', folders: [], files: [] } });
		await new Promise((resolve) => setTimeout(resolve, 50));

		expect(calls).toEqual(['atrium_drive.drive_browse']);
	});
});
