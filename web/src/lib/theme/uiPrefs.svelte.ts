import { apiFetch } from '$lib/api/client';
import { queryClient } from '$lib/api/query';
import { authSession } from '$lib/auth/session.svelte';

/**
 * Small per-person interface choices a layout or a list can offer: a folded sidebar, pinned
 * pages, open workspace tabs, a list's columns. They are kept on the server for the person in
 * the current organization (`/api/ui/me/prefs`), so they follow the person to another device,
 * with a copy in this browser so the first paint does not wait. Keys in `DEVICE_ONLY` (sizes
 * that depend on the screen) stay in this browser only.
 */
const DEVICE_ONLY = ['pane.width'];
const SAVE_DELAY_MS = 400;

function isDeviceOnly(name: string): boolean {
	return DEVICE_ONLY.some((key) => name === key || name.startsWith(`${key}.`));
}

class UiPrefs {
	// Plain (not `$state`): `get` runs inside `$derived`, where writing state is forbidden.
	// `version` is the reactive signal; it changes only in `set` and when the server answers,
	// never while reading.
	private store: Record<string, unknown> = {};
	private version = $state(0);
	private loadedFor: string | null = null;
	private pending = new Map<string, unknown>();
	private timer: ReturnType<typeof setTimeout> | undefined;

	private person(): string {
		return authSession.me?.user.id ?? 'anonymous';
	}

	private org(): string {
		return authSession.me?.session?.org_database_id ?? '';
	}

	/** This browser's copy, per person and organization. */
	private key(): string {
		return `aether-ui:${this.person()}:${this.org()}`;
	}

	/** Read this person's values the first time (and again if the person or organization changed). */
	private ensure() {
		const key = this.key();
		if (this.loadedFor === key) return;
		this.loadedFor = key;
		try {
			// The copy kept before choices were per organization is the starting point once.
			const saved =
				localStorage.getItem(key) ?? localStorage.getItem(`aether-ui:${this.person()}`) ?? '{}';
			this.store = JSON.parse(saved) as Record<string, unknown>;
		} catch {
			this.store = {};
		}
		if (authSession.me && this.org()) void this.pull(key);
	}

	/** The server's values win over this browser's, except the device-only ones. */
	private async pull(key: string) {
		try {
			const body = await queryClient.fetchQuery({
				queryKey: ['me', 'prefs', key],
				queryFn: async () => {
					const res = await apiFetch('/api/ui/me/prefs');
					if (!res.ok) throw new Error(`prefs ${res.status}`);
					return (await res.json()) as { prefs?: Record<string, unknown> };
				},
				staleTime: 0,
				retry: false
			});
			if (this.loadedFor !== key) return;
			const local = Object.fromEntries(
				Object.entries(this.store).filter(([name]) => isDeviceOnly(name))
			);
			this.store = { ...body.prefs, ...local, ...Object.fromEntries(this.pending) };
			this.version++;
			this.keepLocal();
		} catch {
			// Offline or signed out: this browser's copy stays in use.
		}
	}

	private keepLocal() {
		try {
			localStorage.setItem(this.key(), JSON.stringify(this.store));
		} catch {
			// Storage full or blocked: the choice lasts until the page is reloaded.
		}
	}

	private push() {
		const changes = [...this.pending];
		this.pending.clear();
		for (const [name, value] of changes) {
			void apiFetch(`/api/ui/me/prefs/${encodeURIComponent(name)}`, {
				method: 'PUT',
				headers: { 'Content-Type': 'application/json' },
				body: JSON.stringify({ value: value ?? null })
			}).catch(() => {
				// Kept in this browser; the next change sends it again.
			});
		}
	}

	get<T>(name: string, fallback: T): T {
		if (typeof localStorage === 'undefined') return fallback;
		void this.version;
		this.ensure();
		return name in this.store ? (this.store[name] as T) : fallback;
	}

	/** Set a choice; `null` or `undefined` removes it. */
	set(name: string, value: unknown) {
		if (typeof localStorage === 'undefined') return;
		this.ensure();
		const next = { ...this.store };
		if (value === null || value === undefined) delete next[name];
		else next[name] = value;
		this.store = next;
		this.version++;
		this.keepLocal();
		if (isDeviceOnly(name) || !authSession.me || !this.org()) return;
		this.pending.set(name, value ?? null);
		clearTimeout(this.timer);
		this.timer = setTimeout(() => this.push(), SAVE_DELAY_MS);
	}
}

export const uiPrefs = new UiPrefs();
