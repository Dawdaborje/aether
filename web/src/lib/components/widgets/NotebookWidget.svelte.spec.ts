import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type { PageNode } from '$lib/dsl/types';

const page = vi.hoisted(() => ({
	url: new URL('http://x.test/r?tab=devices&tab2=found'),
	state: {}
}));
vi.mock('$app/state', () => ({ page }));
vi.mock('$app/navigation', async (original) => ({
	...(await original<object>()),
	replaceState: (next: string) => (page.url = new URL(next, page.url))
}));

const { default: NotebookWidget } = await import('./NotebookWidget.svelte');

const tab = (title: string, children: PageNode[] = []): PageNode => ({
	type: 'page',
	title,
	children
});
const node: PageNode = {
	type: 'notebook',
	children: [
		tab('Overview'),
		tab('Devices', [{ type: 'notebook', children: [tab('Added'), tab('Found')] }])
	]
};

describe('NotebookWidget', () => {
	beforeEach(() => (page.url = new URL('http://x.test/r?tab=devices&tab2=found')));

	it('reopens a tab inside a tab, each from its own parameter', async () => {
		const screen = await render(NotebookWidget, { node });
		const chosen = (name: string) =>
			expect.element(screen.getByRole('tab', { name })).toHaveAttribute('aria-selected', 'true');
		await chosen('Devices');
		await chosen('Found');

		await screen.getByRole('tab', { name: 'Added' }).click();
		await vi.waitFor(() => expect(page.url.search).toBe('?tab=devices'));
		await chosen('Devices');
	});
});
