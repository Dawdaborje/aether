import { apiFetch, csrfReason } from '$lib/api/client';
import type { SignUpRules } from './signUp';

/** Client helpers for /api/auth */

export type AuthMethods = {
	primary_method: string;
	enabled_methods: string[];
	/** Who may create an account here; null when nobody may. */
	sign_up?: SignUpRules | null;
	org?: string | null;
};

export type AuthUser = {
	id: string;
	username?: string | null;
	email?: string | null;
	display_name?: string | null;
	/** Profile photo URL (`/api/auth/me/avatar`) when one is uploaded. */
	avatar_url?: string | null;
	/** Looks after the whole server: every organization, the desk and the global settings. */
	is_super_user: boolean;
};

export type MeResponse = {
	user: AuthUser;
	session: {
		provider?: string | null;
		org_database_id?: string | null;
	};
	/** Roles in the current organization (empty when none selected). */
	roles?: string[];
	/** Owner of the current organization. */
	is_owner?: boolean;
	/** May list/manage members in the current organization. */
	can_manage_users?: boolean;
	/** Owner or org_admin of the current organization: Settings and org config. */
	can_manage_org?: boolean;
	/** May create and edit roles and give them to members. */
	can_manage_roles?: boolean;
	/** Kernel permissions the person holds in the current organization. */
	permissions?: string[];
	/** Developer of the current organization. */
	is_org_developer?: boolean;
	/** A super user inside an organization they are not a member of. */
	visiting?: boolean;
};

export async function fetchAuthMethods(): Promise<AuthMethods> {
	const res = await apiFetch('/api/auth/methods');
	if (!res.ok) {
		return {
			primary_method: 'local',
			enabled_methods: ['local']
		};
	}
	return res.json();
}

/** The sign-in passed the password but still needs the second factor: its code, or setting one up first. */
export type MfaNeeded = { mfa: 'code' | 'enroll' };

export async function loginLocal(
	username: string,
	password: string
): Promise<MfaNeeded | MeResponse['user']> {
	let res: Response;
	try {
		res = await apiFetch('/api/auth/login', {
			method: 'POST',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify({ username, password })
		});
	} catch {
		throw new ServerUnavailableError();
	}
	const reason = await csrfReason(res);
	if (reason) throw new CsrfError(reason === 'origin' ? 'origin' : 'token');
	const body = await res.json().catch(() => ({}));
	if (!res.ok) {
		// A 5xx with no JSON error is the proxy/gateway, not the auth facet: the backend is down.
		if (res.status >= 500 && typeof body.error !== 'string') throw new ServerUnavailableError();
		throw new Error(body.error ?? 'Login failed');
	}
	return typeof body.mfa === 'string' ? { mfa: body.mfa } : body.user;
}

/**
 * The server refused the request as possibly forged. `origin`: the page is on an address the
 * server does not trust (`csrf_trusted_origins`). `token`: the security cookie is missing or
 * stale even after a retry, usually because the browser blocks cookies for this site.
 */
export class CsrfError extends Error {
	constructor(readonly reason: 'origin' | 'token') {
		super(`csrf: ${reason}`);
		this.name = 'CsrfError';
	}
}

/** The server could not answer (database down, timeout, network): not the same as "logged out". */
export class ServerUnavailableError extends Error {
	constructor(message = 'The server is unavailable') {
		super(message);
		this.name = 'ServerUnavailableError';
	}
}

function isMeResponse(value: unknown): value is MeResponse {
	if (!value || typeof value !== 'object') return false;
	const user = (value as MeResponse).user;
	return Boolean(user && typeof user === 'object' && typeof user.id === 'string');
}

/**
 * The signed-in user, or `null` when there is no valid session (401, or 403 for
 * a deactivated account). Throws {@link ServerUnavailableError} when the server
 * cannot answer, so an outage is never mistaken for being logged out.
 */
