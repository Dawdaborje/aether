import { expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import BoardPeriod from './BoardPeriod.svelte';

const props = {
	id: 'p',
	label: 'Period',
	choices: [
		['this_month', 'This month'],
		['last_month', 'Last month']
	] as [string, string][]
};

it('answers a range from two clicks, whichever comes first', async () => {
	const onchange = vi.fn();
	render(BoardPeriod, {
		...props,
		value: { from: '2026-11-02', to: '2026-11-20' },
		onchange
	});
	const trigger = document.querySelector<HTMLButtonElement>('#p')!;
	expect(trigger.textContent).toContain('20');
	trigger.click();
	await vi.waitFor(() =>
		expect(document.querySelectorAll('[aria-pressed="true"]')).toHaveLength(19)
	);
	const day = (n: string) =>
		[...document.querySelectorAll<HTMLButtonElement>('button[aria-pressed][aria-label]')]
			.filter((b) => b.textContent?.trim() === n)
			.at(-1)!;
	day('15').click();
	await vi.waitFor(() => expect(document.body.textContent).toContain('Now the last day'));
	day('5').click();
	expect(onchange).toHaveBeenCalledWith({ from: '2026-11-05', to: '2026-11-15' });
});

it('answers the name of a quick choice', async () => {
	const onchange = vi.fn();
	render(BoardPeriod, { ...props, value: 'this_month', onchange });
	document.querySelector<HTMLButtonElement>('#p')!.click();
	await vi.waitFor(() => expect(document.body.textContent).toContain('Last month'));
	[...document.querySelectorAll('button')]
		.find((b) => b.textContent?.trim() === 'Last month')!
		.click();
	expect(onchange).toHaveBeenCalledWith('last_month');
});
