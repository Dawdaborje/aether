import { queryClient } from '$lib/api/query';
import { fetchMe, logout, type AuthUser, type MeResponse } from './api';

type Principal =
	| { status: 'loading' }
	| { status: 'user'; me: MeResponse }
	/** Not logged in. On a public page the API still knows the browser as a visitor. */
	| { status: 'anonymous' };

const AUTH_CHANNEL = 'aether-auth';
const TAB = Math.random().toString(36);

/**
 * Tell other tabs/windows of this browser that the session cookie changed
 * (login or logout). They share one `aether_session` cookie, so stale in-memory
 * identity must be dropped. A full reload resets org/apps/notification stores too.
 * This tab hears it as well and reloads; with `othersOnly` it does not, for a page that moves on by itself.
 */
export function announceSessionChanged(othersOnly = false): void {
	if (typeof BroadcastChannel === 'undefined') return;
	try {
		const channel = new BroadcastChannel(AUTH_CHANNEL);
		channel.postMessage({ type: 'session-changed', skip: othersOnly ? TAB : undefined });
		channel.close();
	} catch {
		/* private mode / unsupported */
	}
}

function listenForSessionChanges(onChange: () => void): () => void {
	if (typeof BroadcastChannel === 'undefined') return () => {};
	try {
		const channel = new BroadcastChannel(AUTH_CHANNEL);
		channel.onmessage = (event: MessageEvent) => {
			if (event.data?.type === 'session-changed' && event.data.skip !== TAB) onChange();
		};
		return () => channel.close();
	} catch {
		return () => {};
	}
}

/**
 * Who is using the app. Public pages work without a login, so "no user" is a
 * normal state rather than an error; the API decides what an anonymous
 * browser may see.
 *
 * One browser profile has one session cookie for all tabs. Signing in as another
 * user in a second tab replaces that cookie; this tab keeps showing the old
 * user until it reloads auth — which an API outage retry used to trigger
 * surprisingly. Cross-tab announcements keep every tab honest immediately.
 */
class AuthSession {
	principal = $state<Principal>({ status: 'loading' });

	constructor() {
		if (typeof window !== 'undefined') {
			listenForSessionChanges(() => {
				// Cookie changed elsewhere: drop every in-memory store by reloading.
				window.location.reload();
			});
		}
	}

	get isUser(): boolean {
		return this.principal.status === 'user';
	}

	/** Super user: the whole server, every organization. Use it to hide or guard server-wide pages. */
	get isSuperUser(): boolean {
		return this.principal.status === 'user' && this.principal.me.user.is_super_user;
	}

	/**
	 * May use the developer pages of the current organization: a super user, or a member a super user made a
	 * developer of it.
	 */
	get isDeveloper(): boolean {
		return (
			this.isSuperUser ||
			(this.principal.status === 'user' && this.principal.me.is_org_developer === true)
		);
	}

	/** A super user working in an organization they are not a member of. */
	get isVisiting(): boolean {
		return this.principal.status === 'user' && this.principal.me.visiting === true;
	}

	/** May open the org Users page (owner, org_admin, user_manager). Being a super user or developer is not enough. */
	get canManageUsers(): boolean {
		return this.principal.status === 'user' && this.principal.me.can_manage_users === true;
	}

	/** May open the org Roles page and change roles (owner, a role with `roles.manage`). */
	get canManageRoles(): boolean {
		return this.principal.status === 'user' && this.principal.me.can_manage_roles === true;
	}

	/** May edit the organization's theme and interface (`ui.customize` or owner). */
	get canCustomize(): boolean {
		if (this.principal.status !== 'user') return false;
		return (this.principal.me.permissions ?? []).includes('ui.customize');
	}

	/** May open Settings for the current org (owner, org_admin). */
	get canManageOrg(): boolean {
		return this.principal.status === 'user' && this.principal.me.can_manage_org === true;
	}

	get isOwner(): boolean {
		return this.principal.status === 'user' && this.principal.me.is_owner === true;
	}

	get roles(): string[] {
		return this.principal.status === 'user' ? (this.principal.me.roles ?? []) : [];
	}

	get isLoading(): boolean {
		return this.principal.status === 'loading';
	}

	get me(): MeResponse | null {
		return this.principal.status === 'user' ? this.principal.me : null;
	}

	/** End the session on the server and forget it here. */
	async signOut(): Promise<void> {
		await logout();
		// Everything cached belonged to the old session.
		queryClient.clear();
		this.principal = { status: 'anonymous' };
		announceSessionChanged();
	}

	async load(): Promise<void> {
		// Never from cache: a stale `/me` would show the wrong user after another tab signed in.
		const me = await queryClient.fetchQuery({
			queryKey: ['auth', 'me'],
			queryFn: fetchMe,
			staleTime: 0,
			retry: false
		});
		this.principal = me ? { status: 'user', me } : { status: 'anonymous' };
	}

	/** Keep profile fields from a write when a follow-up `/me` is still the old session. */
	applyUser(user: AuthUser): void {
		if (this.principal.status !== 'user') return;
		this.principal = {
			status: 'user',
			me: {
				...this.principal.me,
				user: { ...this.principal.me.user, ...user }
			}
		};
	}
}

export const authSession = new AuthSession();
