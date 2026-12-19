import { apiFetch } from '$lib/api/client';
import { errorMessage, post } from './mfa';
import type { Answers, StartFlow } from './startSteps';

/** What someone can add to their account. `business` is only offered where a server holds many organizations. */
export type Choice = 'join' | 'business';

/** What a visitor is told about sign-up; absent when it is off. */
export type SignUpRules = {
	mode: 'invited' | 'approval' | 'open';
	choices: Choice[];
	confirm_email: boolean;
};

/** A card on the start screen. `to` says what it does; `icon` is SVG markup. */
export type StartCard = {
	id: string;
	label: string;
	words: string;
	icon: string;
	to: 'join' | 'organization';
};

export type StartType = {
	id: string;
	label: string;
	words?: string;
	icon?: string;
	apps?: string[];
};

/** The same as an administrator writes it (the setting `auth.sign_up.ways`). */
export type StartWay = StartCard & {
	title?: string;
	name_label?: string;
	types_label?: string;
	types?: StartType[];
	apps?: string[];
	ask_apps?: boolean;
};

export type Invitation = {
	id: string;
	org_db: string;
	organization: string;
	email?: string | null;
	role?: string | null;
	role_label?: string | null;
	invited_by?: string | null;
	expires_at: string;
};

/** The stored `auth.sign_up.*` settings by their short name. */
export type SignUpSettings = {
	mode: 'off' | SignUpRules['mode'];
	join: boolean;
	business: boolean;
	max_businesses: number;
	confirm_email: boolean;
	limit: boolean;
	ways: StartWay[];
};

export type SignUpRequest = {
	id: string;
	name: string;
	email: string;
	confirmed: boolean;
	asked_at: string;
};

export type SignUpAdmin = {
	settings: SignUpSettings;
	requests: SignUpRequest[];
	email_works: boolean;
	many_organizations: boolean;
	/** The plugins a new organization can begin with; `offered` ones say so themselves. */
	apps: { id: string; label: string; offered: boolean }[];
};

async function answer<T>(call: Promise<{ ok: boolean; body: unknown }>, fallback: string): Promise<T> {
	const { ok, body } = await call;
	if (!ok) throw new Error(errorMessage(body, fallback));
	return body as T;
}

async function read(path: string, init?: RequestInit) {
	const res = await apiFetch(path, init);
	return { ok: res.ok, body: await res.json().catch(() => ({})) };
}

export const startSignUp = (input: {
	name: string;
	email: string;
	password: string;
	invitation?: string;
}) =>
	answer<{ next: 'code' | 'waiting' | 'sign_in'; token?: string }>(
		post('/api/auth/sign-up', input),
		'Your account could not be created. Try again.'
	);

/** `mfa` instead of `next`: the organization asks for a second factor first, as after a sign-in. */
export const confirmSignUp = (token: string, code: string) =>
	answer<{ next?: 'done' | 'waiting'; mfa?: 'code' | 'enroll' }>(
		post('/api/auth/sign-up/confirm', { token, code }),
		'The code could not be checked. Try again.'
	);

export const fetchStart = () =>
	answer<{ ways: StartCard[]; invitations: Invitation[] }>(
		read('/api/auth/start'),
		'This page could not be loaded.'
	);

export const joinWith = (by: { code: string } | { invitation: string }) =>
	answer<{ organization: string }>(
		post('/api/auth/start/join', by),
		'The invitation could not be used. Try again.'
	);

const wayPath = (way: string) => `/api/auth/start/ways/${encodeURIComponent(way)}`;

/** The steps of one card, for those that make an organization. */
export const fetchSteps = (way: string) =>
	answer<StartFlow>(read(wayPath(way)), 'This page could not be loaded.');

export const startOrganization = (way: string, answers: Answers) =>
	answer<{ organization: string; apps_failed: boolean }>(
		post(wayPath(way), { answers }),
		'It could not be created. Try again.'
	);

export const fetchSignUpAdmin = () =>
	answer<SignUpAdmin>(
		read('/api/auth/sign-up/requests'),
		'The sign-up settings could not be loaded.'
	);

export const decideRequest = (id: string, accept: boolean) =>
	answer<{ ok: boolean }>(
		post(`/api/auth/sign-up/requests/${encodeURIComponent(id)}`, { accept }),
		'Your answer could not be saved.'
	);

const invitationsPath = (org: string) => `/api/auth/invitations/${encodeURIComponent(org)}`;

export const fetchInvitations = (org: string) =>
	answer<{ enabled: boolean; invitations: Invitation[] }>(
		read(invitationsPath(org)),
		'The invitations could not be loaded.'
	);

export const createInvitation = (org: string, input: { email?: string; role?: string }) =>
	answer<{ code: string; url: string; email_sent: boolean; email_error?: string | null }>(
		post(invitationsPath(org), input),
		'The invitation could not be made.'
	);

export const revokeInvitation = (org: string, id: string) =>
	answer<{ ok: boolean }>(
		read(`${invitationsPath(org)}/${encodeURIComponent(id)}`, { method: 'DELETE' }),
		'The invitation could not be withdrawn.'
	);

export const deleteAccount = (password: string) =>
	answer<{ ok: boolean }>(
		post('/api/auth/me/delete', { password }),
		'Your account could not be deleted.'
	);

/** The code in `#invite=CODE`: after the `#`, so it never reaches a server log. */
export function inviteCode(hash: string): string {
	return new URLSearchParams(hash.replace(/^#/, '')).get('invite')?.trim().slice(0, 40) ?? '';
}
