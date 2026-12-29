import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';

const call = vi.fn();
vi.mock('$app/navigation', () => ({ goto: vi.fn() }));
vi.mock('$lib/pages/pageContext.svelte', () => ({
	getPageState: () => ({ plugin: 'p', args: { r: '1' }, call }),
	text: (value: unknown) => (typeof value === 'string' && value ? value : undefined)
}));
const { default: BlocksWidget } = await import('./BlocksWidget.svelte');

const show = (blocks: object[], extra = {}) => {
	call.mockImplementation(async (fn: string) =>
		fn === 'src'
			? { ok: true, data: { theme: {}, blocks, ...extra } }
			: { ok: false, error: 'No such code' }
	);
	return render(BlocksWidget, {
		node: { type: 'blocks', source: 'src', name: 'login', picture: 'pic', fragment: 'time,out' }
	});
};
const body = () => document.body;
const until = (check: () => void) => vi.waitFor(check, { timeout: 3000 });

beforeEach(() => {
	call.mockReset();
	location.hash = '';
});

describe('<blocks>', () => {
	it('draws words as words, whatever they look like', async () => {
		await show([{ id: 'a', type: 'text', text: '<img src=x onerror=alert(1)><b>hi</b>' }]);
		await until(() => expect(body().textContent).toContain('<b>hi</b>'));
		expect(body().querySelector('[data-part="blocks"] :is(img, b)')).toBeNull();
		expect(call).toHaveBeenCalledWith('src', { r: '1', page: 'login' }, { quiet: true });
	});

	it('says what kind of device it is only when the page asks for it', async () => {
		call.mockResolvedValue({ ok: true, data: { blocks: [] } });
		vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue(
			'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7)'
		);
		await render(BlocksWidget, {
			node: { type: 'blocks', source: 'src', name: 'paid', send: 'device_type' }
		});
		await until(() =>
			expect(call).toHaveBeenCalledWith(
				'src',
				{ r: '1', page: 'paid', device_type: 'iPhone' },
				{ quiet: true }
			)
		);
		vi.restoreAllMocks();
	});

	it('draws icons in buttons, and links in a header', async () => {
		const link = { kind: 'phone', value: '7700000' };
		await show([
			{ id: 'h', type: 'band', title: 'Cafe', links: [{ text: 'Call us', icon: 'phone', link }] },
			{ id: 'b', type: 'button', text: 'Go', icon: 'arrow-right', link }
		]);
		await until(() => expect(body().querySelector('.band a')).not.toBeNull());
		expect(body().querySelector('.band a')?.getAttribute('href')).toBe('tel:7700000');
		expect(body().querySelectorAll('.band a svg, a.button svg').length).toBe(3);
	});

	it('keeps the place of a logo that is not here yet', async () => {
		await show([{ id: 'h', type: 'band', title: 'Cafe', image: 'late' }]);
		await until(() => expect(body().querySelector('.band .wait')).not.toBeNull());
		expect(body().querySelector<HTMLElement>('.band .wait')?.offsetHeight).toBeGreaterThan(90);
	});

	it('sends a kept value, and forgets it before the form is drawn', async () => {
		document.cookie = 'aether_kept_code=OLD-2345; Path=/';
		call.mockResolvedValue({
			ok: true,
			data: {
				remember: { code: '' },
				blocks: [
					{
						id: 'f',
						type: 'form',
						function: 'connect',
						button: 'Connect',
						fields: [{ name: 'code', label: 'Code', type: 'code', remember: 'code' }]
					}
				]
			}
		});
		await render(BlocksWidget, {
			node: { type: 'blocks', source: 'src', name: 'login', fragment: 'code', send: 'code' }
		});
		await until(() => expect(body().querySelector('form input')).not.toBeNull());
		expect(call).toHaveBeenCalledWith(
			'src',
			{ code: 'OLD-2345', r: '1', page: 'login' },
			{ quiet: true }
		);
		expect(body().querySelector<HTMLInputElement>('form input')?.value).toBe('');
		expect(document.cookie).not.toContain('aether_kept_code');
	});

	it('draws nothing for a block it does not know, and no button without a safe place to go', async () => {
		await show([
			{ id: 'a', type: 'html', text: 'SECRET' },
			{
				id: 'b',
				type: 'button',
				text: 'EVIL',
				link: { kind: 'web', value: 'javascript:alert(1)' }
			},
			{
				id: 'c',
				type: 'button',
				text: 'Good',
				link: { kind: 'web', value: 'https://example.com/' }
			}
		]);
		await until(() => expect(body().textContent).toContain('Good'));
		expect(body().textContent).not.toMatch(/SECRET|EVIL/);
	});

	it('draws a table of words, with a heading row when asked', async () => {
		const cells = [
			['Time', 'Price'],
			['1 - 5 hours', '<b>D10</b>']
		];
		await show([
			{ id: 'a', type: 'table', header: true, cells },
			{ id: 'b', type: 'table', cells: [['x', 5], 'odd'] }
		]);
		await until(() => expect(body().querySelectorAll('table').length).toBe(2));
		expect([...body().querySelectorAll('th')].map((h) => h.textContent)).toEqual(['Time', 'Price']);
		expect([...body().querySelectorAll('td')].map((d) => d.textContent)).toEqual([
			'1 - 5 hours',
			'<b>D10</b>',
			'x',
			''
		]);
	});

	it('stays usable when a picture does not come', async () => {
		await show([
			{ id: 'a', type: 'image', image: 'gone' },
			{ id: 'b', type: 'text', text: 'still here' }
		]);
		await until(() => expect(call).toHaveBeenCalledWith('pic', { id: 'gone' }));
		expect(body().textContent).toContain('still here');
		expect(body().querySelector('[data-part="blocks"] img')).toBeNull();
	});

	it('sends what was typed and says what went wrong', async () => {
		await show([
			{
				id: 'a',
				type: 'form',
				function: 'login',
				button: 'Connect',
				fields: [{ name: 'code', label: 'Code', type: 'code' }]
			}
		]);
		await until(() => expect(body().querySelector('input[name="code"]')).toBeTruthy());
		body().querySelector<HTMLInputElement>('input[name="code"]')!.value = 'ABCD';
		body().querySelector<HTMLButtonElement>('form button')!.click();
		await until(() =>
			expect(body().querySelector('[role="alert"]')?.textContent).toBe('No such code')
		);
		expect(call).toHaveBeenCalledWith('login', { r: '1', code: 'ABCD' }, { quiet: true });
	});

	it('stays busy while the next page is on its way, so a second tap asks nothing', async () => {
		await show([
			{ id: 'a', type: 'form', function: 'login', button: 'Connect', fields: [] },
			{
				id: 'b',
				type: 'button',
				text: 'Log out',
				link: { kind: 'local', value: 'http://10.5.50.1/logout' }
			}
		]);
		const form = () => body().querySelector<HTMLButtonElement>('form button')!;
		await until(() => expect(form()).toBeTruthy());
		// the address of this page with another `#`: the browser is sent there, and the test stays
		const here = `${location.href.split('#')[0]}#next`;
		call.mockImplementation(async () => ({ ok: true, data: { open_url: here } }));
		call.mockClear();
		form().click();
		await until(() => expect(location.hash).toBe('#next'));
		await new Promise((done) => setTimeout(done, 100));
		expect([form().textContent, form().disabled]).toEqual(['Loading…', true]);
		form().click();
		expect(call).toHaveBeenCalledTimes(1);
		// back on this page: it can be used again
		dispatchEvent(new Event('pageshow'));
		await until(() => expect(form().textContent).toBe('Connect'));

		const link = [...body().querySelectorAll('a')].find((a) => a.textContent === 'Log out')!;
		const taps: boolean[] = [];
		const stop = (event: Event) => {
			taps.push(event.defaultPrevented);
			event.preventDefault(); // the test itself goes nowhere
		};
		addEventListener('click', stop);
		link.click();
		await until(() => expect(link.textContent).toBe('Loading…'));
		link.click();
		removeEventListener('click', stop);
		expect(taps).toEqual([false, true]);
		dispatchEvent(new Event('pageshow'));
	});

	it('shows values of the fragment and never sends them', async () => {
		location.hash = '#time=3600&out=http%3A%2F%2F10.5.50.1%2Flogout';
		await show([
			{ id: 'a', type: 'figure', label: 'Time left', from: 'time', format: 'duration' },
			{ id: 'b', type: 'button', text: 'Log out', link: { kind: 'local', from: 'out' } }
		]);
		await until(() => expect(body().textContent).toContain('1 h'));
		expect(body().querySelector<HTMLAnchorElement>('a.button')?.href).toBe(
			'http://10.5.50.1/logout'
		);
		expect(JSON.stringify(call.mock.calls)).not.toContain('3600');
	});

	it('sends only the fragment values `send` names, and shows the newer figures of the server', async () => {
		location.hash = '#voucher=ABCD&time=60&out=x';
		call.mockResolvedValue({
			ok: true,
			data: {
				blocks: [{ id: 'a', type: 'figure', label: 'Time left', from: 'time', format: 'duration' }],
				values: { time: '7200' }
			}
		});
		await render(BlocksWidget, {
			node: {
				type: 'blocks',
				source: 'src',
				name: 'on',
				fragment: 'voucher,time',
				send: 'voucher,out'
			}
		});
		await until(() => expect(body().textContent).toContain('2 h'));
		expect(call.mock.calls).toEqual([
			['src', { r: '1', page: 'on', voucher: 'ABCD' }, { quiet: true }]
		]);
	});

	it('puts a logo a bridge brings on a button, and nothing for any other name', async () => {
		const form = (id: string, logo: string) => {
			return { id, type: 'form', function: 'pay', button: `Pay ${id}`, fields: [], logo };
		};
		await show([
			form('a', 'modem_pay'),
			form('b', '../secret'),
			form('c', 'https://evil.example/x')
		]);
		await until(() => expect(body().textContent).toContain('Pay c'));
		const logos = [...body().querySelectorAll('form button img')].map((i) => i.getAttribute('src'));
		expect(logos).toEqual(['/web/bridges/modem_pay.svg']);
	});

	it('says in plain words when the page does not load', async () => {
		call.mockResolvedValue({ ok: false, error: 'We are closed' });
		await render(BlocksWidget, { node: { type: 'blocks', source: 'src', name: 'login' } });
		await until(() =>
			expect(body().querySelector('[role="alert"]')?.textContent).toBe('We are closed')
		);
	});
});