export async function fetchMe(): Promise<MeResponse | null> {
	let res: Response;
	try {
		res = await apiFetch('/api/auth/me');
	} catch {
		throw new ServerUnavailableError();
	}
	if (res.status === 401 || res.status === 403) return null;
	if (!res.ok) throw new ServerUnavailableError(`The server answered ${res.status}`);
	let body: unknown;
	try {
		body = await res.json();
	} catch {
		throw new ServerUnavailableError('The server returned a non-JSON identity response');
	}
	if (!isMeResponse(body)) {
		throw new ServerUnavailableError('The server returned an invalid identity response');
	}
	return body;
}

export async function logout(): Promise<void> {
	await apiFetch('/api/auth/logout', { method: 'POST' });
}

async function readError(res: Response, fallback: string): Promise<string> {
	const body = await res.json().catch(() => ({}));
	return typeof body.error === 'string' ? body.error : fallback;
}

export async function updateProfile(displayName: string): Promise<AuthUser> {
	const res = await apiFetch('/api/auth/me', {
		method: 'PATCH',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify({ display_name: displayName })
	});
	if (!res.ok) {
		throw new Error(await readError(res, `Profile could not be saved (${res.status}).`));
	}
	const body = (await res.json()) as { user: AuthUser };
	return body.user;
}

const MAX_AVATAR_BYTES = 2_000_000;

function avatarFilename(file: File): string {
	const named = file.name?.trim();
	if (named && /\.(png|jpe?g|jfif|webp|gif)$/i.test(named)) return named;
	const mime = (file.type || '').toLowerCase();
	const ext =
		mime === 'image/png'
			? 'png'
			: mime === 'image/webp'
				? 'webp'
				: mime === 'image/gif'
					? 'gif'
					: mime === 'image/jpeg' || mime === 'image/jpg'
						? 'jpg'
						: '';
	if (!ext) return named || 'avatar.jpg';
	return `avatar.${ext}`;
}

export async function uploadProfileAvatar(file: File): Promise<AuthUser> {
	if (file.size <= 0 || file.size > MAX_AVATAR_BYTES) {
		throw new Error('Photo must be between 1 byte and 2 MB.');
	}
	const data = await new Promise<string>((resolve, reject) => {
		const reader = new FileReader();
		reader.onload = () => resolve(String(reader.result ?? ''));
		reader.onerror = () => reject(new Error('Could not read the photo file.'));
		reader.readAsDataURL(file);
	});
	const res = await apiFetch('/api/auth/me/avatar', {
		method: 'POST',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify({ filename: avatarFilename(file), data })
	});
	if (!res.ok) {
		if (res.status === 413) {
			throw new Error('Photo is too large to upload (max 2 MB).');
		}
		throw new Error(await readError(res, `Photo could not be uploaded (${res.status}).`));
	}
	const body = (await res.json()) as { user: AuthUser };
	return body.user;
}

export async function clearProfileAvatar(): Promise<AuthUser> {
	const res = await apiFetch('/api/auth/me/avatar', { method: 'DELETE' });
	if (!res.ok) {
		throw new Error(await readError(res, `Photo could not be removed (${res.status}).`));
	}
	const body = (await res.json()) as { user: AuthUser };
	return body.user;
}

export async function consumeMagicLink(
	token: string,
	newPassword?: string
): Promise<MfaNeeded | { ok: boolean; purpose?: string; path?: string }> {
	const res = await apiFetch('/api/auth/magic-link/consume', {
		method: 'POST',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify({
			token,
			new_password: newPassword
		})
	});
	const body = await res.json().catch(() => ({}));
	if (!res.ok) {
		throw new Error(typeof body.error === 'string' ? body.error : 'Magic link failed');
	}
	return body;
}

export function oauthStartUrl(provider: string): string {
	const redirect = `${window.location.origin}/api/auth/oauth/${provider}/callback`;
	return `/api/auth/oauth/${provider}/start?redirect_uri=${encodeURIComponent(redirect)}`;
}
