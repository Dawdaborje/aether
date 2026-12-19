<script lang="ts">
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { Badge } from '$lib/components/ui/badge';
	import { Button } from '$lib/components/ui/button';
	import { companyStore } from '$lib/company/companyStore.svelte';
	import { reportError } from '$lib/errors/report';
	import { fetchScopedRoles, grantMemberRole, revokeMemberRole, type OrgRole } from '$lib/org/api';
	import MemberRoles from './MemberRoles.svelte';

	let {
		db,
		userId,
		catalog,
		assigned = []
	}: {
		db: string;
		userId: string;
		/** The organization's roles; the ones that only make sense organization-wide are left out. */
		catalog: OrgRole[];
		/** Role names held for the whole organization, so in every company. */
		assigned?: string[];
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
	const roleLabel = (name: string) => catalog.find((role) => role.name === name)?.label ?? name;
	const offered = $derived(
		catalog.filter((role) => role.name !== 'org_admin' && role.name !== 'user_manager')
	);

	const inherited = $derived(assigned.filter((name) => offered.some((role) => role.name === name)));
	let failed = $state<string | null>(null);

	/** The company shown: the one picked here, else the one the viewer is working in. */
	let picked = $state('');
	const company = $derived(
		companyStore.companies.find((c) => c.id === (picked || companyStore.current?.id)) ??
			companyStore.companies[0]
	);
	const grantsIn = (companyId: string) =>
		(query.data ?? []).filter((grant) => grant.scope === scopeOf(companyId));
	const here = $derived(company ? grantsIn(company.id).map((grant) => grant.role) : []);
	/** Grants the picker cannot reach (a company the viewer is not in): listed so they can be removed. */
	const elsewhere = $derived(
		(query.data ?? []).filter(
			(grant) => !companyStore.companies.some((c) => scopeOf(c.id) === grant.scope)
		)
	);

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

{#if company}
	<section class="space-y-4" aria-label="Company roles">
		<p class="text-sm text-muted-foreground">
			A role switched on here counts only while this person works in the chosen company.
		</p>
		<!-- One button per company, with how many roles were given for it. -->
		<div class="flex max-h-32 flex-wrap gap-2 overflow-y-auto" role="group" aria-label="Company">
			{#each companyStore.companies as option (option.id)}
				{@const count = grantsIn(option.id).length}
				<Button
					size="sm"
					variant={option.id === company.id ? 'default' : 'outline'}
					aria-pressed={option.id === company.id}
					onclick={() => (picked = option.id)}
				>
					{option.name}
					{#if count > 0}
						<Badge variant="secondary">{count}</Badge>
					{/if}
				</Button>
			{/each}
		</div>
		{#if failed}
			<p class="text-sm text-destructive" role="alert">{failed}</p>
		{/if}
		<h3 class="text-sm font-semibold">Roles in {company.name}</h3>
		<MemberRoles
			catalog={offered}
			assigned={here}
			{inherited}
			working={change.isPending || query.isPending}
			onGrant={(role) => run(() => grantMemberRole(db, userId, role, scopeOf(company.id)))}
			onRevoke={(role) => run(() => revokeMemberRole(db, userId, role, scopeOf(company.id)))}
			onGrantAll={(roles) =>
				run(async () => {
					for (const role of roles) await grantMemberRole(db, userId, role, scopeOf(company.id));
				})}
		/>
		{#if elsewhere.length > 0}
			<h3 class="text-sm font-semibold">In companies you do not work in</h3>
			<ul class="divide-y divide-border rounded-card bg-card">
				{#each elsewhere as grant (grant.role + grant.scope)}
					<li class="flex flex-wrap items-center gap-2 px-4 py-2 text-sm">
						<Badge variant="secondary">{roleLabel(grant.role)}</Badge>
						<span class="text-muted-foreground">in {grant.name ?? grant.scope}</span>
						<Button
							size="sm"
							variant="ghost"
							class="ml-auto"
							aria-label={`Remove ${roleLabel(grant.role)}`}
							disabled={change.isPending}
							onclick={() => run(() => revokeMemberRole(db, userId, grant.role, grant.scope))}
						>
							Remove
						</Button>
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{:else}
	<p class="text-sm text-muted-foreground">You do not work in any company yet.</p>
{/if}
