const CSRF_COOKIE = 'aether_csrf';
const CSRF_HEADER = 'X-CSRF-Token';
const UNSAFE = new Set(['POST', 'PUT', 'PATCH', 'DELETE']);

function cookieValue(name: string): string | undefined {
	if (typeof document === 'undefined') return undefined;
	const prefix = `${name}=`;
	for (const part of document.cookie.split(';')) {
		const trimmed = part.trim();
		if (trimmed.startsWith(prefix)) {
			return decodeURIComponent(trimmed.slice(prefix.length));
		}
	}
	return undefined;
}

function isUnsafe(method: string | undefined): boolean {
	return UNSAFE.has((method ?? 'GET').toUpperCase());
}

async function ensureCsrfCookie(fetchFn: typeof fetch): Promise<string | undefined> {
	const existing = cookieValue(CSRF_COOKIE);
	if (existing) return existing;
	await fetchFn('/api/auth/methods', { credentials: 'include' });
	return cookieValue(CSRF_COOKIE);
}

/**
 * `fetch` for Aether's API: always sends the session cookie.
 *
 * Unsafe methods also send `X-CSRF-Token` matching the readable `aether_csrf`
 * cookie (double-submit). A missing cookie is bootstrapped once via
 * `GET /api/auth/methods`.
 *
 * Pass SvelteKit's own `fetch` from a `load` function as `fetchFn`.
 */
export async function apiFetch(
	input: string,
	init: RequestInit = {},
	fetchFn: typeof fetch = fetch
): Promise<Response> {
	const headers = new Headers(init.headers);
	const csrf = isUnsafe(init.method) && !headers.has(CSRF_HEADER);
	if (csrf) {
		const token = await ensureCsrfCookie(fetchFn);
		if (token) headers.set(CSRF_HEADER, token);
	}

	// Auth and org answers must never be served from the HTTP cache: a stale
	// `/api/auth/me` would show the wrong user after another tab signed in.
	const send = () =>
		fetchFn(input, { ...init, credentials: 'include', cache: 'no-store', headers });
	const response = await send();
	// An installation that is not set up refuses everything else: go to the setup page.
	if (
		response.status === 503 &&
		response.headers.get('x-aether-setup') &&
		typeof location !== 'undefined' &&
		!location.pathname.startsWith('/web/setup')
	) {
		location.assign('/web/setup');
	}
	if (response.status === 403 && typeof location !== 'undefined') {
		void signInAgainIfAsked(response);
		const need = await stepUpNeeded(response);
		if (need) {
			const { requestStepUp } = await import('$lib/auth/stepUp.svelte');
			if (!(await requestStepUp(need))) return plainRefusal(response);
			// Once only: a second refusal is the caller's to show.
			const again = await send();
			return (await stepUpNeeded(again)) ? plainRefusal(again) : again;
		}
	}
	if (!csrf || (await csrfReason(response)) !== 'token') return response;

	// A stale or missing token (the page sat open past the cookie's lifetime, or cookies were
	// cleared): the rejection set a fresh cookie, or one more GET does. Retry once with it.
	const fresh = await ensureCsrfCookie(fetchFn);
	if (!fresh || fresh === headers.get(CSRF_HEADER)) return response;
	headers.set(CSRF_HEADER, fresh);
	return send();
}

/** `403 { error: { mfa } }`: the action asks for a second factor given just now. */
async function stepUpNeeded(response: Response) {
	if (response.status !== 403) return null;
	const body = await response
		.clone()
		.json()
		.catch(() => null);
	const need = body?.error?.mfa;
	return need === 'step_up' || need === 'enroll' ? need : null;
}

/** The refusal as every other error reads (`error` is text), for the caller to show. */
async function plainRefusal(response: Response): Promise<Response> {
	const { error } = await response.json();
	return Response.json({ error: error.message, mfa: error.mfa }, { status: 403 });
}

let signingInAgain = false;

/**
 * The organization now asks this session for a second factor it never gave (`403 { mfa: "sign_in_again" }`):
 * sign out and go to the login page, coming back here afterwards.
 */
async function signInAgainIfAsked(response: Response): Promise<void> {
	const body = await response
		.clone()
		.json()
		.catch(() => null);
	if (body?.mfa !== 'sign_in_again' || signingInAgain) return;
	signingInAgain = true;
	// Imported here: the session store itself calls the API through this module.
	const [{ authSession }, { gotoLogin }, { base }] = await Promise.all([
		import('$lib/auth/session.svelte'),
		import('$lib/auth/landing'),
		import('$app/paths')
	]);
	try {
		await authSession.signOut().catch(() => {});
		const path = location.pathname;
		const page = path.startsWith(base) ? path.slice(base.length) || '/' : path;
		await gotoLogin(page + location.search);
	} finally {
		signingInAgain = false;
	}
}

/** Why the server refused a call as a forged request (`origin` | `token`), or null. */
export async function csrfReason(response: Response): Promise<string | null> {
	if (response.status !== 403) return null;
	const body = await response
		.clone()
		.json()
		.catch(() => null);
	if (body?.error !== 'csrf') return null;
	return typeof body.reason === 'string' ? body.reason : 'token';
}

/** Exposed for unit tests. */
export const __csrfTest = { cookieValue, isUnsafe, CSRF_COOKIE, CSRF_HEADER };
