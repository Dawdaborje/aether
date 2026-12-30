import { afterEach, beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { page } from 'vite-plus/test/browser';
import { render } from 'vitest-browser-svelte';
import type { Figures, FigureRow, RequestReport } from '$lib/requests/api';
import Harness from './RequestsPanel.harness.svelte';
import '../../../routes/layout.css';

const NOW = 1_798_635_600;
const figures = (count: number, average: number | null): Figures => ({
	count,
	refused: Math.round(count / 20),
	errors: count > 5000 ? 3 : 0,
	average_ms: average,
	median_ms: average && average * 0.8,
	p95_ms: average && average * 2.5,
	p99_ms: average && average * 4,
	max_ms: average ? 11_805 : 0,
	database_ms: average && average * 0.4,
	database_calls: 3
});
const row = (
	name: string,
	count: number,
	average: number,
	label: string | null = null
): FigureRow => ({
	name,
	label,
	...figures(count, average)
});

const report: RequestReport = {
	from: NOW - 24 * 3600,
	counted_from: NOW - 20 * 3600,
	requests: { ...figures(102_593, 34), errors: 3 },
	database: figures(310_000, 4.2),
	people: 2,
	points: Array.from({ length: 24 }, (_, i) => ({
		at: NOW - (24 - i) * 3600,
		// The first hours were before counting started.
		requests: i < 4 ? figures(0, null) : figures(3000 + ((i * 977) % 2500), 28 + ((i * 13) % 17)),
		database: i < 4 ? figures(0, null) : figures(9000, 4)
	})),
	routes: [
		row('POST /api/hooks/{org}/netops/edge_report', 22_734, 37),
		row('POST /api/plugins/netops/router_header', 15_000, 26),
		row('GET /api/ui/pages/hr', 40, 900),
		row('GET (no such address)', 6599, 2)
	],
	users: [row('(none)', 60_000, 33), row('users:1', 30_000, 40, 'Ada Example')],
	orgs: [row('ouskeh', 90_000, 35)],
	commands: [row('netops · device · db::find', 80_000, 5)],
	slowest: [
		{
			at: NOW,
			request_id: '4e104012344aa42862debfbb8eab7889',
			method: 'POST',
			route: '/api/ui/organizations/{org}/audit/verify',
			status: 200,
			ms: 11_805,
			db_ms: 12,
			user: 'Ada Example',
			org: 'ouskeh',
			cause: null
		}
	],
	failures: [
		{
			at: NOW,
			request_id: 'job-7',
			method: '',
			route: 'hr_attendance.attendance_nightly',
			status: 0,
			ms: 0,
			db_ms: 0,
			user: '(none)',
			org: 'niro',
			cause: 'hr_attendance.attendance_nightly: plugin invocation failed: plugin ran out of fuel'
		}
	]
};

describe('RequestsPanel', () => {
	let asked: string[] = [];
	beforeEach(() => {
		asked = [];
		vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
			asked.push(String(input instanceof Request ? input.url : input));
			return Response.json(report);
		});
	});
	afterEach(() => vi.restoreAllMocks());

	it('shows the figures, sorts a table and names why a job failed', async () => {
		const screen = await render(Harness);
		await expect.element(screen.getByText('102,593')).toBeVisible();
		await expect.element(screen.getByText('40% of the response time')).toBeVisible();
		await expect.element(screen.getByText(/this period is not complete/)).toBeVisible();

		const firstName = () =>
			document.querySelector('[data-slot="table-body"] tr td')?.textContent?.trim();
		expect(firstName()).toContain('edge_report');
		await screen.getByRole('button', { name: 'Average', exact: true }).click();
		await expect.poll(firstName).toBe('GET /api/ui/pages/hr');

		await screen.getByRole('tab', { name: 'Users' }).click();
		await expect.element(screen.getByRole('cell', { name: 'Ada Example' })).toBeVisible();
		await screen.getByRole('tab', { name: 'Failures (1)' }).click();
		await expect.element(screen.getByText(/ran out of fuel/)).toBeVisible();
		await expect.element(screen.getByRole('cell', { name: /^Background job/ })).toBeVisible();
	});

	it('asks for the chosen period', async () => {
		await page.viewport(390, 800);
		const screen = await render(Harness);
		await screen.getByRole('button', { name: 'Last 7 days' }).click();
		await expect.poll(() => asked.some((url) => url.endsWith('period=week'))).toBe(true);
		// Nothing pushes a phone's page sideways.
		expect(document.documentElement.scrollWidth).toBeLessThanOrEqual(390);
	});
});
