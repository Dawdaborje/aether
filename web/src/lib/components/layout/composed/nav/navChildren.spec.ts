import { describe, expect, it, vi } from 'vite-plus/test';

const callPlugin = vi.fn();
vi.mock('$lib/pages/pageContext.svelte', () => ({ callPlugin }));
vi.mock('$lib/auth/session.svelte', () => ({ authSession: { me: null } }));
vi.mock('$lib/org/orgStore.svelte', () => ({ orgStore: { current: 'acme' } }));

const { childEntries, navChildren } = await import('./navChildren.svelte');

const menu = [{ label: 'Dashboards', href: '/d', icon: 'chart-column', childrenFrom: 'p.list' }];

describe('navChildren', () => {
	it('keeps only labelled paths of this app', () => {
		const rows = [
			{ label: 'A', href: '/d/1' },
			{ label: 'B', href: '//evil.example' },
			{ label: 'C', href: 'javascript:alert(1)' },
			{ label: '', href: '/d/2' },
			null
		];
		expect(childEntries(rows)).toEqual([{ label: 'A', href: '/d/1' }]);
		expect(childEntries({})).toEqual([]);
	});

	it('lists All first, and stays a link when there is nothing to list', async () => {
		callPlugin.mockResolvedValue({ ok: true, data: [{ label: 'Sales', href: '/d/1' }] });
		navChildren.load(menu);
		expect(callPlugin).toHaveBeenCalledWith('p', 'list', {}, { quiet: true });
		await vi.waitFor(() => expect(navChildren.expand(menu)[0]?.children).toHaveLength(2));
		const [section] = navChildren.expand(menu);
		expect(section?.href).toBeUndefined();
		expect(section?.children?.map((c) => [c.label, c.href])).toEqual([
			['All', '/d'],
			['Sales', '/d/1']
		]);

		callPlugin.mockResolvedValue({ ok: false });
		navChildren.load(menu);
		await vi.waitFor(() => expect(navChildren.expand(menu)).toEqual(menu));
	});
});
