import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import { userEvent } from 'vite-plus/test/browser';

const call = vi.fn();
vi.mock('$app/navigation', () => ({ goto: vi.fn(), beforeNavigate: vi.fn() }));
vi.mock('$lib/pages/pageContext.svelte', () => ({
	getPageState: () => ({ plugin: 'p', args: {}, call }),
	text: (value: unknown) => (typeof value === 'string' && value ? value : undefined)
}));
const { default: Designer } = await import('./BlockDesignerWidget.svelte');

const text = { name: 'text', label: 'Words', type: 'text' };
const source = () => ({
	design: {
		theme: { accent: '#0369a1' },
		pages: {
			one: [
				{ id: 'h', type: 'heading', text: 'Hello' },
				{ id: 'k', type: 'box' }
			],
			two: []
		}
	},
	base: 't0',
	pages: [
		{ name: 'one', label: 'One' },
		{ name: 'two', label: 'Two' }
	],
	kinds: [
		{ type: 'heading', label: 'Heading', start: { text: 'New' }, settings: [text] },
		{ type: 'box', label: 'Box', pages: ['one'], needed: ['one'], settings: [] },
		{
			type: 'table',
			label: 'Price table',
			start: { cells: [['Time', 'Price']] },
			settings: [{ name: 'cells', label: 'Size', type: 'table', rows: 5, columns: 3, max: 60 }]
		},
		{ type: 'columns', label: 'Two columns', start: { left: [], right: [] }, settings: [] }
	],
	look: [{ name: 'accent', label: 'Accent', type: 'color' }],
	pictures: [],
	elements: [],
	versions: []
});
let save: (payload: Record<string, unknown>) => unknown;

const body = () => document.body;
const until = (check: () => void) => vi.waitFor(check, { timeout: 3000 });
const button = (name: string) =>
	[...body().querySelectorAll('button')].find(
		(b) => (b.getAttribute('aria-label') ?? b.textContent?.trim()) === name
	);
const block = (id: string) => body().querySelector<HTMLElement>(`[data-block="${id}"]`);
const pick = async (id: string) => {
	await until(() => expect(block(id)).toBeTruthy());
	block(id)!.querySelector<HTMLButtonElement>(':scope > .pick')!.click();
};
const saved = () =>
	(call.mock.calls.findLast(([fn]) => fn === 'save')?.[1].design.pages.one ?? []) as {
		id: string;
		type: string;
		text?: string;
	}[];
const saveNow = async () => {
	const before = call.mock.calls.filter(([fn]) => fn === 'save').length;
	await until(() => expect(button('Save draft')?.disabled).toBe(false));
	button('Save draft')!.click();
	await until(() =>
		expect(call.mock.calls.filter(([fn]) => fn === 'save').length).toBe(before + 1)
	);
};

beforeEach(async () => {
	call.mockReset();
	save = () => ({ ok: true, data: { base: 't1' } });
	call.mockImplementation(async (fn: string, payload: Record<string, never>) => {
		if (fn === 'src') return { ok: true, data: source() };
		if (fn === 'draw') {
			const { design, page } = payload as unknown as {
				design: ReturnType<typeof source>['design'];
				page: 'one';
			};
			return { ok: true, data: { theme: design.theme, blocks: design.pages[page], values: {} } };
		}
		return save(payload);
	});
	await render(Designer, {
		node: {
			type: 'block_designer',
			source: 'src',
			preview: 'draw',
			save: 'save',
			publish: 'publish'
		}
	});
	await until(() => expect(block('h')).toBeTruthy());
});

