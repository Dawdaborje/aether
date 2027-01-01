import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';

let placed = false;
const call = vi.fn(async (fn: string, _args?: Record<string, unknown>) => {
	if (fn === 'place') {
		placed = true;
		return { ok: true, data: {} };
	}
	const near = [
		{ id: 'line:1', name: 'QCell', kind: 'internet', state: 'warning', href: '/lines' },
		{ id: 'device:1', name: 'Yard', kind: 'access_point', state: 'online', href: '/devices/1' }
	];
	return {
		ok: true,
		data: {
			rows: placed ? [{ id: 'router:a', label: 'Main', lat: 13.45, lon: -15.4, near }] : [],
			unplaced: placed ? [] : [{ id: 'router:a', label: 'Main' }],
			start: { lat: 13.45, lon: -15.4, zoom: 8 }
		}
	};
});

const page = { plugin: 'netops', tick: 0, args: {}, call };
vi.mock('$lib/pages/pageContext.svelte', async (original) => ({
	...(await original<typeof import('$lib/pages/pageContext.svelte')>()),
	getPageState: () => page
}));
vi.mock('$lib/pages/liveTopic.svelte', () => ({ useLiveTopic: () => ({ n: 0 }) }));
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));

const { default: MapViewWidget } = await import('./MapViewWidget.svelte');

describe('MapViewWidget', () => {
	it('opens where the plugin says, gives a router its place and draws what stands around it', async () => {
		const screen = render(MapViewWidget, {
			node: { type: 'view', source: 'places', place: 'place', open: '/routers/{id}' }
		});
		await screen.getByRole('button', { name: 'Place Main' }).click();
		await screen.getByRole('button', { name: 'Use the middle of the map' }).click();
		await vi.waitFor(() =>
			expect(call).toHaveBeenCalledWith('place', { id: 'router:a', lat: 13.45, lon: -15.4 })
		);
		await expect
			.element(screen.getByRole('link', { name: 'QCell: losing data' }))
			.toHaveAttribute('href', expect.stringContaining('/lines'));
		await expect.element(screen.getByRole('link', { name: 'Yard: up' })).toBeVisible();
	});
});
