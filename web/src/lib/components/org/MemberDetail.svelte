<script lang="ts">
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { DetailSkeleton } from '$lib/components/ui/skeleton';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { loadFailure, reportError } from '$lib/errors/report';
	import { browser } from '$app/environment';
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import type { Pathname } from '$app/types';
	import { Badge } from '$lib/components/ui/badge';
	import { Button } from '$lib/components/ui/button';
	import ConfirmDialog from '$lib/components/dialogs/ConfirmDialog.svelte';
	import TransferOwnershipDialog from './TransferOwnershipDialog.svelte';
	import { Input } from '$lib/components/ui/input';
	import * as Tabs from '$lib/components/ui/tabs/index.js';
	import { authSession } from '$lib/auth/session.svelte';
	import {
		fetchOrganization,
		fetchOrganizationMembers,
		fetchOrganizationRoles,
		fetchPlatformUsers,
		grantMemberRole,
		removeOrganizationMember,
		revokeMemberRole,
		sendMemberPasswordReset,
		setMemberActive,
		setMemberDeveloper,
		setMemberPassword,
		type OrganizationProfile,
		type OrgMember,
		type OrgRole,
		type PlatformUser
	} from '$lib/org/api';
	import MemberRoles from './MemberRoles.svelte';
	import MemberScopedRoles from './MemberScopedRoles.svelte';
	import { companyStore } from '$lib/company/companyStore.svelte';
	import PluginTab from './PluginTab.svelte';
	import { fetchPluginTabs } from './pluginTabs';
	import MemberRolesCell from './MemberRolesCell.svelte';

	let {
		db,
		userId,
		listHref,
		name = $bindable('')
	}: {
		db: string;
		userId: string;
		/** Where to return after remove, or when the member is missing. */
		listHref: Pathname;
		/** The person's name once loaded, for the page's breadcrumb. */
		name?: string;
	} = $props();

	const client = useQueryClient();
	const membersQuery = createQuery(() => ({
		queryKey: ['org', db, 'members'],
		queryFn: () => fetchOrganizationMembers(db)
	}));
	const rolesQuery = createQuery(() => ({
		queryKey: ['org', db, 'roles'],
		queryFn: () => fetchOrganizationRoles(db)
	}));
	const organizationQuery = createQuery(() => ({
		queryKey: ['org', db, 'profile'],
		queryFn: () => fetchOrganization(db).catch(() => null)
	}));
	const platformQuery = createQuery(() => ({
		queryKey: ['platform', 'users'],
		queryFn: () => fetchPlatformUsers().catch(() => [] as PlatformUser[]),
		enabled: browser && authSession.isSuperUser
	}));
	/** Tabs plugins add to this page. They call the plugins of the organization being worked in, so only for it. */
	const pluginTabs = createQuery(() => ({
		queryKey: ['org', db, 'member', userId, 'plugin-tabs'],
		queryFn: () => fetchPluginTabs(`/users/${encodeURIComponent(userId)}`),
		enabled: db === orgStore.current
	}));
	/** Writable: an action shows its result at once; the refetch that follows replaces it. */
	let member = $derived<OrgMember | null>(
		membersQuery.data?.find((row) => row.user_id === userId) ?? null
	);
	const platform = $derived<PlatformUser | null>(
		platformQuery.data?.find((row) => row.user_id === userId) ?? null
	);
	const organization = $derived<OrganizationProfile | null>(organizationQuery.data ?? null);
	const roles = $derived<OrgRole[]>(rolesQuery.data ?? []);
	const loading = $derived(membersQuery.isPending || rolesQuery.isPending);
	const failed = $derived(
		membersQuery.error || rolesQuery.error
			? loadFailure(membersQuery.error ?? rolesQuery.error, 'User could not be loaded.')
			: membersQuery.data && !member
				? 'That person is not a member of this organization.'
				: null
	);
	/** Every action runs through one mutation; whatever it changed is fetched again. */
	const act = createMutation(() => ({
		mutationFn: (action: () => Promise<void>) => action(),
		onSettled: () => client.invalidateQueries({ queryKey: ['org', db] })
	}));
	let tab = $state('overview');
	let rolesTab = $state('organization');
	let newPassword = $state('');
	let working = $state(false);
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let resetUrl = $state<string | null>(null);

	const canManageAdmin = $derived(
		authSession.isOwner || (authSession.roles?.includes('org_admin') ?? false)
	);
	const canKickOrPassword = $derived(authSession.isOwner);
	let transferring = $state(false);
	const title = $derived(
		member?.display_name ||
			platform?.display_name ||
			member?.username ||
			platform?.username ||
			member?.email ||
			platform?.email ||
			member?.user_id ||
			'User'
	);

	$effect(() => {
		name = member ? title : '';
	});

	async function reload() {
		error = null;
		await client.invalidateQueries({ queryKey: ['org', db] });
	}

	/** An action waiting for the person to confirm it in the dialog. */
	type Pending = {
		title: string;
		description: string;
		confirmLabel: string;
		destructive?: boolean;
		action: () => Promise<void>;
	};
	let pending = $state<Pending | null>(null);
	let pendingOpen = $state(false);

	function ask(next: Pending) {
		pending = next;
		pendingOpen = true;
	}

	function confirmPending() {
		const next = pending;
		pendingOpen = false;
		if (next) void run(next.action);
	}

	async function run(action: () => Promise<void>) {
		if (!member) return;
		working = true;
		error = null;
		notice = null;
		try {
			await act.mutateAsync(action);
		} catch (err) {
			error = reportError(err, 'The action failed.');
		} finally {
			working = false;
		}
	}

	async function grantRoles(names: string[]) {
		if (!member || names.length === 0) return;
		await run(async () => {
			for (const name of names) {
				await grantMemberRole(db, member!.user_id, name);
			}
			member = {
				...member!,
				roles: [...new Set([...(member!.roles ?? []), ...names])].sort()
			};
			notice =
				names.length === 1
					? `Granted ${roles.find((r) => r.name === names[0])?.label ?? names[0]}.`
					: `Granted ${names.length} roles.`;
		});
	}
