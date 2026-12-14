import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';

const call = vi.fn();
const goto = vi.fn();
vi.mock('$app/navigation', () => ({ goto }));
vi.mock('$lib/pages/pageContext.svelte', () => ({
	getPageState: () => ({ args: { id: 'new' }, call }),
	text: (value: unknown) => (typeof value === 'string' && value ? value : undefined)
}));

const { default: FlowWidget } = await import('./FlowWidget.svelte');

const field = (name: string, extra = {}) => ({
	name,
	label: name,
	type: 'text',
	value: '',
	...extra
});
const trigger = {
	id: 't',
	kind: 'trigger',
	label: 'When',
	summary: 'a note is created',
	rank: 0,
	fixed: true,
	fields: [field('model', { reload: true })]
};
const step = (id: string) => ({
	id,
	kind: 'set',
	label: `Set ${id}`,
	summary: '',
	rank: 2,
	fixed: false,
	fields: [field('value')]
});
const data = (nodes: object[], extra = {}) => ({
	ok: true,
	data: {
		title: 'My flow',
		read_only: false,
		nodes,
		palette: [{ kind: 'set', label: 'Set a field' }],
		...extra
	}
});

const button = (label: string) =>
	[...document.querySelectorAll('button')].find(
		(b) => (b.getAttribute('aria-label') ?? b.textContent?.trim()) === label
	);
const found = <T>(get: () => T | null | undefined) =>
	vi.waitFor(
		() => {
			const value = get();
			expect(value).toBeTruthy();
			return value as T;
			// The canvas is loaded on first use.
		},
		{ timeout: 5000 }
	);
const click = async (label: string) => (await found(() => button(label))).click();
const node = (id: string) =>
	found(() => document.querySelector<HTMLButtonElement>(`[data-step="${id}"]`));
const open = async (id: string) => (await node(id)).click();
const type = async (name: string, value: string) => {
	const input = await found(() =>
		document.querySelector<HTMLInputElement>(`input[name="${name}"]`)
	);
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	input.dispatchEvent(new Event('change', { bubbles: true }));
};
const widget = () =>
	render(FlowWidget, { node: { type: 'flow', source: 'f', save: 's', test: 'x' } });

beforeEach(() => {
	call.mockReset();
	goto.mockReset();
});

