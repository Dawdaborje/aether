import { afterEach, describe, expect, it, vi } from 'vite-plus/test';
import { page } from 'vite-plus/test/browser';
import source from '../../../static/lite.js?raw';

const asked: { url: string; body: Record<string, unknown> | null }[] = [];
let blocks: object[] = [];
let answers: Record<string, [number, unknown]> = {};

/** Answers the calls of `lite.js` like the server, so that nothing leaves the test. */
class Server {
	readyState = 0;
	status = 0;
	responseText = '';
	url = '';
	onreadystatechange = () => {};
	open(_: string, url: string) {
		this.url = url;
	}
	setRequestHeader() {}
	send(body: string | null) {
		asked.push({ url: this.url, body: body && JSON.parse(body) });
		const name = this.url.split('/').pop() ?? '';
		const [status, data] = answers[name] ?? [
			200,
			this.url.startsWith('/api/ui/pages')
				? {
						plugin: 'p',
						title: 'Wi-Fi',
						params: { id: '7' },
						page: { children: [{ type: 'blocks', source: 'src', name: 'login', picture: 'pic' }] }
					}
				: { theme: { accent: '#aa0000', card: 'red;x:url(//evil)' }, blocks }
		];
		setTimeout(() => {
			this.readyState = 4;
			this.status = status;
			this.responseText = JSON.stringify(data);
			this.onreadystatechange();
		});
	}
}
const show = async (list: object[], other: typeof answers = {}) => {
	[blocks, answers] = [list, other];
	vi.stubGlobal('XMLHttpRequest', Server);
	document.cookie = 'aether_csrf=t; Path=/';
	// oxlint-disable-next-line typescript/no-implied-eval -- our own file, run as a page runs it
	new Function(source)();
	await vi.waitFor(() =>
		expect(document.getElementById('c')?.textContent).not.toMatch(/^(Loading…)?$/)
	);
	return document.getElementById('c')!;
};

afterEach(() => {
	vi.unstubAllGlobals();
	document.getElementById('p')?.remove();
	asked.length = 0;
});

describe('lite.js', () => {
	it('draws words as words and leaves out what is not allowed', async () => {
		const card = await show([
			{ id: 'a', type: 'text', text: '<img src=x onerror=alert(1)>' },
			{ id: 'b', type: 'button', text: 'Bad', link: { kind: 'web', value: 'javascript:alert(1)' } },
			{ id: 'c', type: 'button', text: 'Out', link: { kind: 'local', value: 'http://evil.com' } },
			{ id: 'd', type: 'button', text: 'Buy', link: { kind: 'route', value: '/portal/buy?x=1' } },
			{ id: 'e', type: 'made-up', text: 'no' }
		]);
		expect(card.querySelector('img')).toBeNull();
		expect([...card.querySelectorAll('a')].map((a) => a.getAttribute('href'))).toEqual([
			'/web/portal/buy?x=1'
		]);
		expect(card.style.backgroundColor).toBe('');
		expect(asked.at(-1)).toEqual({
			url: '/api/plugins/p/src',
			body: { id: '7', page: 'login' }
		});
	});

	it('sends a code, and says what is wrong with it', async () => {
		const card = await show(
			[
				{
					id: 'f',
					type: 'form',
					function: 'connect',
					button: 'Connect',
					fields: [{ name: 'code', label: 'Your code', type: 'code' }]
				}
			],
			{ connect: [400, { error: 'No such code' }] }
		);
		await page.getByLabelText('Your code').fill('ABCD');
		await page.getByRole('button', { name: 'Connect' }).click();
		await expect.element(page.getByRole('alert')).toHaveTextContent('No such code');
		expect(asked.at(-1)?.body).toEqual({ id: '7', page: undefined, code: 'ABCD' });
		expect(card.querySelector('button')?.disabled).toBe(false);
	});

	it('draws an offer: a scene, the time left, a box to tick and the old price', async () => {
		const card = await show(
			[
				{ id: 's', type: 'scene', scene: 'snow', text: 'Merry Christmas!', color: '#0f3d2e' },
				{ id: 'x', type: 'scene', scene: 'made-up', text: 'no' },
				{ id: 'n', type: 'countdown', text: 'Ends in', seconds: 7200 },
				{
					id: 'f',
					type: 'form',
					function: 'claim',
					button: 'Get it',
					fields: [
						{ name: 'phone', label: 'Your number', type: 'tel' },
						{ name: 'agree', label: 'Tell me more', type: 'check' }
					]
				},
				{ id: 'c', type: 'cards', items: [{ title: 'Day', detail: 'D80', was: 'D100' }] }
			],
			{ claim: [400, { error: 'No' }] }
		);
		expect(card.querySelectorAll('.scene')).toHaveLength(1);
		expect(card.textContent).toContain('Ends in 2 h');
		expect(card.querySelector('.cards s')?.textContent).toBe('D100');
		await page.getByRole('button', { name: 'Get it' }).click();
		await expect.element(page.getByRole('alert')).toHaveTextContent('No');
		expect(asked.at(-1)?.body).not.toHaveProperty('agree');
		await page.getByLabelText('Tell me more').click();
		await page.getByRole('button', { name: 'Get it' }).click();
		await vi.waitFor(() => expect(asked.at(-1)?.body).toHaveProperty('agree', 'on'));
	});

	it('says so when the server fails, with a way to try again', async () => {
		const card = await show([], { src: [500, null] });
		expect(card.textContent).toContain('The request failed (500).');
		expect(card.textContent).toContain('Try again');
	});
});
