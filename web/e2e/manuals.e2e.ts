import { expect, test, type Page } from '@playwright/test';

/*
 * The page manual is reachable in every layout. The server is stubbed: these tests check the
 * web app's side (button, floating fallback, panel); `facets/core/tests/manuals.rs` checks who
 * may see what.
 */

interface Setup {
	layout?: string;
	layoutDef?: unknown;
	css?: string;
	developer?: boolean;
}

const contacts = {
	plugin: 'crm',
	app: 'CRM',
	version: '1.0.0',
	slug: 'contacts',
	title: 'Working with contacts',
	html: '<h1 id="working-with-contacts">Working with contacts</h1><p>Press <strong>New</strong>.</p>',
	headings: [{ level: 1, id: 'working-with-contacts', text: 'Working with contacts' }],
	pages: ['/manuals']
};

async function stub(page: Page, setup: Setup = {}) {
	await page.route(/\/api\//, async (route) => {
		const { pathname } = new URL(route.request().url());
		const json = (body: unknown, status = 200) =>
			route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
		switch (pathname) {
			case '/api/auth/me':
				return json({
					user: { id: 'user:ann', username: 'ann', display_name: 'Ann', is_super_user: false, is_developer: !!setup.developer },
					session: { org_database_id: 'acme' },
					roles: [],
					can_manage_org: !!setup.developer
				});
			case '/api/auth/orgs':
				return json({ organizations: [{ db_name: 'acme', name: 'Acme', member: true }], current: 'acme' });
			case '/api/ui/theme':
				return json({
					name: 'test',
					label: 'Test',
					color_mode: 'light',
					source: 'organization',
					tokens: { light: {}, dark: {}, radius: '0.5rem', font_sans: 'sans-serif' },
					layout: setup.layout ?? 'default',
					layout_def: setup.layoutDef ?? null,
					shell: setup.css ? { css: setup.css } : null
				});
			case '/api/ui/apps':
				return json({ apps: [], categories: [] });
			case '/api/ui/manuals/for':
				return json({
					manuals: [{ plugin: 'crm', app: 'CRM', slug: 'contacts', title: contacts.title, summary: 'Add and find people.' }],
					terms: [{ plugin: 'crm', app: 'CRM', id: 'lead', term: 'Lead', definition_html: 'Someone who <em>might</em> buy.' }]
				});
			case '/api/ui/manuals':
				return json({ apps: [{ plugin: 'crm', app: 'CRM', manuals: [{ slug: 'contacts', title: contacts.title, pages: [] }] }] });
			case '/api/ui/manuals/crm/contacts':
				return json(contacts);
			default:
				// Notifications, presence, preferences…: nothing to say.
				return json({}, 404);
		}
	});
}

const button = (page: Page) => page.locator('[data-part="shell.manual"]');
const fab = (page: Page) => page.locator('[data-part="shell.manual-fab"]');

async function open(page: Page, setup: Setup) {
	await stub(page, setup);
	await page.goto('/web/manuals');
	await expect(page.getByRole('heading', { name: 'CRM' })).toBeVisible();
}

for (const [layout, developer] of [
	['default', false],
	['navbar', false],
	['desk', true],
	['custom', false]
] as const) {
	test(`the ${layout} layout shows the manual button`, async ({ page }) => {
		await open(page, { layout, developer });
		await expect(button(page)).toBeVisible();
		await expect(fab(page)).toHaveCount(0);
	});
}

test('the bare layout gets the floating button', async ({ page }) => {
	await open(page, { layout: 'bare' });
	await expect(button(page)).toHaveCount(0);
	await expect(fab(page)).toBeVisible();
});

test('a theme layout without a manual block still gets the button', async ({ page }) => {
	await open(page, {
		layoutDef: {
			name: 'sea',
			chrome: 'composed',
			regions: { topbar: { blocks: [{ type: 'brand' }, { type: 'spacer' }, { type: 'user-menu' }] } }
		}
	});
	await expect(page.locator('[data-part="shell.topbar"] [data-part="shell.manual"]')).toBeVisible();
	await expect(fab(page)).toHaveCount(0);
});

test('a theme stylesheet that hides the top bar brings out the floating button', async ({ page }) => {
	await open(page, { css: '[data-part="shell.topbar"] { display: none; }' });
	await expect(fab(page)).toBeVisible();
});

test('the panel lists the page manuals and terms, and opens a manual', async ({ page }) => {
	await open(page, {});
	await button(page).click();
	const panel = page.locator('[data-part="shell.manual-panel"]');
	await expect(panel.getByText('Lead')).toBeVisible();
	await panel.getByRole('button', { name: /Working with contacts/ }).click();
	await expect(panel.locator('strong', { hasText: 'New' })).toBeVisible();
	await expect(panel.getByRole('link', { name: /Open full page/ })).toHaveAttribute('href', '/web/manuals/crm/contacts');
	await panel.getByRole('button', { name: 'Back to the list' }).click();
	await expect(panel.getByRole('button', { name: /Working with contacts/ })).toBeVisible();
	await page.keyboard.press('Escape');
	await expect(panel).toHaveCount(0);
	// `?` opens it too.
	await page.keyboard.press('Shift+Slash');
	await expect(panel).toBeVisible();
});
