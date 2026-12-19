import { requestJson } from '$lib/chatter/api';

export interface ApprovalPerson {
	id: string;
	name: string;
}

export interface ApprovalAnswer {
	person: ApprovalPerson;
	decision: 'approve' | 'reject';
	reason: string | null;
	delegated_from: ApprovalPerson | null;
	self_approved: boolean;
	/** Given before the record changed: it no longer counts. */
	void: boolean;
	at: string;
}

/** `failed`: approved, but the move was refused when it was made. */
export type ApprovalState = 'open' | 'stuck' | 'approved' | 'rejected' | 'withdrawn' | 'failed';

export interface ApprovalRequest {
	id: string;
	plugin: string;
	model: string;
	/** `table:key`. */
	record: string;
	title: string | null;
	/** The record's page, when its plugin has one. */
	link: string | null;
	transition: string;
	label: string;
	requester: ApprovalPerson;
	state: ApprovalState;
	reason: string | null;
	/** The record as this person sees it; an answer about an older one is refused. */
	version: string;
	step: number;
	steps: { name: string; min: number; answers: ApprovalAnswer[] }[];
	waiting_on: ApprovalPerson[];
	step_started: string;
	deadline: string | null;
	created_at: string;
	closed_at: string | null;
	can: { answer: boolean; delegate: boolean; withdraw: boolean; recheck: boolean };
}

export interface Away {
	to: string;
	name: string;
	until: string;
}

const URL = '/api/ui/approvals';
const post = <T>(path: string, body: unknown) =>
	requestJson<T>(`${URL}/${path}`, { method: 'POST', body: JSON.stringify(body) });
const act = (id: string, action: string, body: unknown = {}) =>
	post<ApprovalRequest>(`${encodeURIComponent(id)}/${action}`, body);

export const approvalsApi = {
	/** What waits on the person, or with `mine` what they asked for. */
	list: (mine: boolean) =>
		requestJson<{ requests: ApprovalRequest[] }>(mine ? `${URL}?mine=true` : URL),
	count: () => requestJson<{ count: number }>(`${URL}/count`),
	ofRecord: (plugin: string, model: string, id: string) =>
		requestJson<{ requests: ApprovalRequest[]; askable: { name: string; label: string }[] }>(
			`${URL}/record?${new URLSearchParams({ plugin, model, id })}`
		),
	ask: (plugin: string, model: string, id: string, transition: string) =>
		post<ApprovalRequest>('request', { plugin, model, id, transition }),
	answer: (request: ApprovalRequest, decision: 'approve' | 'reject', reason?: string) =>
		act(request.id, 'answer', { decision, reason, version: request.version }),
	delegate: (id: string, to: string) => act(id, 'delegate', { to }),
	withdraw: (id: string, reason?: string) => act(id, 'withdraw', { reason }),
	recheck: (id: string) => act(id, 'recheck'),
	away: () => requestJson<{ away: Away | null }>(`${URL}/away`),
	setAway: (to: string, until: string) => post<{ away: Away | null }>('away', { to, until }),
	back: () => requestJson<unknown>(`${URL}/away`, { method: 'DELETE' })
};