</script>

{#if loading && !member}
	<DetailSkeleton fields={4} label="Loading user…" />
{:else if failed && !member}
	<LoadFailed message={failed} onRetry={reload}>
		<Button size="sm" variant="outline" href={resolve(listHref)}>Back to users</Button>
	</LoadFailed>
{:else if member}
	<div class="flex min-h-0 w-full flex-1 flex-col">
		<header class="shrink-0 border-b border-border px-4 py-5 md:px-6">
			<p class="mb-3 text-sm">
				<a class="text-muted-foreground hover:text-foreground" href={resolve(listHref)}>
					← Users
				</a>
			</p>
			<div class="flex flex-wrap items-start gap-4">
				<span
					class="flex size-16 shrink-0 items-center justify-center rounded-xl bg-primary/10 text-xl font-semibold text-primary ring-1 ring-primary/15"
					aria-hidden="true"
				>
					{title.charAt(0).toUpperCase()}
				</span>
				<div class="min-w-0 flex-1 space-y-1">
					<h1 class="text-2xl font-semibold tracking-tight md:text-3xl">{title}</h1>
					<p class="text-sm text-muted-foreground">
						{#if (member.username || platform?.username) && (member.email || platform?.email)}
							{member.username || platform?.username} · {member.email || platform?.email}
						{:else}
							{member.username ||
								platform?.username ||
								member.email ||
								platform?.email ||
								member.user_id}
						{/if}
					</p>
					<div class="flex flex-wrap gap-1.5 pt-1">
						{#if member.is_owner}
							<Badge>Owner</Badge>
						{/if}
						{#if platform?.is_super_user}
							<Badge>Super user</Badge>
						{/if}
						{#if member.is_developer}
							<Badge variant="outline">Developer</Badge>
						{/if}
						{#if member.is_active === false}
							<Badge variant="secondary">Inactive in org</Badge>
						{:else}
							<Badge variant="outline">Active in org</Badge>
						{/if}
						{#if platform && !platform.is_active}
							<Badge variant="secondary">Account inactive</Badge>
						{/if}
					</div>
				</div>
			</div>
		</header>

		<div class="min-h-0 flex-1 px-4 py-5 md:px-6">
			{#if error}
				<p class="mb-4 text-sm text-destructive" role="alert">{error}</p>
			{/if}
			{#if notice}
				<p class="mb-4 text-sm text-muted-foreground" role="status">{notice}</p>
			{/if}

			{#snippet organizationRoles()}
				<p class="text-sm text-muted-foreground">
					Roles control what this person can do in {organization?.name || db}, grouped by the app
					that defines them. Switch a role on or off to grant or revoke it.
				</p>
				<MemberRoles
					catalog={roles}
					assigned={member?.roles ?? []}
					{canManageAdmin}
					{working}
					onGrant={(name) => grantRoles([name])}
					onGrantAll={grantRoles}
					onRevoke={(name) =>
						run(async () => {
							const target = member;
							if (!target) return;
							await revokeMemberRole(db, target.user_id, name);
							member = { ...target, roles: (target.roles ?? []).filter((r) => r !== name) };
						})}
				/>
			{/snippet}

			<Tabs.Root bind:value={tab} class="flex w-full flex-col gap-5">
				<Tabs.List>
					<Tabs.Trigger value="overview">Overview</Tabs.Trigger>
					<Tabs.Trigger value="roles">Roles</Tabs.Trigger>
					<Tabs.Trigger value="password">Password</Tabs.Trigger>
					{#each pluginTabs.data ?? [] as tab, i (`${tab.plugin}-${i}`)}
						<Tabs.Trigger value={`plugin-${i}`}>{tab.title}</Tabs.Trigger>
					{/each}
				</Tabs.List>

				<Tabs.Content value="overview" class="space-y-6">
					<div class="grid gap-6 xl:grid-cols-2">
						<section class="space-y-3">
							<h2 class="text-sm font-medium tracking-tight">Profile</h2>
							<dl class="grid gap-4 rounded-lg border border-border p-4 text-sm sm:grid-cols-2">
								<div>
									<dt class="text-muted-foreground">Display name</dt>
									<dd class="mt-0.5 font-medium">
										{member.display_name || platform?.display_name || '—'}
									</dd>
								</div>
								<div>
									<dt class="text-muted-foreground">Username</dt>
									<dd class="mt-0.5 font-medium">
										{member.username || platform?.username || '—'}
									</dd>
								</div>
								<div>
									<dt class="text-muted-foreground">Email</dt>
									<dd class="mt-0.5 font-medium">{member.email || platform?.email || '—'}</dd>
								</div>
							</dl>
						</section>

						<section class="space-y-3">
							<h2 class="text-sm font-medium tracking-tight">
								{orgStore.isSingle ? 'Membership' : 'Organization'}
							</h2>
							<dl class="grid gap-4 rounded-lg border border-border p-4 text-sm sm:grid-cols-2">
								{#if !orgStore.isSingle}
									<div>
										<dt class="text-muted-foreground">Organization</dt>
										<dd class="mt-0.5 font-medium">{organization?.name || db}</dd>
									</div>
									<div>
										<dt class="text-muted-foreground">Database</dt>
										<dd class="mt-0.5 font-mono text-xs">{db}</dd>
									</div>
								{/if}
								<div>
									<dt class="text-muted-foreground">Joined</dt>
									<dd class="mt-0.5">{member.date_joined || '—'}</dd>
								</div>
								<div>
									<dt class="text-muted-foreground">Membership</dt>
									<dd class="mt-0.5">
										{#if member.is_owner}
											Owner
										{:else if member.is_active === false}
											Inactive member
										{:else}
											Active member
										{/if}
									</dd>
								</div>
								<div class="sm:col-span-2">
									<dt class="text-muted-foreground">Roles in this organization</dt>
									<dd class="mt-1.5 flex flex-wrap gap-1.5">
										<MemberRolesCell roles={member.roles ?? []} catalog={roles} maxVisible={8} />
									</dd>
								</div>
							</dl>
						</section>

						{#if platform}
							<section class="space-y-3 xl:col-span-2">
								<h2 class="text-sm font-medium tracking-tight">Platform account</h2>
								<dl
									class="grid gap-4 rounded-lg border border-border p-4 text-sm sm:grid-cols-2 lg:grid-cols-4"
								>
									<div>
										<dt class="text-muted-foreground">Account status</dt>
										<dd class="mt-0.5">{platform.is_active ? 'Active' : 'Inactive'}</dd>
									</div>
									<div>
										<dt class="text-muted-foreground">Super user</dt>
										<dd class="mt-0.5">{platform.is_super_user ? 'Yes' : 'No'}</dd>
									</div>
									{#if !orgStore.isSingle}
										<div class="sm:col-span-2 lg:col-span-2">
											<dt class="text-muted-foreground">Organizations</dt>
											<dd class="mt-1.5 flex flex-wrap gap-1.5">
												{#if platform.organizations.length === 0}
													<span class="text-muted-foreground">None</span>
												{:else}
													{#each platform.organizations as org (org)}
														<span class="rounded-sm bg-muted px-1.5 py-0.5 font-mono text-xs"
															>{org}</span
														>
													{/each}
												{/if}
											</dd>
										</div>
									{/if}
								</dl>
							</section>
						{/if}
					</div>

					{#if authSession.isSuperUser}
						<section class="space-y-3">
							<h2 class="text-sm font-medium tracking-tight">Developer access</h2>
							<p class="text-sm text-muted-foreground">
								{member.is_developer
									? `A developer of ${organization?.name || db}: they see its schedules, audit log, plugin activity, cached data, database tables and error details.`
									: `Not a developer here. A developer of ${organization?.name || db} sees its schedules, audit log, plugin activity, cached data, database tables and error details, and nothing of other organizations. Give it to a programmer, not to staff who only need reports.`}
							</p>
							<Button
								size="sm"
								variant={member.is_developer ? 'outline' : 'default'}
								disabled={working}
								onclick={() => {
									const target = member;
									if (!target) return;
									void run(async () => {
										const on = !target.is_developer;
										await setMemberDeveloper(db, target.user_id, on);
										member = { ...target, is_developer: on };
										notice = on
											? 'Now a developer of this organization.'
											: 'No longer a developer of this organization.';
									});
								}}
							>
								{member.is_developer
									? 'Remove developer access'
									: 'Make developer of this organization'}
							</Button>
						</section>
					{/if}

					<section class="space-y-3">
						<h2 class="text-sm font-medium tracking-tight">Actions</h2>
						<div class="flex flex-wrap gap-2">
							{#if member.is_active === false}
								<Button
									size="sm"
									disabled={working || member.is_owner}
									onclick={() =>
										run(async () => {
											const members = await setMemberActive(db, userId, true);
											member = members.find((m) => m.user_id === userId) ?? member;
											notice = 'Member reactivated in this organization.';
										})}
								>
									Reactivate in organization
								</Button>
							{:else}
								<Button
									size="sm"
									variant="outline"
									disabled={working || member.is_owner}
									onclick={() =>
										ask({
											title: 'Deactivate this person?',
											description:
												'They will not be able to use this organization until they are reactivated.',
											confirmLabel: 'Deactivate',
											action: async () => {
												if (!member) return;
												const id = member.user_id;
												const members = await setMemberActive(db, id, false);
												member = members.find((m) => m.user_id === id) ?? {
													...member,
													is_active: false
												};
												notice = 'Member deactivated in this organization.';
											}
										})}
								>
									Deactivate in organization
								</Button>
							{/if}
							{#if canKickOrPassword && !member.is_owner && member.is_active !== false}
								<Button
									size="sm"
									variant="outline"
									disabled={working}
									onclick={() => (transferring = true)}
								>
									Make owner
								</Button>
							{/if}
							{#if canKickOrPassword && !member.is_owner}
								<Button
									size="sm"
									variant="destructive"
									disabled={working}
									onclick={() =>
										ask({
											title: 'Remove this person from the organization?',
											description:
												'The membership is kept as archived and can be restored by adding them again.',
											confirmLabel: 'Remove',
											destructive: true,
											action: async () => {
												if (!member) return;
												await removeOrganizationMember(db, member.user_id);
												await goto(resolve(listHref));
											}
										})}
								>
									Remove from organization
								</Button>
							{/if}
						</div>
					</section>
				</Tabs.Content>

				<Tabs.Content value="roles" class="space-y-4">
					{#if companyStore.available}
						<Tabs.Root bind:value={rolesTab} class="flex w-full flex-col gap-4">
							<Tabs.List variant="line" aria-label="Where the roles apply">
								<Tabs.Trigger value="organization">Organization</Tabs.Trigger>
								<Tabs.Trigger value="company">Company</Tabs.Trigger>
							</Tabs.List>
							<Tabs.Content value="organization" class="space-y-4">
								{@render organizationRoles()}
							</Tabs.Content>
							<Tabs.Content value="company">
								<MemberScopedRoles
									{db}
									userId={member.user_id}
									catalog={roles}
									assigned={member.roles ?? []}
								/>
							</Tabs.Content>
						</Tabs.Root>
					{:else}
						{@render organizationRoles()}
					{/if}
				</Tabs.Content>

				{#each pluginTabs.data ?? [] as tab, i (`${tab.plugin}-${i}`)}
					<Tabs.Content value={`plugin-${i}`}>
						<PluginTab {tab} params={{ id: userId }} />
					</Tabs.Content>
				{/each}

				<Tabs.Content value="password">
					{#if !canKickOrPassword}
						<p class="text-sm text-muted-foreground">
							Only the organization owner or a super user can set or reset passwords.
						</p>
					{:else}
						<div class="max-w-md space-y-3">
							<label class="block space-y-1 text-sm">
								<span class="text-muted-foreground">Set a new password</span>
								<Input type="password" autocomplete="new-password" bind:value={newPassword} />
							</label>
							<Button
								size="sm"
								disabled={working || newPassword.length < 8}
								onclick={() =>
									run(async () => {
										await setMemberPassword(db, userId, newPassword);
										newPassword = '';
										notice = 'Password updated.';
									})}
							>
								Save password
							</Button>
							<div class="border-t border-border pt-3">
								<p class="mb-2 text-sm text-muted-foreground">
									Or email a one-time reset link (multipart plain + HTML).
								</p>
								<Button
									size="sm"
									variant="outline"
									disabled={working}
									onclick={() =>
										run(async () => {
											const result = await sendMemberPasswordReset(db, userId);
											if (result.email_sent) {
												notice = 'Reset link emailed.';
												resetUrl = null;
											} else {
												notice =
													result.email_error ?? 'Email is not configured; copy the link below.';
												resetUrl = result.url ?? null;
											}
										})}
								>
									Send reset link
								</Button>
								{#if resetUrl}
									<label class="mt-2 block space-y-1 text-sm">
										<span class="text-muted-foreground">Reset URL (copy once)</span>
										<input
											class="h-9 w-full rounded-sm border border-input bg-muted px-2 font-mono text-xs"
											readonly
											value={resetUrl}
										/>
									</label>
								{/if}
							</div>
						</div>
					{/if}
				</Tabs.Content>
			</Tabs.Root>
		</div>
	</div>
{/if}

<ConfirmDialog
	bind:open={pendingOpen}
	title={pending?.title ?? ''}
	description={pending?.description}
	confirmLabel={pending?.confirmLabel}
	destructive={pending?.destructive ?? false}
	busy={working}
	onConfirm={confirmPending}
/>

{#if member}
	<TransferOwnershipDialog
		bind:open={transferring}
		{db}
		organizationName={organization?.name || db}
		{member}
		onDone={async () => {
			await reload();
			notice = 'This person is now the owner.';
		}}
	/>
{/if}
