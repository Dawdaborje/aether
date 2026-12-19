import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';

const goto = vi.fn();
const theme = { source: 'organization', shell: {} as { home?: { route?: string } } };

vi.mock('$app/navigation', () => ({ goto: (...args: unknown[]) => goto(...args) }));
vi.mock('$app/paths', () => ({ base: '/web', resolve: (path: string) => `/web${path}` }));
vi.mock('$lib/theme/themeStore.svelte', () => ({
	themeStore: {
		get theme() {
			return theme;
		},
		loadFromApi: vi.fn()
	}
}));

import { gotoLanding, gotoPluginPage, nextSlug } from './landing';

describe('nextSlug', () => {
	it('keeps the query string of a path inside the app', () => {
		expect(nextSlug('/crm/leads/?view=board&q=a?b')).toBe('crm/leads?view=board&q=a?b');
	});

	it('refuses anything that could leave the app', () => {
		for (const next of ['//evil.test', '/\\evil.test', 'https://evil.test', '/\t/evil.test', null])
			expect(nextSlug(next)).toBeNull();
	});
});

describe('gotoLanding', () => {
	beforeEach(() => {
		goto.mockReset();
		theme.shell = {};
	});

	it('sends a developer to the desk and passes the navigation options on', async () => {
		await gotoLanding({ is_super_user: true }, { replaceState: true });
		expect(goto).toHaveBeenCalledWith('/web/desk/apps', { replaceState: true });
	});

	it('sends a member to the app launcher', async () => {
		await gotoLanding({ is_super_user: false }, { replaceState: true });
		expect(goto).toHaveBeenCalledWith('/web/apps', { replaceState: true });
	});

	it("sends a member to the theme's home page when it names one", async () => {
		theme.shell = { home: { route: '/crm' } };
		await gotoLanding({ is_super_user: false }, { replaceState: true });
		expect(goto).toHaveBeenCalledWith('/web/crm', { replaceState: true });
	});

	it('keeps the history entry unless asked to replace it', async () => {
		await gotoLanding({ is_super_user: true });
		expect(goto).toHaveBeenCalledWith('/web/desk/apps', {});
	});
});

describe('gotoPluginPage', () => {
	it('opens the app root for an empty slug', async () => {
		goto.mockReset();
		await gotoPluginPage('', { replaceState: true });
		expect(goto).toHaveBeenCalledWith('/web', { replaceState: true });
	});
});
