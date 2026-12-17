import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';

const call = vi.fn(async (_fn: string, payload: { id: string }) => ({
	ok: true,
	data: {
		description: `board ${payload.id}`,
		filters: [{ name: 'on', value: payload.id }],
		items: []
	}
}));
// Going from one dashboard to another keeps the widget; only the route values change.
const params = $state({ id: 'a' });
const page = {
	plugin: 'prism_dashboard',
	tick: 0,
	get args() {
		return { id: params.id };
	},
	call
};
vi.mock('$lib/pages/pageContext.svelte', () => ({
	getPageState: () => page,
	text: (value: unknown) => (typeof value === 'string' && value ? value : undefined)
}));
vi.mock('$lib/pages/liveTopic.svelte', () => ({ useLiveTopic: () => ({ n: 0 }) }));
vi.mock('./BoardFilterBar.svelte', async () => ({ default: () => {} }));

const { default: BoardViewWidget } = await import('./BoardViewWidget.svelte');

describe('BoardViewWidget', () => {
	it('loads the other board, with none of the last one’s filters', async () => {
		render(BoardViewWidget, { node: { type: 'view', source: 'dashboard_board' } });
		await vi.waitFor(() => expect(document.body.textContent).toContain('board a'));

		params.id = 'b';
		await vi.waitFor(() => expect(document.body.textContent).toContain('board b'));
		expect(call).toHaveBeenLastCalledWith('dashboard_board', { id: 'b' });
	});
});
