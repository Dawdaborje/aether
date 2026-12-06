import { apiFetch, csrfReason } from '$lib/api/client';
import { CsrfError, ServerUnavailableError } from '$lib/auth/api';

/** Client helpers for /api/setup: the first-run page that creates the organization and its administrator. */

export type SetupStatus = {
	/** The installation has no organization yet. */
	needs_setup: boolean;
	/** An administrator exists already (an interrupted setup): only the organization is asked for. */
	admin_exists: boolean;
	/** Setup is executing now: show its progress, not the form. */
	running: boolean;
	/** Steps begun so far while `running`. */
	stage: number;
};

export type SetupInput = {
	org_name: string;
	username?: string;
	password?: string;
	email?: string;
	/** `feature_key`s of the bridges to switch on. */
	bridges?: string[];
	logo?: { filename: string; data: string };
	/** ISO 3166-1 alpha-2 country and ISO 4217 currency of the organization. */
	country: string;
	currency: string;
};

export type SetupBridge = {
	feature_key: string;
	label: string;
	description: string | null;
	category: string;
	enabled_globally: boolean;
};

/** The bridge catalog, or an empty list when it cannot be read (the step is then skipped). */
export async function fetchSetupBridges(): Promise<SetupBridge[]> {
	try {
		const res = await apiFetch('/api/setup/bridges');
		if (!res.ok) return [];
		return ((await res.json()) as { bridges: SetupBridge[] }).bridges;
	} catch {
		return [];
	}
}

export const LOGO_TYPES = [
	'image/png',
	'image/jpeg',
	'image/webp',
	'image/gif',
	'image/svg+xml',
	'image/x-icon'
];
export const LOGO_MAX_BYTES = 2_000_000;

/** Why a file cannot be the logo, or an empty string. Mirrors the server's own limits. */
export function logoProblem(file: File): string {
	if (!LOGO_TYPES.includes(file.type)) return 'Use a png, jpg, webp, gif, svg or ico file.';
	if (file.size > LOGO_MAX_BYTES) return 'The logo must be 2 MB or smaller.';
	return '';
}

export function readLogo(file: File): Promise<{ filename: string; data: string }> {
	return new Promise((resolve, reject) => {
		const reader = new FileReader();
		reader.onload = () => resolve({ filename: file.name, data: String(reader.result ?? '') });
		reader.onerror = () => reject(new Error('Could not read the logo file.'));
		reader.readAsDataURL(file);
	});
}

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
