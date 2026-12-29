<script lang="ts">
	import { reportError } from '$lib/errors/report';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import type { Pathname } from '$app/types';
	import { page } from '$app/state';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import MemberDetail from '$lib/components/org/MemberDetail.svelte';
	import { authSession } from '$lib/auth/session.svelte';
	import { fetchPlatformUsers } from '$lib/org/api';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { browser } from '$app/environment';
	import { createQuery } from '@tanstack/svelte-query';

	let { params }: { params: { userId: string } } = $props();

	const userId = $derived(decodeURIComponent(params.userId));
	const orgFromQuery = $derived(page.url.searchParams.get('org')?.trim() || '');

	// Only a super user on a server with many organizations chooses one by the link.
	const preferred = $derived(orgStore.administered ?? orgFromQuery);
	const allowed = $derived(authSession.isSuperUser || authSession.canManageUsers);
	const listHref = $derived<Pathname>(
		authSession.isSuperUser
			? '/system-administration/users'
			: (`/system-administration/organizations/${preferred}/members` as Pathname)
	);
	const usersQuery = createQuery(() => ({
		queryKey: ['platform', 'users'],
		queryFn: fetchPlatformUsers,
		enabled: browser && !preferred && authSession.isSuperUser
	}));
	const found = $derived(usersQuery.data?.find((row) => row.user_id === userId));
	const orgDb = $derived<string | null>(preferred || (found?.organizations[0] ?? null));
	const resolveFailed = $derived<string | null>(
		preferred
			? null
			: usersQuery.error
				? 'Could not resolve the user’s organization.'
				: usersQuery.data && !orgDb
					? 'This account is not in any organization.'
					: null
	);
	$effect(() => {
		if (!preferred && usersQuery.error)
			reportError(usersQuery.error, 'Could not resolve the user’s organization.');
	});

	$effect(() => {
		if (authSession.isLoading) return;
		if (!allowed) {
			void goto(resolve('/apps'), { replaceState: true });
		}
	});

	let name = $state('');
	const crumbLabel = $derived(name || 'User');
</script>

{#if allowed}
	<div class="flex h-full min-h-0 w-full flex-col">
		<ControlPanel
			crumbs={[{ label: 'Users', href: listHref }, { label: crumbLabel }]}
		/>

		{#if resolveFailed}
			<p class="px-4 py-4 text-sm text-destructive md:px-6" role="alert">{resolveFailed}</p>
		{:else if !orgDb}
			<p class="px-4 py-4 text-sm text-muted-foreground md:px-6">Opening user…</p>
		{:else}
			<MemberDetail bind:name db={orgDb} {userId} {listHref} />
		{/if}
	</div>
{:else}
	<p class="px-4 py-4 text-sm text-muted-foreground md:px-6">You do not manage users in this organization.</p>
{/if}