describe('<flow>', () => {
	it('asks the source for a new step', async () => {
		call.mockResolvedValueOnce(data([trigger])).mockResolvedValueOnce(data([trigger, step('s1')]));
		await widget();
		await click('Set a field');
		await node('s1');
		expect(call).toHaveBeenNthCalledWith(1, 'f', { id: 'new' });
		expect(call).toHaveBeenNthCalledWith(2, 'f', {
			id: 'new',
			add: 'set',
			chain: { nodes: [{ id: 't', kind: 'trigger', values: { model: '' } }] }
		});
	});

	it('asks the source again when a reload field changes', async () => {
		call.mockResolvedValue(data([trigger]));
		await widget();
		await open('t');
		await type('model', 'note');
		await vi.waitFor(() => expect(call).toHaveBeenCalledTimes(2));
		expect(call.mock.calls[1]).toEqual([
			'f',
			{ id: 'new', chain: { nodes: [{ id: 't', kind: 'trigger', values: { model: 'note' } }] } }
		]);
	});

	it('saves the whole chain and shows an error on its node', async () => {
		call.mockResolvedValueOnce(data([trigger, step('s1')])).mockResolvedValueOnce({
			ok: true,
			data: { errors: [{ node: 's1', message: 'Give a value.' }] }
		});
		await widget();
		await open('s1');
		await type('value', 'red');
		await click('Save');
		await vi.waitFor(() => expect(document.body.textContent).toContain('Give a value.'));
		expect(call.mock.calls[1][0]).toBe('s');
		expect(call.mock.calls[1][1].chain.nodes[1].values).toEqual({ value: 'red' });
		expect((await node('s1')).getAttribute('data-invalid')).toBe('true');
		expect(goto).not.toHaveBeenCalled();
	});

	it('shows what a test would do', async () => {
		call
			.mockResolvedValueOnce(data([trigger]))
			.mockResolvedValueOnce({ ok: true, data: { report: ['note 1: would set stamp'] } });
		await widget();
		await click('Test');
		await vi.waitFor(() => expect(document.body.textContent).toContain('would set stamp'));
	});

	it('offers no change when read only', async () => {
		call.mockResolvedValue(data([trigger, step('s1')], { read_only: true, notice: 'Look only.' }));
		await widget();
		await open('s1');
		await vi.waitFor(() => expect(document.body.textContent).toContain('Look only.'));
		for (const label of ['Save', 'Set a field', 'Remove', 'Move up'])
			expect(button(label)).toBeUndefined();
		expect(document.querySelector<HTMLInputElement>('input[name="value"]')?.disabled).toBe(true);
	});

	it('moves and removes steps with buttons', async () => {
		call
			.mockResolvedValueOnce(data([trigger, step('s1'), step('s2')]))
			.mockResolvedValue({ ok: true, data: {} });
		await widget();
		await open('s2');
		await click('Move up');
		await click('Save');
		await vi.waitFor(() => expect(call).toHaveBeenCalledTimes(2));
		const ids = () => call.mock.lastCall![1].chain.nodes.map((n: { id: string }) => n.id);
		expect(ids()).toEqual(['t', 's2', 's1']);
		await click('Remove');
		await click('Save');
		await vi.waitFor(() => expect(call).toHaveBeenCalledTimes(3));
		expect(ids()).toEqual(['t', 's1']);
	});

	it('gives focus back to the step when its form is closed', async () => {
		call.mockResolvedValue(data([trigger, step('s1')]));
		await widget();
		await open('s1');
		const input = await found(() =>
			document.querySelector<HTMLInputElement>('input[name="value"]')
		);
		input.focus();
		input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
		await vi.waitFor(() => expect(document.activeElement?.getAttribute('data-step')).toBe('s1'));
	});

	it('keeps a choice made while an earlier one is still loading', async () => {
		let answer: (value: unknown) => void = () => {};
		const echo = (model: string) =>
			data([{ ...trigger, fields: [field('model', { reload: true, value: model })] }]);
		call
			.mockResolvedValueOnce(echo(''))
			.mockImplementationOnce(() => new Promise((done) => (answer = done)))
			.mockImplementation(async (_fn, payload) => echo(payload.chain.nodes[0].values.model));
		await widget();
		await open('t');
		await type('model', 'first');
		await type('model', 'second');
		answer(echo('first'));
		await vi.waitFor(() => expect(call).toHaveBeenCalledTimes(3));
		expect(call.mock.lastCall![1].chain.nodes[0].values).toEqual({ model: 'second' });
		await vi.waitFor(() =>
			expect(document.querySelector<HTMLInputElement>('input[name="model"]')?.value).toBe('second')
		);
	});

	it('keeps what is typed while the form is still loading', async () => {
		let answer: (value: unknown) => void = () => {};
		const shown = (values: { model: string; label: string }) =>
			data([
				{
					...trigger,
					fields: [
						field('model', { reload: true, value: values.model }),
						field('label', { value: values.label })
					]
				}
			]);
		call
			.mockResolvedValueOnce(shown({ model: '', label: '' }))
			.mockImplementationOnce(() => new Promise((done) => (answer = done)))
			.mockImplementation(async (_fn, payload) => shown(payload.chain.nodes[0].values));
		await widget();
		await open('t');
		await type('model', 'note');
		await type('label', 'Mine');
		answer(shown({ model: 'note', label: '' }));
		await vi.waitFor(() => expect(call).toHaveBeenCalledTimes(3));
		await vi.waitFor(() =>
			expect(document.querySelector<HTMLInputElement>('input[name="label"]')?.value).toBe('Mine')
		);
	});
});
