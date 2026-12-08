import { apiFetch } from '$lib/api/client';
import { post } from '$lib/auth/mfa';

/** The sign-in challenge between the password (or magic link, or provider) and the session. */
export type ChallengeState = { need: 'code' | 'enroll'; provider: string; seconds_left: number };

/** What the challenge still needs, or null when there is none (expired, used, or never started). */
export async function challengeState(): Promise<ChallengeState | null> {
	const response = await apiFetch('/api/auth/mfa/challenge');
	return response.ok ? ((await response.json()) as ChallengeState) : null;
}

/** A code from the authenticator app, or a recovery code. */
export const verifyChallenge = (code: string) => post('/api/auth/mfa/challenge/verify', { code });

/** Start setting up the factor the organization requires. */
export const enrollChallenge = (account?: string) =>
	post('/api/auth/mfa/challenge/enroll', { account });

/** Finish the setup with the app's first code; signs in and returns the recovery codes. */
export const confirmChallenge = (code: string) => post('/api/auth/mfa/challenge/confirm', { code });
