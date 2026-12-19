<script lang="ts">
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import * as Table from '$lib/components/ui/table';
	import { Badge } from '$lib/components/ui/badge';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { TableSkeleton } from '$lib/components/ui/skeleton';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { browser } from '$app/environment';
	import { onMount } from 'svelte';
	import { createQuery } from '@tanstack/svelte-query';
	import { authSession } from '$lib/auth/session.svelte';
	import { landingPath } from '$lib/auth/landing';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { fetchSchema, type MigrationRow } from '$lib/studio/api';

	onMount(() => {
		if (!authSession.isDeveloper) void goto(resolve(landingPath(authSession.me?.user)));
	});

	const schema = createQuery(() => ({
		queryKey: ['studio', 'schema', orgStore.current],
		queryFn: () => fetchSchema(orgStore.current!),
		enabled: browser && authSession.isDeveloper && !!orgStore.current
	}));

	let problemsOnly = $state(false);
	let tableQuery = $state('');

	const stateLabel: Record<MigrationRow['state'], string> = {
		applied: 'Applied',
		pending: 'Pending',
		changed: 'Changed since applied',
		unknown: 'Not in this build'
	};
	const stateVariant = (state: MigrationRow['state']) =>
		state === 'applied' ? 'secondary' : state === 'pending' ? 'outline' : 'destructive';

	function count(rows: MigrationRow[], state: MigrationRow['state']) {
		return rows.filter((row) => row.state === state).length;
	}
	function when(at: string | null) {
		if (!at) return '—';
		const date = new Date(at.replace(/^d'|'$/g, ''));
		return Number.isNaN(date.getTime()) ? at : date.toLocaleString();
	}
</script>

{#if authSession.isDeveloper}
	<ControlPanel
		crumbs={[{ label: 'Developer tools', href: '/desk/studio' }, { label: 'Schema' }]}
	/>
	<div class="w-full max-w-6xl space-y-8 px-4 py-6 md:px-6">
		<header class="flex flex-wrap items-end justify-between gap-4">
			<div class="space-y-1">
				<h1 class="text-2xl font-normal tracking-tight md:text-3xl">Schema</h1>
				<p class="text-sm text-muted-foreground">
					Migrations shipped with this build and how each database has them. Pending ones are
					applied by <code class="font-mono text-xs">aether --migrate</code>.
				</p>
			</div>
			<label class="flex items-center gap-2 text-sm">
				<Switch size="sm" bind:checked={problemsOnly} />
				Only pending or changed
			</label>
		</header>

		{#if schema.isPending}
			<TableSkeleton />
		{:else if schema.error}
			<p class="text-sm text-destructive" role="alert">{schema.error.message}</p>
		{:else if schema.data}
			{#each schema.data.databases as db (db.database)}
				{@const rows = problemsOnly
					? db.migrations.filter((row) => row.state !== 'applied')
					: db.migrations}
				{@const tables = db.tables.filter((name) =>
					name.toLowerCase().includes(tableQuery.trim().toLowerCase())
				)}
				<section class="space-y-4" aria-labelledby="db-{db.database}">
					<div class="flex flex-wrap items-baseline gap-x-3 gap-y-1">
						<h2 id="db-{db.database}" class="text-lg">{db.label}</h2>
						<span class="font-mono text-xs text-muted-foreground"
							>{db.namespace}/{db.database}</span
						>
						<span class="ml-auto text-sm text-muted-foreground">
							{count(db.migrations, 'applied')} applied
							{#if count(db.migrations, 'pending')}· {count(db.migrations, 'pending')} pending{/if}
							{#if count(db.migrations, 'changed')}·
								<span class="text-destructive">{count(db.migrations, 'changed')} changed</span>{/if}
							· {db.tables.length} tables
						</span>
					</div>

					<div class="grid gap-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
						<div class="overflow-x-auto bg-card">
							<Table.Root>
								<Table.Header>
									<Table.Row>
										<Table.Head>Migration</Table.Head>
										<Table.Head>State</Table.Head>
										<Table.Head>Applied</Table.Head>
									</Table.Row>
								</Table.Header>
								<Table.Body>
									{#each rows as row (row.version)}
										<Table.Row>
											<Table.Cell class="font-mono text-xs">{row.version}</Table.Cell>
											<Table.Cell>
												<Badge variant={stateVariant(row.state)}>{stateLabel[row.state]}</Badge>
											</Table.Cell>
											<Table.Cell class="text-muted-foreground">{when(row.applied_at)}</Table.Cell>
										</Table.Row>
									{:else}
										<Table.Row>
											<Table.Cell colspan={3} class="text-muted-foreground">
												Every migration is applied.
											</Table.Cell>
										</Table.Row>
									{/each}
								</Table.Body>
							</Table.Root>
						</div>

						<div class="space-y-3">
							<div class="flex items-center justify-between gap-3">
								<h3 class="text-sm font-semibold">Tables</h3>
								<Input
									type="search"
									placeholder="Filter tables"
									aria-label="Filter {db.label} tables"
									class="max-w-48"
									bind:value={tableQuery}
								/>
							</div>
							<ul class="flex flex-wrap gap-1.5">
								{#each tables as name (name)}
									<li class="rounded-chip bg-muted px-2 py-0.5 font-mono text-xs">{name}</li>
								{:else}
									<li class="text-sm text-muted-foreground">No table matches.</li>
								{/each}
							</ul>
						</div>
					</div>
				</section>
			{/each}
		{/if}
	</div>
{/if}
