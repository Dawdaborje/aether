import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import BoardFilterBar from './BoardFilterBar.svelte';

const month = {
	name: 'month',
	label: 'Month',
	kind: 'select',
	value: ['b'],
	options: [
		{ value: 'a', label: 'November' },
		{ value: 'b', label: 'December' }
	]
};

describe('BoardFilterBar', () => {
	it('draws a single select as a dropdown that holds one value', async () => {
		const onchange = vi.fn();
		render(BoardFilterBar, {
			filters: [{ ...month, single: true }] as never,
			values: { month: ['b'] },
			onchange
		});
		const select = document.querySelector('select')!;
		expect(select.selectedOptions[0].textContent?.trim()).toBe('December');
		select.selectedIndex = 0;
		select.dispatchEvent(new Event('change', { bubbles: true }));
		expect(onchange).toHaveBeenCalledWith('month', ['a'], true);
	});

	it('keeps several values without it', async () => {
		const onchange = vi.fn();
		const { container } = await render(BoardFilterBar, {
			filters: [month] as never,
			values: { month: ['b'] },
			onchange
		});
		container.querySelector('button')!.click();
		expect(onchange).toHaveBeenCalledWith('month', ['b', 'a'], true);
	});
});
