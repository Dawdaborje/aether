import { expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import { flushSync } from 'svelte';
vi.mock('$app/state', () => ({
	page: { url: new URL('http://x.test/hr'), data: {}, params: {}, state: {} },
	navigating: { to: null }
}));
let state: unknown;
vi.mock('$lib/pages/pageContext.svelte', async (original) => ({
	...(await original<object>()),
	getPageState: () => state
}));
const { pageTrail } = await import('$lib/components/layout/pageTrail.svelte');
const { default: PageShell } = await import('./PageShell.svelte');
const node = (over: object) =>
	({ type: 'page', title: 'Guest page', children: [], ...over }) as never;

it('a page with and without a title bar names the tab, and a closed one gives the name back', async () => {
	expect(pageTrail.name).toBe(null);
	const a = await render(PageShell, { node: node({ title: 'Employees', route: '/hr' }) });
	flushSync();
	expect(pageTrail.name).toBe('Employees');
	const b = await render(PageShell, { node: node({ shell: 'none' }) });
	flushSync();
	expect(pageTrail.name).toBe('Guest page');
	await b.unmount();
	flushSync();
	expect(pageTrail.name).toBe('Employees');
	await a.unmount();
	flushSync();
	expect(pageTrail.name).toBe(null);
});

it('a record page is named after its heading, a home page is not', async () => {
	const call = async () => ({ ok: true, data: { title: 'Main router' } });
	const heading = { type: 'heading', source: 'router_header' };
	for (const [params, name] of [
		[{ id: '1' }, 'Main router - Router'],
		[{}, 'Router']
	] as const) {
		state = { params, args: params, plugin: 'netops', model: '', tick: 0, call };
		const shown = await render(PageShell, {
			node: node({ title: 'Router', route: '/routers', children: [heading] })
		});
		await expect.element(shown.getByRole('heading', { name: 'Main router' })).toBeVisible();
		flushSync();
		expect(pageTrail.name).toBe(name);
		await shown.unmount();
	}
	state = undefined;
});
