<script lang="ts">
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { Badge } from '$lib/components/ui/badge';
	import { Button } from '$lib/components/ui/button';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { companyStore } from '$lib/company/companyStore.svelte';
	import { reportError } from '$lib/errors/report';
	import {
		fetchScopedRoles,
		grantMemberRole,
		revokeMemberRole,
		type OrgRole
	} from '$lib/org/api';

	let {
		db,
		userId,
		catalog
	}: {
		db: string;
		userId: string;
		/** The organization's roles; the ones that only make sense organization-wide are left out. */
		catalog: OrgRole[];
	} = $props();

	const client = useQueryClient();
	const key = $derived(['org', db, 'member', userId, 'scoped-roles']);
	const query = createQuery(() => ({
		queryKey: key,
		queryFn: () => fetchScopedRoles(db, userId),
		enabled: companyStore.available
	}));

	/** A company's scope: the scope the provider names (`company.company`) and the company's key. */
	const scopeOf = (companyId: string) =>
		`${companyStore.scope ?? 'company.company'}:${companyId.includes(':') ? companyId.slice(companyId.indexOf(':') + 1) : companyId}`;
	const companyName = (scope: string) =>
		companyStore.companies.find((company) => scopeOf(company.id) === scope)?.name ?? scope;
	const roleLabel = (name: string) => catalog.find((role) => role.name === name)?.label ?? name;
	const offered = $derived(catalog.filter((role) => role.name !== 'org_admin' && role.name !== 'user_manager'));

	let role = $state('');
	let company = $state('');
	let failed = $state<string | null>(null);

	const change = createMutation(() => ({
		mutationFn: (action: () => Promise<void>) => action(),
		onSuccess: () => client.invalidateQueries({ queryKey: key })
	}));

	async function run(action: () => Promise<void>) {
		failed = null;
		try {
			await change.mutateAsync(action);
		} catch (error) {
			failed = reportError(error, 'The role could not be changed.');
		}
	}
</script>

{#if companyStore.available && companyStore.companies.length > 0}
	<section class="space-y-3 rounded-md border border-border bg-card p-4">
		<div>
			<h3 class="text-sm font-medium">Roles in one company</h3>
			<p class="text-xs text-muted-foreground">
				A role given here counts only while this person is working in that company. In another
				company they do not hold it.
			</p>
		</div>
		{#if (query.data ?? []).length > 0}
			<ul class="space-y-1.5">
				{#each query.data ?? [] as grant (grant.role + grant.scope)}
					<li class="flex flex-wrap items-center gap-2 text-sm">
						<Badge variant="secondary">{roleLabel(grant.role)}</Badge>
						<span class="text-muted-foreground">in {companyName(grant.scope)}</span>
						<Button
							size="sm"
							variant="ghost"
							disabled={change.isPending}
							onclick={() => run(() => revokeMemberRole(db, userId, grant.role, grant.scope))}
						>
							Remove
						</Button>
					</li>
				{/each}
			</ul>
		{:else}
			<p class="text-sm text-muted-foreground">No roles limited to a company.</p>
		{/if}
		<div class="flex flex-wrap items-end gap-2">
			<label class="space-y-1 text-sm">
				<span class="text-muted-foreground">Role</span>
				<NativeSelect bind:value={role}>
					<NativeSelectOption value="">Choose a role</NativeSelectOption>
					{#each offered as option (option.name)}
						<NativeSelectOption value={option.name}>{option.label}</NativeSelectOption>
					{/each}
				</NativeSelect>
			</label>
			<label class="space-y-1 text-sm">
				<span class="text-muted-foreground">Company</span>
				<NativeSelect bind:value={company}>
					<NativeSelectOption value="">Choose a company</NativeSelectOption>
					{#each companyStore.companies as option (option.id)}
						<NativeSelectOption value={option.id}>{option.name}</NativeSelectOption>
					{/each}
				</NativeSelect>
			</label>
			<Button
				size="sm"
				disabled={!role || !company || change.isPending}
				onclick={() =>
					run(async () => {
						await grantMemberRole(db, userId, role, scopeOf(company));
						role = '';
						company = '';
					})}
			>
				Give role
			</Button>
		</div>
		{#if failed}
			<p class="text-sm text-destructive" role="alert">{failed}</p>
		{/if}
	</section>
{/if}
