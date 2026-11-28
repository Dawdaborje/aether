import { expect, test, type Page } from '@playwright/test';

/*
 * A theme's sign-in screen (`screens/login.xml`), as the server sends it: components already
 * expanded, assets resolved, text translated. These check the web app draws every piece and that
 * the theme's stylesheet can reach each one by its `data-part` / `data-id`.
 */

const screen = {
	name: 'login',
	layout: 'overlay',
	background: 'https://cdn.example/bg.jpg',
	aside: {
		tone: 'primary',
		align: 'center',
		id: 'promo-side',
		blocks: [
			{ type: 'brand' },
			{ type: 'heading', props: { level: 2, text: 'Bienvenue', align: 'center' } }
		]
	},
	main: {
		align: 'end',
		width: 'md',
		blocks: [
			{
				type: 'card',
				id: 'login-card',
				blocks: [
					{
						type: 'row',
						props: { align: 'between', gap: 'sm' },
						blocks: [
							{ type: 'heading', props: { level: 1, text: 'Connexion' } },
							{ type: 'link', props: { href: '/register', label: 'Créer un compte' } }
						]
					},
					{ type: 'login-form' },
					{ type: 'section', props: { tone: 'muted' }, blocks: [{ type: 'text', props: { text: 'Aide' } }] }
				]
			}
		]
	}
};

async function stub(page: Page, shell: unknown) {
	await page.route(/\/api\//, async (route) => {
		const { pathname } = new URL(route.request().url());
		const json = (body: unknown, status = 200) =>
			route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
		if (pathname === '/api/auth/me') return json({ error: 'not authenticated' }, 401);
		if (pathname === '/api/auth/methods')
			return json({ primary_method: 'local', enabled_methods: ['local'], allow_registration: true });
		if (pathname === '/api/ui/theme')
			return json({
				name: 'sea',
				label: 'Sea',
				color_mode: 'light',
				source: 'organization',
				tokens: { light: {}, dark: {}, radius: '0.5rem', font_sans: 'sans-serif' },
				layout: 'default',
				shell
			});
		return json({}, 404);
	});
}

test('a theme screen draws containers, backgrounds and the app form, each with its hook', async ({ page }) => {
	await stub(page, {
		screens: { login: screen },
		css: '[data-part="auth.card"][data-id="login-card"] { outline: 3px solid rgb(255, 0, 0); }'
	});
	await page.goto('/web/login');
	const root = page.locator('[data-part="auth.screen"]');
	await expect(root).toHaveAttribute('data-layout', 'overlay');
	await expect(root).toHaveAttribute('style', /cdn\.example\/bg\.jpg/);
	const card = page.locator('[data-part="auth.card"][data-id="login-card"]');
	await expect(card.locator('[data-part="auth.row"] [data-part="auth.heading"]')).toHaveText('Connexion');
	await expect(card.locator('[data-part="auth.row"] [data-part="auth.link"]')).toHaveAttribute('href', '/web/register');
	// The app's own form, inside the theme's card.
	await expect(card.locator('[data-part="auth.login-form"] input#username')).toBeVisible();
	await expect(card.locator('[data-part="auth.section"] [data-part="auth.text"]')).toHaveText('Aide');
	await expect(page.locator('[data-part="auth.aside"][data-id="promo-side"]')).toContainText('Bienvenue');
	// The theme's stylesheet reaches the card by its id.
	await expect(card).toHaveCSS('outline-color', 'rgb(255, 0, 0)');
});

test('the built-in screen has the same hooks for a theme stylesheet', async ({ page }) => {
	await stub(page, { css: '[data-part="auth.heading"] { color: rgb(0, 128, 0); }' });
	await page.goto('/web/login');
	await expect(page.locator('[data-part="auth.screen"]')).toHaveAttribute('data-layout', 'builtin');
	await expect(page.locator('[data-part="auth.main"] [data-part="auth.heading"]')).toHaveCSS('color', 'rgb(0, 128, 0)');
	await expect(page.locator('[data-part="auth.login-form"] input#username')).toBeVisible();
});
