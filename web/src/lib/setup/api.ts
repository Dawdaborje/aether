import { apiFetch, csrfReason } from '$lib/api/client';
import { CsrfError, ServerUnavailableError } from '$lib/auth/api';

/** Client helpers for /api/setup: the first-run page that creates the organization and its administrator. */

export type SetupStatus = {
	/** The installation has no organization yet. */
	needs_setup: boolean;
	/** An administrator exists already (an interrupted setup): only the organization is asked for. */
	admin_exists: boolean;
};

export type SetupInput = {
	org_name: string;
	username?: string;
	password?: string;
	email?: string;
};

/** What setup still needs, or `null` when the server cannot say (an outage or an older server). */
export async function fetchSetupStatus(): Promise<SetupStatus | null> {
	try {
		const res = await apiFetch('/api/setup/status');
		if (!res.ok) return null;
		return (await res.json()) as SetupStatus;
	} catch {
		return null;
	}
}

export async function runSetup(input: SetupInput): Promise<void> {
	let res: Response;
	try {
		res = await apiFetch('/api/setup', {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(input)
		});
	} catch {
		throw new ServerUnavailableError();
	}
	const reason = await csrfReason(res);
	if (reason) throw new CsrfError(reason === 'origin' ? 'origin' : 'token');
	if (res.ok) return;
	const body = await res.json().catch(() => ({}));
	throw new Error(typeof body.error === 'string' ? body.error : 'Setup failed');
}

/** 0 (empty) to 4 (strong): length and variety, enough to nudge, not to enforce. */
export function passwordStrength(password: string): number {
	if (!password) return 0;
	let score = 0;
	if (password.length >= 8) score++;
	if (password.length >= 12) score++;
	if (/[a-z]/.test(password) && /[A-Z]/.test(password)) score++;
	if (/\d/.test(password) && /[^A-Za-z0-9]/.test(password)) score++;
	return Math.max(1, score);
}
