import { beforeEach, describe, expect, it, vi } from 'vite-plus/test';
import { render } from 'vitest-browser-svelte';
import type { ApprovalRequest } from './api';

const { apiFetch } = vi.hoisted(() => ({ apiFetch: vi.fn() }));
vi.mock('$lib/api/client', () => ({ apiFetch }));

const { notificationsStore } = await import('$lib/notifications/notificationsStore.svelte');
const { default: ApprovalPanel } = await import('./ApprovalPanel.svelte');
const { default: ApprovalsButton } = await import('./ApprovalsButton.svelte');

const request = (can: Partial<ApprovalRequest['can']>): ApprovalRequest => ({
	id: 'r1',
	plugin: 'buy',
	model: 'purchase',
	record: 'mdl_x:p1',
	title: 'chairs',
	link: null,
	transition: 'approve',
	label: 'Approve',
	requester: { id: 'users:ann', name: 'Ann' },
	state: 'open',
	reason: null,
	version: 'v1',
	step: 0,
	steps: [{ name: 'manager', min: 1, answers: [] }],
	waiting_on: [{ id: 'users:mia', name: 'Mia' }],
	step_started: new Date().toISOString(),
	deadline: null,
	created_at: new Date().toISOString(),
	closed_at: null,
	can: { answer: false, delegate: false, withdraw: false, recheck: false, ...can }
});

let shown: ApprovalRequest[] = [];
let count = 0;
const sent: { url: string; body: unknown }[] = [];
const calls = (part: string) => apiFetch.mock.calls.filter(([url]) => url.includes(part)).length;

beforeEach(() => {
	sent.length = 0;
	apiFetch.mockReset();
	apiFetch.mockImplementation(async (url: string, init: RequestInit = {}) => {
		if (init.method === 'POST') sent.push({ url, body: JSON.parse(String(init.body)) });
		if (url.includes('/count')) return Response.json({ count });
		if (url.includes('/record')) return Response.json({ requests: shown, askable: [] });
		return Response.json(shown[0]);
	});
});

const button = (label: string) =>
	[...document.querySelectorAll('button')].filter((b) => b.textContent?.trim() === label).at(-1);
const panel = async (can: Partial<ApprovalRequest['can']>) => {
	shown = [request(can)];
	await render(ApprovalPanel, { plugin: 'buy', model: 'purchase', id: 'p1' });
	await vi.waitFor(() => expect(document.body.textContent).toContain('Waiting on Mia'));
};
/** What the live stream does with a plugin event. */
const emit = (payload: unknown) => {
	const { listeners } = notificationsStore as unknown as {
		listeners: Set<(event: unknown) => void>;
	};
	for (const listener of listeners) listener({ plugin: 'approvals', event: 'approvals', payload });
};

describe('ApprovalPanel', () => {
	it('lets only an approver answer, and the requester withdraw', async () => {
		await panel({ withdraw: true });
		expect(button('Approve')).toBeUndefined();
		expect(button('Reject')).toBeUndefined();
		expect(button('Withdraw')).toBeDefined();
	});

	it('approves the version that is on screen', async () => {
		await panel({ answer: true });
		expect(button('Withdraw')).toBeUndefined();
		button('Approve')!.click();
		await vi.waitFor(() =>
			expect(sent).toEqual([
				{ url: '/api/ui/approvals/r1/answer', body: { decision: 'approve', version: 'v1' } }
			])
		);
	});

	it('rejects only with a reason', async () => {
		await panel({ answer: true });
		button('Reject')!.click();
		const field = await vi.waitFor(() => {
			const found = document.querySelector('textarea');
			expect(found).not.toBeNull();
			return found!;
		});
		button('Reject')!.click();
		await vi.waitFor(() => expect(field.getAttribute('aria-invalid')).toBe('true'));
		expect(sent).toEqual([]);
		field.value = 'too dear';
		field.dispatchEvent(new Event('input', { bubbles: true }));
		button('Reject')!.click();
		await vi.waitFor(() =>
			expect(sent[0]?.body).toEqual({ decision: 'reject', reason: 'too dear', version: 'v1' })
		);
	});

	it('says when the move itself was refused', async () => {
		shown = [{ ...request({}), state: 'failed', reason: 'the budget is closed', waiting_on: [] }];
		await render(ApprovalPanel, { plugin: 'buy', model: 'purchase', id: 'p1' });
		await vi.waitFor(() => expect(document.body.textContent).toContain('the budget is closed'));
		expect(document.body.textContent).toContain('could not be moved');
	});

	it('reads again on an event about its record, not about another', async () => {
		await panel({});
		const before = calls('/record');
		emit({ plugin: 'buy', model: 'purchase', id: 'mdl_x:other' });
		await new Promise((resolve) => setTimeout(resolve, 400));
		expect(calls('/record')).toBe(before);
		emit({ plugin: 'buy', model: 'purchase', id: 'mdl_x:p1' });
		await vi.waitFor(() => expect(calls('/record')).toBe(before + 1));
	});
});

describe('ApprovalsButton', () => {
	it('shows the count, follows events, and shows none at 0', async () => {
		count = 3;
		await render(ApprovalsButton);
		const badge = () => document.querySelector('[data-testid="approvals-count"]');
		await vi.waitFor(() => expect(badge()?.textContent?.trim()).toBe('3'));
		count = 0;
		emit({ plugin: 'buy', model: 'purchase', id: 'mdl_x:p1' });
		await vi.waitFor(() => expect(badge()).toBeNull());
		expect(document.querySelector('a[href$="/approvals"]')).not.toBeNull();
	});
});
