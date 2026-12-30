import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';

const call = vi.fn(async () => ({
	ok: true,
	data: {
		up: 1,
		down: 1,
		routers: [
			{
				id: 'router:a',
				name: 'Main',
				place: 'Ouskeh',
				model: 'CCR2116',
				state: 'online',
				down: 0,
				busy: 14,
				weak: true,
				devices: [
					{
						id: 'device:1',
						name: 'AP front',
						kind: '',
						what: 'Access point',
						state: 'online',
						port: 'ether2',
						poe: true,
						people: '14',
						load: 14,
						weak: true
					},
					{
						id: 'device:2',
						name: 'Customer site',
						kind: 'subscription',
						what: 'For a subscription',
						state: 'online'
					}
				]
			},
			{
				id: 'router:b',
				name: 'Shop 2',
				place: '',
				model: null,
				state: 'offline',
				down: 1,
				busy: 0,
				weak: false,
				devices: [
					{ id: 'device:3', name: 'AP yard', kind: '', what: 'Access point', state: 'offline' }
				]
			}
		]
	}
}));

const page = { plugin: 'netops', tick: 0, args: {}, call };
const mapRendered = vi.fn();

vi.mock('$lib/pages/pageContext.svelte', () => ({
	getPageState: () => page,
	text: (value: unknown) => (typeof value === 'string' && value ? value : undefined),
	interpolate: (template: string, row: Record<string, unknown>) =>
		template.replace(/\{(\w+)\}/g, (_, k) => String(row[k] ?? ''))
}));
vi.mock('$lib/pages/liveTopic.svelte', () => ({ useLiveTopic: () => ({ n: 0 }) }));
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$lib/icons/AppIcon.svelte', () => ({ default: () => {} }));
vi.mock('../map/MapViewWidget.svelte', () => ({ default: () => mapRendered() }));

const { default: NetMapViewWidget } = await import('./NetMapViewWidget.svelte');

const node = {
	type: 'view',
	source: 'network_topology',
	places: 'network_places',
	open: '/netops/devices/{id}',
	map_open: '/netops/routers/{id}'
};

describe('NetMapViewWidget', () => {
	it('shows the health strip and the first router’s devices, subscription kept apart', async () => {
		const screen = render(NetMapViewWidget, { node });
		await expect.element(screen.getByText('1 up')).toBeVisible();
		await expect.element(screen.getByText('1 down').first()).toBeVisible();
		await expect.element(screen.getByRole('button', { name: /Main/ })).toBeVisible();
		await expect.element(screen.getByRole('button', { name: /Shop 2/ })).toBeVisible();
		await expect.element(screen.getByText('AP front')).toBeVisible();
		await expect.element(screen.getByText('14 · ether2 · PoE')).toBeVisible();
		await expect.element(screen.getByText('For a subscription')).toBeVisible();
	});

	it('shows another router’s devices when it is picked', async () => {
		const screen = render(NetMapViewWidget, { node });
		await expect.element(screen.getByText('AP front')).toBeVisible();
		await screen.getByRole('button', { name: /Shop 2/ }).click();
		await expect.element(screen.getByText('AP yard')).toBeVisible();
	});

	it('marks a weak-signal device in the Heat view', async () => {
		const screen = render(NetMapViewWidget, { node });
		await expect.element(screen.getByText('AP front')).toBeVisible();
		await screen.getByRole('tab', { name: 'Heat' }).click();
		await expect.element(screen.getByText('weak signal').first()).toBeVisible();
	});

	it('hands the Map view to the map widget', async () => {
		const screen = render(NetMapViewWidget, { node });
		await screen.getByRole('tab', { name: 'Map' }).click();
		await vi.waitFor(() => expect(mapRendered).toHaveBeenCalled());
	});
});
