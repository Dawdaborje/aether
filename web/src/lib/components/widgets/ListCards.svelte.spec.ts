import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import ListCards from './ListCards.svelte';

describe('ListCards', () => {
	it('types card-only fields, and puts no button inside a clickable card', async () => {
		const column = (field: string, kind: string) => ({
			field,
			label: field,
			kind,
			labels: {},
			target: null
		});
		await render(ListCards, {
			rows: [{ id: 'a', code: 'x1', name: 'Acme', active: true, photo: 'data:image/gif;base64,R0lGODlhAQABAAAAACw=' }],
			// No declared columns: these are untyped guesses from the row.
			columns: [column('code', ''), column('active', '')],
			cardColumns: [column('active', 'boolean'), column('photo', 'image')],
			titleField: 'name',
			card: { fields: ['active', 'photo'] },
			layout: 'grid',
			clickable: true
		});
		const card = document.querySelector('[data-part="list.cards"] li')!;
		expect(card.textContent).toContain('Acme');
		expect(card.textContent).toContain('Yes');
		expect(card.querySelector('img')).not.toBeNull();
		expect(card.querySelector('button button')).toBeNull();
	});

	it('groups cards under folding headings and selects them', async () => {
		const onSelection = vi.fn();
		const onOpen = vi.fn();
		await render(ListCards, {
			rows: [
				{ id: 'a', name: 'Acme', city: 'Banjul' },
				{ id: 'b', name: 'Bolt', city: 'Lagos' }
			],
			columns: [{ field: 'name', label: 'Name', kind: '', labels: {}, target: null }],
			card: {},
			layout: 'grid',
			clickable: true,
			onOpen,
			onSelection,
			selected: { a: true },
			groups: {
				fields: ['city'],
				title: () => 'City',
				value: (row: Record<string, unknown>) => String(row.city)
			}
		});
		const list = document.querySelector('[data-part="list.cards"]')!;
		const headings = () => list.querySelectorAll<HTMLElement>('[data-part="list.group"] button');
		expect(headings()).toHaveLength(2);
		list.querySelectorAll<HTMLElement>('[aria-label="Select card"]')[1]!.click();
		expect(onSelection).toHaveBeenLastCalledWith({ a: true, b: true });
		expect(onOpen).not.toHaveBeenCalled();
		document.querySelector<HTMLElement>('[aria-label="Select all"]')!.click();
		expect(onSelection).toHaveBeenLastCalledWith({ a: true, b: true });
		headings()[0]!.click();
		await vi.waitFor(() => expect(list.textContent).not.toContain('Acme'));
		expect(list.textContent).toContain('Bolt');
	});
});
