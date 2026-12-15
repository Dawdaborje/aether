import { apiFetch } from '$lib/api/client';
import { errorMessage, post } from '$lib/auth/mfa';

/** The sign-in challenge between the password (or magic link, or provider) and the session. */
export type ChallengeState = {
	need: 'code' | 'enroll';
	provider: string;
	seconds_left: number;
	/** Which second factors the person has, when `need` is `code`. */
	passkey?: boolean;
	app?: boolean;
	/** How long this browser may be trusted; 0 when the organization does not allow it. */
	remember_days?: number;
	/** Days left to set a factor up; absent when it cannot be postponed. */
	grace_days_left?: number;
};

/** What the challenge still needs, or null when there is none (expired, used, or never started). */
export async function challengeState(): Promise<ChallengeState | null> {
	const response = await apiFetch('/api/auth/mfa/challenge');
	return response.ok ? ((await response.json()) as ChallengeState) : null;
}

/** What a refused step means for the page. */
export type Refusal =
	| { kind: 'codes'; codes: string[] }
	| { kind: 'sign-in'; expired: '1' | 'attempts' }
	| { kind: 'message'; text: string };

export function refusal(status: number, body: Awaited<ReturnType<typeof post>>['body']): Refusal {
	if (status === 401) {
		// The factor was set up but the challenge was lost: its recovery codes are shown nowhere else.
		if (Array.isArray(body?.recovery_codes)) return { kind: 'codes', codes: body.recovery_codes };
		return { kind: 'sign-in', expired: body?.reason === 'attempts' ? 'attempts' : '1' };
	}
	const left = body?.attempts_left;
	const tries = typeof left === 'number' ? ` (${left} ${left === 1 ? 'try' : 'tries'} left)` : '';
	return { kind: 'message', text: errorMessage(body, 'That did not work.') + tries };
}

/** A code from the authenticator app, or a recovery code. */
export const verifyChallenge = (code: string, remember = false) =>
	post('/api/auth/mfa/challenge/verify', remember ? { code, remember } : { code });

/** Sign in without setting a factor up yet, while the organization's days for it last. */
export const skipChallenge = () => post('/api/auth/mfa/challenge/skip', {});

/** Start setting up the factor the organization requires. */
export const enrollChallenge = (account?: string) =>
	post('/api/auth/mfa/challenge/enroll', { account });

/** Finish the setup with the app's first code; signs in and returns the recovery codes. */
export const confirmChallenge = (code: string) => post('/api/auth/mfa/challenge/confirm', { code });
