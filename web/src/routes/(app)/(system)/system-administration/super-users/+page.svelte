<script lang="ts">
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { authSession } from '$lib/auth/session.svelte';
	import { confirmAction } from '$lib/components/dialogs/confirm.svelte';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { Badge } from '$lib/components/ui/badge';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { TableSkeleton } from '$lib/components/ui/skeleton';
	import * as Table from '$lib/components/ui/table';
	import { errorMessage, loadFailure } from '$lib/errors/report';
	import {
		addSuperUser,
		fetchSuperUsers,
		removeSuperUser,
		type SuperUser,
		type SuperUsers
	} from '$lib/org/superUsers';

	const KEY = ['platform', 'super-users'];
	const client = useQueryClient();
	const query = createQuery(() => ({ queryKey: KEY, queryFn: fetchSuperUsers }));
	const failed = $derived(
		query.error ? loadFailure(query.error, 'The super users could not be loaded.') : null
	);
	const onSuccess = (next: SuperUsers) => client.setQueryData(KEY, next);
	const add = createMutation(() => ({ mutationFn: addSuperUser, onSuccess }));
	const remove = createMutation(() => ({ mutationFn: removeSuperUser, onSuccess }));
	const working = $derived(add.isPending || remove.isPending);

	let login = $state('');
	let error = $state<string | null>(null);

	const nameOf = (user: SuperUser) =>
		user.display_name || user.username || user.email || user.user_id;

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		const who = login.trim();
		if (!who) return;
		error = null;
		const sure = await confirmAction({
			title: `Make ${who} a super user?`,
			description:
				'They will be able to enter every organization, see and change its data, and change the settings of the whole server.',
			confirmLabel: 'Make super user'
		});
		if (!sure) return;
		try {
			await add.mutateAsync(who);
			login = '';
		} catch (err) {
			error = errorMessage(err, 'The super user could not be added.');
		}
	}

	async function drop(user: SuperUser) {
		error = null;
		const self = user.user_id === authSession.me?.user.id;
		const sure = await confirmAction({
			title: self ? 'Stop being a super user?' : `Remove ${nameOf(user)} from the super users?`,
			description: self
				? 'You will leave this page, and only another super user can give it back.'
				: 'They keep their account and the organizations they are a member of.',
			confirmLabel: 'Remove',
			destructive: true
		});
		if (!sure) return;
		try {
			await remove.mutateAsync(user.user_id);
			if (self) await authSession.load();
		} catch (err) {
			error = errorMessage(err, 'The super user could not be removed.');
		}
	}

	function when(at: string): string {
		const date = new Date(at);
		return Number.isNaN(date.getTime()) ? at : date.toLocaleString();
	}
</script>

<ControlPanel crumbs={[{ label: 'Super users' }]} />

<div class="w-full max-w-4xl space-y-8 px-4 py-6 md:px-6">
	<header class="space-y-1">
		<h1 class="text-2xl font-normal tracking-tight md:text-3xl">Super users</h1>
		<p class="max-w-2xl text-sm text-muted-foreground">
			A super user looks after the whole server: every organization, its data and the global settings.
			Keep this to the few people you trust fully. A programmer who works on one organization is made a
			developer on their page in that organization instead.
		</p>
	</header>

	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}

	{#if failed && !query.data}
		<LoadFailed message={failed} onRetry={() => void query.refetch()} retrying={query.isFetching} />
	{:else if !query.data}
		<TableSkeleton rows={3} columns={3} label="Loading super users…" />
	{:else}
		{@const last = query.data.super_users.filter((user) => user.is_active).length < 2}
		<form class="max-w-xl space-y-2" onsubmit={submit}>
			<Label for="super-user-login">Add a super user</Label>
			<div class="flex gap-2">
				<Input
					id="super-user-login"
					bind:value={login}
					placeholder="Username or email"
					autocomplete="off"
					autocapitalize="none"
					required
					aria-describedby="super-user-help"
				/>
				<Button type="submit" disabled={working || !login.trim()}>Add</Button>
			</div>
			<p id="super-user-help" class="text-xs text-muted-foreground">
				They need an account already. You will be asked for your second factor.
			</p>
		</form>

		<div class="overflow-x-auto bg-card">
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Name</Table.Head>
						<Table.Head>Sign-in</Table.Head>
						<Table.Head><span class="sr-only">Actions</span></Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each query.data.super_users as user (user.user_id)}
						<Table.Row>
							<Table.Cell>
								<span class="font-medium">{nameOf(user)}</span>
								{#if user.user_id === authSession.me?.user.id}
									<Badge variant="outline">You</Badge>
								{/if}
								{#if !user.is_active}
									<Badge variant="secondary">Inactive</Badge>
								{/if}
							</Table.Cell>
							<Table.Cell class="text-muted-foreground">
								{[user.username, user.email].filter(Boolean).join(', ')}
							</Table.Cell>
							<Table.Cell class="text-right">
								{#if user.is_active && last}
									<span class="text-xs text-muted-foreground">The last one cannot be removed</span>
								{:else}
									<Button
										size="sm"
										variant="outline"
										disabled={working}
										aria-label="Remove {nameOf(user)}"
										onclick={() => void drop(user)}>Remove</Button
									>
								{/if}
							</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		</div>

		{#if query.data.history.length}
			<section class="space-y-3" aria-labelledby="super-user-history">
				<h2 id="super-user-history" class="text-sm font-semibold">Changes</h2>
				<ul class="divide-y divide-border text-sm">
					{#each query.data.history as change, i (i)}
						<li class="flex flex-wrap justify-between gap-x-4 gap-y-1 py-2">
							<span>
								{change.login}
								{change.granted ? 'added' : 'removed'} by {change.by_login ?? 'the command line'}
							</span>
							<time class="text-muted-foreground" datetime={change.at}>{when(change.at)}</time>
						</li>
					{/each}
				</ul>
			</section>
		{/if}
	{/if}
</div>