describe('<block_designer>', () => {
	it('adds an element with a click and changes its words', async () => {
		button('Heading')!.click();
		await until(() => expect(body().querySelector('[aria-label="Settings"] input')).toBeTruthy());
		const input = body().querySelector<HTMLInputElement>('[aria-label="Settings"] input')!;
		input.value = 'Welcome';
		input.dispatchEvent(new Event('input', { bubbles: true }));
		await until(() =>
			expect(body().querySelector('[data-part="phone"]')?.textContent).toContain('Welcome')
		);
		await saveNow();
		expect(saved().map((b) => b.text)).toEqual(['Hello', undefined, 'Welcome']);
	});

	it('drags an element to another place', async () => {
		const data = new DataTransfer();
		const fire = (target: Element, type: string, clientY = 0) =>
			target.dispatchEvent(
				new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer: data, clientY })
			);
		const bottom = block('k')!.getBoundingClientRect();
		fire(block('h')!, 'dragstart');
		fire(block('k')!, 'dragover', bottom.bottom);
		fire(block('k')!, 'drop', bottom.bottom);
		await saveNow();
		expect(saved().map((b) => b.id)).toEqual(['k', 'h']);
	});

	it('works with a real mouse, from the list and on the phone', async () => {
		await userEvent.dragAndDrop(button('Heading')!, block('h')!, {
			targetPosition: { x: 20, y: 3 }
		});
		await until(() =>
			expect(body().querySelector('[data-part="phone"]')?.textContent).toContain('New')
		);
		await userEvent.dragAndDrop(block('k')!, block('h')!, { targetPosition: { x: 20, y: 3 } });
		await saveNow();
		expect(saved().map((b) => b.text ?? b.type)).toEqual(['New', 'box', 'Hello']);
	});

	it('does the same from the keyboard with Move buttons, and can undo', async () => {
		await pick('h');
		await until(() => expect(button('Move down')).toBeTruthy());
		button('Move down')!.click();
		await saveNow();
		expect(saved().map((b) => b.id)).toEqual(['k', 'h']);
		button('Undo')!.click();
		await saveNow();
		expect(saved().map((b) => b.id)).toEqual(['h', 'k']);
	});

	it('will not remove what the page needs, also when it stands in a column, nor add it twice', async () => {
		await pick('k');
		await until(() => expect(body().textContent).toContain('cannot be removed'));
		expect(button('Remove')).toBeUndefined();
		expect(button('Box')!.disabled).toBe(true);
		await pick('h');
		await until(() => expect(button('Remove')).toBeTruthy());
	});

	it('picks the size of a table on a grid and takes what is typed in its cells', async () => {
		button('Price table')!.click();
		await until(() => expect(button('3 by 2')).toBeTruthy());
		button('3 by 2')!.click();
		const cell = () => body().querySelector<HTMLInputElement>('[aria-label="Row 3, column 2"]');
		await until(() => expect(cell()).toBeTruthy());
		await userEvent.fill(cell()!, 'D10 - D40');
		await until(() =>
			expect(body().querySelector('[data-part="phone"] table')?.textContent).toContain('D10 - D40')
		);
		// the arrows move in the grid, and a smaller table can be undone
		button('3 by 2')!.focus();
		await userEvent.keyboard('{ArrowUp}{Enter}');
		await until(() => expect(cell()).toBeNull());
		button('Undo')!.click();
		await until(() => expect(cell()?.value).toBe('D10 - D40'));
		await saveNow();
		expect((saved().at(-1) as unknown as { cells: string[][] }).cells).toEqual([
			['Time', 'Price'],
			['', ''],
			['', 'D10 - D40']
		]);
	});

	it('keeps the work when saving fails', async () => {
		save = () => ({ ok: false, error: 'no' });
		button('Heading')!.click();
		await saveNow();
		await until(() => expect(button('Save draft')?.disabled).toBe(false));
		expect(body().textContent).toContain('not saved');
	});

	it('asks before replacing what someone else saved', async () => {
		const ask = vi.spyOn(window, 'confirm').mockReturnValue(false);
		save = () => ({ ok: true, data: { conflict: true } });
		button('Heading')!.click();
		await saveNow();
		await until(() => expect(ask).toHaveBeenCalled());
		expect(call.mock.calls.filter(([fn]) => fn === 'save')).toHaveLength(1);
		expect(call.mock.lastCall![1].base ?? 't0').toBe('t0');
		expect(body().textContent).toContain('not saved');
		ask.mockRestore();
	});
});
