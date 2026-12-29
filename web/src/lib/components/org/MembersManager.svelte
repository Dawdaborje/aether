<script lang="ts">
	import { TableSkeleton } from '$lib/components/ui/skeleton';
	import { page } from '$app/state';
	import { textParam } from '$lib/url/filterParams';
	import { syncFilters } from '$lib/url/syncFilters.svelte';
	import { errorMessage, reportError } from '$lib/errors/report';
	import { browser } from '$app/environment';
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import type { ColumnDef, RowSelectionState } from '@tanstack/table-core';
	import { getCoreRowModel, getPaginationRowModel } from '@tanstack/table-core';
	import { Button } from '$lib/components/ui/button';
	import {
		createSvelteTable,
		DataTablePagination,
		DataTable,
		DataTableSelected,
		renderComponent,
		selectColumn
	} from '$lib/components/ui/data-table';
	import DataTableBadgeCell from '$lib/components/ui/data-table/data-table-badge-cell.svelte';
	import { Empty } from '$lib/components/ui/empty';
	import { Input } from '$lib/components/ui/input';
	import {
		addOrganizationMember,
		fetchOrganizationMembers,
		fetchOrganizationRoles,
		fetchOwnershipTransfers,
		inviteOrganizationMember,
		type OrgMember,
		type OrgRole,
		type OwnershipTransfer
	} from '$lib/org/api';
	import { authSession } from '$lib/auth/session.svelte';
	import { companyStore } from '$lib/company/companyStore.svelte';
	import TransferOwnershipDialog from './TransferOwnershipDialog.svelte';
	import MemberNameCell from './MemberNameCell.svelte';
	import MemberRolesCell from './MemberRolesCell.svelte';
	import Invitations from './Invitations.svelte';

	let {
		db,
		title = 'Members',
		/**
		 * Where row clicks go.
		 * - `desk` (default): `/system-administration/users/{id}?org={db}` — full page outside org tabs
		 * - `org`: `/users/{id}` — non-desk managers
		 */
		detailMode = 'desk',
		/** Show the owner, the transfer action and the transfer history (desk only). */
		ownership = false
	}: {
		db: string;
		title?: string;
		detailMode?: 'desk' | 'org';
		ownership?: boolean;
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
	const transfersQuery = createQuery(() => ({
		queryKey: ['org', db, 'transfers'],
		queryFn: () => fetchOwnershipTransfers(db),
		// The server gives the history to super users only.
		enabled: browser && ownership && authSession.isSuperUser
	}));
	const members = $derived<OrgMember[] | null>(
		membersQuery.isError ? [] : (membersQuery.data ?? null)
	);
	const roleCatalog = $derived<OrgRole[]>(rolesQuery.data ?? []);
	const transfers = $derived<OwnershipTransfer[]>(transfersQuery.data ?? []);
	const loadFailed = $derived(
		membersQuery.error
			? errorMessage(membersQuery.error, 'Members could not be loaded.')
			: transfersQuery.error
				? errorMessage(transfersQuery.error, 'Ownership history could not be loaded.')
				: null
	);
	$effect(() => {
		if (membersQuery.error) reportError(membersQuery.error, 'Members could not be loaded.');
		else if (transfersQuery.error)
			reportError(transfersQuery.error, 'Ownership history could not be loaded.');
	});
	/** A change that failed; loading problems come from the queries. */
	let failed = $state<string | null>(null);
	let working = $state(false);
	let mode = $state<'invite' | 'existing'>('invite');
	let login = $state('');
	let username = $state('');
	let email = $state('');
	/** Companies the invited person is given access to (when the organization uses companies). */
	let companyIds = $state<string[]>([]);
	/** Whether the admin has picked companies by hand; until then the choice follows the company they work in. */
	let companiesPicked = $state(false);
	const inviteExtra = $derived(companyIds.length ? { companies: companyIds } : undefined);
	/** Inviting from inside a company (not the default one) gives access to that company unless the admin picks otherwise. */
	function startingCompanies(): string[] {
		const current = companyStore.current;
		return current && !current.is_default ? [current.id] : [];
	}
	$effect(() => {
		const start = startingCompanies();
		if (!companiesPicked) companyIds = start;
	});
	function toggleCompany(id: string, on: boolean) {
		companiesPicked = true;
		companyIds = on ? [...companyIds, id] : companyIds.filter((value) => value !== id);
	}
	let query = $state(textParam(page.url.searchParams, 'q'));
	syncFilters(() => ({ q: query }));
	let inviteNotice = $state<{
		password: string;
		username: string;
		email_sent: boolean;
		email_error?: string | null;
	} | null>(null);

	let transferring = $state(false);
	let ownerNotice = $state<string | null>(null);
	const owner = $derived((members ?? []).find((member) => member.is_owner));

	async function transferred() {
		ownerNotice = 'Ownership transferred.';
		await client.invalidateQueries({ queryKey: ['org', db] });
	}

	const invite = createMutation(() => ({
		mutationFn: (input: { email: string; username?: string; extra?: { companies?: string[] } }) =>
			inviteOrganizationMember(db, input),
		onSuccess: (result) => client.setQueryData(['org', db, 'members'], result.members)
	}));
	const addExisting = createMutation(() => ({
		mutationFn: (input: { login: string; extra?: { companies?: string[] } }) =>
			addOrganizationMember(db, { mode: 'existing', ...input }),
		onSuccess: (next) => client.setQueryData(['org', db, 'members'], next as OrgMember[])
	}));

	let rowSelection = $state<RowSelectionState>({});

	const visible = $derived(
		(members ?? []).filter((member) => {
			const needle = query.trim().toLowerCase();
			if (!needle) return true;
			return [
				member.display_name,
				member.username,
				member.email,
				member.user_id,
				...(member.roles ?? [])
			]
				.filter(Boolean)
				.join(' ')
				.toLowerCase()
				.includes(needle);
		})
	);

	$effect(() => {
		void visible;
		rowSelection = {};
	});

	function displayName(member: OrgMember): string {
		return member.display_name || member.username || member.email || member.user_id;
	}

	const columns = $derived.by((): ColumnDef<OrgMember>[] => [
		selectColumn<OrgMember>(),
		{
			id: 'name',
			header: 'Name',
			cell: ({ row }) =>
				renderComponent(MemberNameCell, {
					name: displayName(row.original),
					isOwner: row.original.is_owner
				})
		},
		{
			accessorKey: 'username',
			header: 'Username',
			cell: ({ row }) => row.original.username || '—'
		},
		{
			accessorKey: 'email',
			header: 'Email',
			cell: ({ row }) => row.original.email || '—'
		},
		{
			id: 'roles',
			header: 'Roles',
			cell: ({ row }) =>
				renderComponent(MemberRolesCell, {
					roles: row.original.roles ?? [],
					catalog: roleCatalog
				})
		},
		{
			id: 'status',
			header: 'Status',
			cell: ({ row }) =>
				row.original.is_active === false
					? renderComponent(DataTableBadgeCell, { label: 'Inactive', variant: 'secondary' })
					: 'Active'
		},
		{
			id: 'joined',
			header: 'Joined',
			cell: ({ row }) => row.original.date_joined || '—'
		}
	]);

	const table = createSvelteTable({
		get data() {
			return visible;
		},
		get columns() {
			return columns;
		},
		state: {
			get rowSelection() {
				return rowSelection;
			}
		},
		onRowSelectionChange: (updater) => {
			rowSelection = typeof updater === 'function' ? updater(rowSelection) : updater;
		},
		getCoreRowModel: getCoreRowModel(),
		getPaginationRowModel: getPaginationRowModel(),
		enableRowSelection: true,
		getRowId: (row) => row.user_id
	});

	const selectedCount = $derived(
		Object.keys(rowSelection).filter((key) => rowSelection[key]).length
	);

	async function addMember() {
		working = true;
		failed = null;
		inviteNotice = null;
		try {
			if (mode === 'invite') {
				const result = await invite.mutateAsync({
					email: email.trim(),
					username: username.trim() || undefined,
					extra: inviteExtra
				});
				if (result.temporary_password) {
					inviteNotice = {
						password: result.temporary_password,
						username: result.username ?? email.trim(),
						email_sent: result.email_sent,
						email_error: result.email_error
					};
				}
				username = '';
				email = '';
				companiesPicked = false;
				companyIds = startingCompanies();
			} else {
				await addExisting.mutateAsync({ login: login.trim(), extra: inviteExtra });
				login = '';
			}
		} catch (error) {
			failed = reportError(error, 'Member could not be added.');
		} finally {
			working = false;
		}
	}

	function openMember(member: OrgMember) {
		const id = encodeURIComponent(member.user_id);
		if (detailMode === 'org') {
			void goto(resolve(`/users/${id}`));
			return;
		}
		void goto(`${resolve(`/system-administration/users/${id}`)}?org=${encodeURIComponent(db)}`);
	}
</script>

<section class="flex min-h-0 w-full flex-1 flex-col gap-5">
	<div class="flex flex-wrap items-end justify-between gap-3">
		<div>
			<h2 class="text-lg font-semibold tracking-tight">{title}</h2>
			<p class="text-sm text-muted-foreground">
				Invite people, manage roles, and open a member for password or access changes.
			</p>
		</div>
	</div>

	{#if failed || loadFailed}
		<p class="text-sm text-destructive" role="alert">{failed ?? loadFailed}</p>
	{/if}

	{#if ownership}
		<div class="space-y-3 rounded-md border border-border bg-card p-4">
			<div class="flex flex-wrap items-start justify-between gap-3">
				<p class="max-w-3xl min-w-0 flex-1 text-sm text-muted-foreground">
					Owner:
					<span class="font-medium text-foreground">{owner ? displayName(owner) : 'unknown'}</span>.
					The owner can be any member; the previous owner stays an admin. Admins are separate: grant
					<code class="rounded bg-muted px-1 py-0.5 text-xs">org_admin</code> to other members without
					changing the owner.
				</p>
				{#if authSession.isSuperUser || authSession.isOwner}
					<Button size="sm" onclick={() => (transferring = true)}>Transfer ownership</Button>
				{/if}
			</div>
			{#if ownerNotice}
				<p class="text-sm text-muted-foreground" role="status">{ownerNotice}</p>
			{/if}
			{#if transfers.length > 0}
				<details class="text-sm">
					<summary class="cursor-pointer text-muted-foreground">
						Ownership history ({transfers.length})
					</summary>
					<ul class="mt-2 divide-y divide-border rounded-md border border-border">
						{#each transfers as row, i (i)}
							<li class="space-y-1 px-3 py-2">
								<p>
									<span class="font-medium">{row.from_login ?? row.from_user_id}</span>
									→
									<span class="font-medium">{row.to_login ?? row.to_user_id}</span>
								</p>
								<p class="text-xs text-muted-foreground">
									{row.date_created}{row.note ? ` · ${row.note}` : ''}
								</p>
							</li>
						{/each}
					</ul>
				</details>
			{/if}
		</div>
	{/if}

	{#if inviteNotice}
		<div class="space-y-2 rounded-md border border-border bg-muted/40 p-4 text-sm" role="status">
			<p class="font-medium">
				{#if inviteNotice.email_sent}
					Invite emailed to the new user.
				{:else}
					Account created{inviteNotice.email_error
						? ` (email not sent: ${inviteNotice.email_error})`
						: ''}. Copy the temporary password now.
				{/if}
			</p>
			<p class="font-mono text-xs">
				Username: {inviteNotice.username}<br />
				Temporary password: {inviteNotice.password}
			</p>
			<Button size="sm" variant="ghost" onclick={() => (inviteNotice = null)}>Dismiss</Button>
		</div>
	{/if}

	<div class="space-y-3 rounded-md border border-border bg-card p-4">
		<div class="flex flex-wrap gap-2">
			<button
				type="button"
				class="rounded-md px-2.5 py-1 text-sm {mode === 'invite'
					? 'bg-accent font-medium'
					: 'text-muted-foreground hover:bg-muted'}"
				onclick={() => (mode = 'invite')}
			>
				Invite
			</button>
			<button
				type="button"
				class="rounded-md px-2.5 py-1 text-sm {mode === 'existing'
					? 'bg-accent font-medium'
					: 'text-muted-foreground hover:bg-muted'}"
				onclick={() => (mode = 'existing')}
			>
				Existing user
			</button>
		</div>
		{#snippet companyPicker()}
			{#if companyStore.available && companyStore.companies.length > 0}
				<fieldset class="space-y-1 text-sm">
					<legend class="text-muted-foreground">Companies (optional)</legend>
					<div class="flex flex-wrap gap-x-4 gap-y-1">
						{#each companyStore.companies as company (company.id)}
							<label class="flex items-center gap-1.5">
								<input
									type="checkbox"
									checked={companyIds.includes(company.id)}
									onchange={(event) => toggleCompany(company.id, event.currentTarget.checked)}
								/>
								{company.name}
							</label>
						{/each}
					</div>
					<p class="text-xs text-muted-foreground">
						Without a choice the person works in the default company only.
					</p>
				</fieldset>
			{/if}
		{/snippet}
		{#if mode === 'existing'}
			{@render companyPicker()}
			<div class="flex flex-wrap items-end gap-2">
				<label class="min-w-[14rem] flex-1 space-y-1 text-sm">
					<span class="text-muted-foreground">Username or email</span>
					<Input bind:value={login} autocomplete="off" />
				</label>
				<Button size="sm" disabled={working || !login.trim()} onclick={addMember}>
					Add to organization
				</Button>
			</div>
		{:else}
			<div class="grid gap-2 sm:grid-cols-2">
				<label class="space-y-1 text-sm">
					<span class="text-muted-foreground">Email</span>
					<Input bind:value={email} type="email" autocomplete="off" />
				</label>
				<label class="space-y-1 text-sm">
					<span class="text-muted-foreground">Username (optional)</span>
					<Input bind:value={username} autocomplete="off" />
				</label>
			</div>
			{@render companyPicker()}
			<p class="text-xs text-muted-foreground">
				A temporary password is generated and emailed (plain + HTML). You will also see it once here
				if email is not configured.
			</p>
			<Button size="sm" disabled={working || !email.trim()} onclick={addMember}>Send invite</Button>
		{/if}
	</div>

	<Invitations {db} roles={roleCatalog} />

	{#if members === null}
		<TableSkeleton columns={4} label="Loading members…" />
	{:else if members.length === 0}
		<Empty
			icon="users"
			title="No members"
			description="Invite someone or add an existing account above."
		/>
	{:else}
		<div class="flex flex-wrap items-center justify-between gap-3">
			<p class="text-xs text-muted-foreground">
				{visible.length} of {members.length} members · click a row to open details
			</p>
			<label class="relative block w-full max-w-xs">
				<input
					type="search"
					placeholder="Filter members"
					aria-label="Filter members"
					class="h-9 w-full rounded-sm border border-input bg-card px-3 text-sm"
					bind:value={query}
				/>
			</label>
		</div>
		{#if visible.length === 0}
			<p class="text-sm text-muted-foreground">Nothing matches “{query.trim()}”.</p>
		{:else}
			<div class="space-y-2">
				<DataTableSelected count={selectedCount} onClear={() => (rowSelection = {})} />
				<DataTable {table} onRowClick={openMember} />
				<DataTablePagination {table} />
			</div>
		{/if}
	{/if}
</section>

{#if ownership}
	<TransferOwnershipDialog
		bind:open={transferring}
		{db}
		organizationName={db}
		onDone={transferred}
	/>
{/if}
