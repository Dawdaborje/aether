import { apiFetch } from '$lib/api/client';

export type MfaStatus = {
	enrolled: boolean;
	setup_started: boolean;
	recovery_codes_left: number;
	policy: string;
	/** What the app's login needs now: `nothing`, `code` (their factor) or `enroll` (set one up first). */
	needs: 'nothing' | 'code' | 'enroll';
	/** An authenticator app is set up (`enrolled` is also true with only a passkey). */
	app?: boolean;
	/** Browsers this person is not asked for a code on. */
	trusted_devices?: number;
};

/** The message of an error answer: the API's `{ error: "…" }` or the app API's `{ error: { message } }`. */
export function errorMessage(body: unknown, fallback: string): string {
	const error = (body as { error?: unknown } | null)?.error;
	if (typeof error === 'string') return error;
	const message = (error as { message?: unknown } | null)?.message;
	return typeof message === 'string' ? message : fallback;
}

/** What to do next after a refusal for want of a second factor: `code`, `enroll`, `wait`, or nothing. */
export function mfaNext(body: unknown): string | null {
	const next = ((body as { error?: { mfa?: unknown } } | null)?.error ?? {}).mfa;
	return typeof next === 'string' ? next : null;
}

export async function mfaStatus(): Promise<MfaStatus | null> {
	const response = await apiFetch('/api/auth/mfa/status');
	return response.ok ? ((await response.json()) as MfaStatus) : null;
}

/** POST JSON to the API; the parsed answer, whatever the status. */
export async function post(
	path: string,
	body: unknown
): Promise<{ ok: boolean; status: number; body: any }> {
	const response = await apiFetch(path, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify(body)
	});
	return { ok: response.ok, status: response.status, body: await response.json().catch(() => ({})) };
}
