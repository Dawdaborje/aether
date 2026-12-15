import { describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';

const { apiFetch } = vi.hoisted(() => ({
	apiFetch: vi.fn(
		async (_url: string) =>
			new Response('a,b', {
				headers: { 'content-disposition': 'attachment; filename="lead.csv"' }
			})
	)
}));
vi.mock('$lib/api/client', () => ({ apiFetch }));

const callPlugin = vi.fn();
vi.mock('$lib/pages/pageContext.svelte', () => ({
	callPlugin: (...args: unknown[]) => callPlugin(...args)
}));

const { default: ExportDialog } = await import('./ExportDialog.svelte');

const button = (label: string) =>
	[...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === label)!;

describe('ExportDialog', () => {
	it('sends the chosen notation, waits for a background export and offers the file', async () => {
		callPlugin
			.mockResolvedValueOnce({ ok: true, data: { job: 'J1', status: 'queued' } })
			.mockResolvedValueOnce({
				ok: true,
				data: { job: 'J1', status: 'done', rows: 3, format: 'csv', download: '/api/ui/exports/J1' }
			});
		// The download itself would leave the test page.
		const clicked = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
		await render(ExportDialog, { open: true, plugin: 'crm', model: 'lead' });
		const notation = await vi.waitFor(() => {
			const found = document.querySelectorAll('select')[1];
			expect(found).toBeDefined();
			return found!;
		});
		notation.value = 'de';
		notation.dispatchEvent(new Event('change', { bubbles: true }));
		button('Download').click();
		await vi.waitFor(() => expect(document.body.textContent).toContain('3 rows'), {
			timeout: 4000
		});
		expect(callPlugin.mock.calls[0]).toEqual([
			'crm',
			'kernel.export_run',
			{ model: 'lead', format: 'csv', locale: 'de' }
		]);
		expect(callPlugin.mock.calls[1]).toEqual(['crm', 'kernel.export_status', { job: 'J1' }]);
		await vi.waitFor(() => expect(clicked).toHaveBeenCalledTimes(1));
		expect(apiFetch).toHaveBeenCalledWith('/api/ui/exports/J1');
		button('Download again').click();
		await vi.waitFor(() => expect(clicked).toHaveBeenCalledTimes(2));
	});
});
