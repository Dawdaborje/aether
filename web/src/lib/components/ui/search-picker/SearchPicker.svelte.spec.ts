import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import SearchPicker from './SearchPicker.svelte';

describe('SearchPicker', () => {
	it('draws its list outside itself, so a dialog cannot cut it off, and picks from it', async () => {
		const onchange = vi.fn();
		await render(SearchPicker, { items: [{ id: 'a', label: 'Acme' }], onchange });
		const root = document.querySelector('[data-part="ui.search-picker"]')!;
		root.querySelector('button')!.click();
		const option = await vi.waitFor(() => {
			const found = document.querySelector<HTMLElement>('[role="option"]');
			expect(found).not.toBeNull();
			return found!;
		});
		expect(root.contains(option)).toBe(false);
		// The popover's props must not replace the field's own classes.
		expect(root.querySelector('button')!.classList.contains('w-full')).toBe(true);
		option.click();
		expect(onchange).toHaveBeenCalledWith('a');
		await vi.waitFor(() => expect(root.textContent).toContain('Acme'));
	});

	it('takes an outside label and can be switched off', async () => {
		await render(SearchPicker, { items: [{ id: 'a', label: 'Acme' }], id: 'f', disabled: true });
		const button = document.querySelector<HTMLButtonElement>('#f')!;
		expect(button.getAttribute('aria-labelledby')).toBe('f-label f');
		expect(button.disabled).toBe(true);
	});
});
