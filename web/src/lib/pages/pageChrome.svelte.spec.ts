import { page } from 'vite-plus/test/browser';
import { describe, expect, it } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import Harness from './pageChrome.harness.svelte';

describe('PageChrome refresh registration', () => {
	it('publishes group-by options and the refresh model without an effect loop', async () => {
		await render(Harness);

		await expect.element(page.getByTestId('models')).toMatchTextContent('employee');
		await expect.element(page.getByTestId('groups')).toMatchTextContent('department');
	});
});
