import { apiFetch } from '$lib/api/client';

export interface SuperUser {
	user_id: string;
	username?: string | null;
	email?: string | null;
	display_name?: string | null;
	is_active: boolean;
}

export interface SuperUserChange {
	at: string;
	login: string;
	granted: boolean;
	/** Null when it was done on the command line. */
	by_login?: string | null;
}

export interface SuperUsers {
	super_users: SuperUser[];
	history: SuperUserChange[];
}

const PATH = '/api/ui/super-users';

async function answer(res: Response, fallback: string): Promise<SuperUsers> {
	if (res.ok) return (await res.json()) as SuperUsers;
	const body = (await res.json().catch(() => null)) as { error?: string } | null;
	throw new Error(body?.error ?? `${fallback} (${res.status}).`);
}

export async function fetchSuperUsers(): Promise<SuperUsers> {
	return answer(await apiFetch(PATH), 'The super users could not be loaded');
}

/** `login` is a username or an email. The server asks for a fresh second factor first. */
export async function addSuperUser(login: string): Promise<SuperUsers> {
	const res = await apiFetch(PATH, {
		method: 'POST',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify({ login })
	});
	return answer(res, 'The super user could not be added');
}

export async function removeSuperUser(userId: string): Promise<SuperUsers> {
	const res = await apiFetch(`${PATH}/${encodeURIComponent(userId)}`, { method: 'DELETE' });
	return answer(res, 'The super user could not be removed');
}
