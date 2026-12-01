<script lang="ts">
	import { page } from '$app/state';
	import { textParam } from '$lib/url/filterParams';
	import { syncFilters } from '$lib/url/syncFilters.svelte';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { loadFailure, reportError } from '$lib/errors/report';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import * as Table from '$lib/components/ui/table';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { iconRef } from '$lib/icons';
	import { appAccent } from '$lib/apps/accent';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Empty } from '$lib/components/ui/empty';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { Switch } from '$lib/components/ui/switch';
	import ConfirmDialog from '$lib/components/dialogs/ConfirmDialog.svelte';
	import {
		fetchCatalog,
		fetchOrganizationPlugins,
		previewUninstall,
		purgeOrphans,
		setPluginEnabled,
		uninstallApps,
		type CatalogPlugin,
		type InstalledPlugin,
		type PluginData,
		type UninstallPreview
	} from '$lib/apps/catalogApi';

	let { params }: { params: { db: string } } = $props();

	type Row = InstalledPlugin & {
		label: string;
		description: string | null;
		is_app: boolean;
		category: string | null;
		icon: string | null;
		logo_url: string | null;
	};

	const client = useQueryClient();
	/** After enable, uninstall or purge, what they touched is fetched again. */
	const refetchTouched = () =>
		Promise.all([
			client.invalidateQueries({ queryKey: ['org', params.db] }),
			client.invalidateQueries({ queryKey: ['catalog'] }),
			client.invalidateQueries({ queryKey: ['apps'] })
		]);
	const enable = createMutation(() => ({
		mutationFn: (input: { name: string; enabled: boolean }) =>
			setPluginEnabled(input.name, params.db, input.enabled),
		onSettled: refetchTouched
	}));
	const uninstall = createMutation(() => ({
		mutationFn: (input: { names: string[]; purge: boolean }) =>
			uninstallApps(input.names, params.db, input.purge),
		onSettled: refetchTouched
	}));
	const purge = createMutation(() => ({
		mutationFn: (plugin: string) => purgeOrphans(plugin, params.db),
		onSettled: refetchTouched
	}));
	// Rows are kept as local state: a switch flips its row in place while the server answers.
	let plugins = $state<Row[] | null>(null);
	let orphans = $state<PluginData[]>([]);
	let failed = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let selected = $state<string[]>([]);
	let working = $state(false);
	/** Plugin whose switch is being flipped. */
	let toggling = $state<string | null>(null);

	async function load(db: string) {
		plugins = null;
		failed = null;
		selected = [];
		try {
			const [catalog, organization] = await Promise.all([
				client.fetchQuery({ queryKey: ['catalog'], queryFn: fetchCatalog, staleTime: 0 }),
				client.fetchQuery({
					queryKey: ['org', db, 'plugins'],
					queryFn: () => fetchOrganizationPlugins(db),
					staleTime: 0
				})
			]);
			const described = (name: string, version: string): CatalogPlugin | undefined =>
				catalog.find((plugin) => plugin.name === name && plugin.version === version) ??
				catalog.find((plugin) => plugin.name === name);
			plugins = organization.installed.map((row) => {
				const plugin = described(row.name, row.version);
				return {
					...row,
					label: plugin?.label || row.name,
					description: plugin?.description ?? null,
					is_app: plugin?.is_app ?? false,
					category: plugin?.category ?? null,
					icon: plugin?.icon ?? null,
					logo_url: plugin?.logo_url ?? null
				};
			});
			orphans = organization.orphans;
		} catch (error) {
			failed = loadFailure(error, 'Plugins could not be loaded.');
			plugins = [];
			orphans = [];
		}
	}

	let query = $state(textParam(page.url.searchParams, 'q'));
	/** Selected category; null shows all, '' shows plugins without one. */
	let category = $state<string | null>(page.url.searchParams.get('category'));
	syncFilters(() => ({ q: query, category }));

	const categories = $derived(
		[
			...new Set((plugins ?? []).map((plugin) => plugin.category).filter((c): c is string => !!c))
		].sort()
	);
	const hasUncategorized = $derived((plugins ?? []).some((plugin) => !plugin.category));

	const visible = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		return (plugins ?? []).filter((plugin) => {
			if (category !== null && (plugin.category ?? '') !== category) return false;
			if (!needle) return true;
			return [plugin.label, plugin.name, plugin.description ?? '', plugin.category ?? '']
				.join(' ')
				.toLowerCase()
				.includes(needle);
		});
	});

	const allSelected = $derived(
		visible.length > 0 && visible.every((plugin) => selected.includes(plugin.name))
	);

	function toggle(name: string) {
		selected = selected.includes(name)
			? selected.filter((item) => item !== name)
			: [...selected, name];
	}

	function toggleAll() {
		const names = visible.map((plugin) => plugin.name);
		selected = allSelected
			? selected.filter((name) => !names.includes(name))
			: [...new Set([...selected, ...names])];
	}

	function labelOf(name: string): string {
		return plugins?.find((plugin) => plugin.name === name)?.label ?? name;
	}

	async function flip(plugin: Row, enabled: boolean) {
		toggling = plugin.name;
		notice = null;
		failed = null;
		try {
			await enable.mutateAsync({ name: plugin.name, enabled });
			plugin.is_enabled = enabled;
			notice = `${plugin.label} ${enabled ? 'enabled' : 'disabled'}.`;
		} catch (error) {
			failed = reportError(
				error,
				`${plugin.label} could not be ${enabled ? 'enabled' : 'disabled'}.`
			);
		} finally {
			toggling = null;
		}
	}

	// Uninstall, with or without purge: the dialog shows what will go before anything does.
	let removing = $state<{ names: string[]; purge: boolean } | null>(null);
	let removeOpen = $state(false);
	let preview = $state<UninstallPreview | null>(null);
	let previewError = $state<string | null>(null);
	let removeError = $state<string | null>(null);

	async function askRemove(names: string[], purge: boolean) {
		if (names.length === 0) return;
		removing = { names, purge };
		preview = null;
		previewError = null;
		removeError = null;
		removeOpen = true;
		try {
			preview = await client.fetchQuery({
				queryKey: ['org', params.db, 'uninstall-preview', names],
				queryFn: () => previewUninstall(names, params.db),
				staleTime: 0
			});
		} catch (error) {
			previewError = reportError(error, 'The uninstall could not be checked.');
		}
	}

	async function confirmRemove() {
		if (!removing) return;
		working = true;
		removeError = null;
		notice = null;
		failed = null;
		const { names, purge } = removing;
		try {
			const result = await uninstall.mutateAsync({ names, purge });
			const rows = (purge ? result.purged_data : result.kept_data).reduce(
				(sum, row) => sum + row.records,
				0
			);
			notice = `${result.uninstalled.length} plugin(s) uninstalled.${
				rows > 0 ? ` ${rows} record(s) ${purge ? 'dropped' : 'kept'}.` : ''
			}`;
			removeOpen = false;
			await load(params.db);
		} catch (error) {
			removeError = reportError(error, 'The plugins could not be uninstalled.');
		} finally {
			working = false;
		}
	}

	const removeTitle = $derived.by(() => {
		if (!removing) return '';
		const what =
			removing.names.length === 1 ? labelOf(removing.names[0]) : `${removing.names.length} plugins`;
		return removing.purge ? `Uninstall ${what} and purge their data?` : `Uninstall ${what}?`;
	});
	const previewRecords = $derived(preview?.data.reduce((sum, row) => sum + row.records, 0) ?? 0);

	// Purging data left by an earlier uninstall.
	let purging = $state<PluginData | null>(null);
	let purgeOpen = $state(false);
	let purgeError = $state<string | null>(null);

	function askPurge(data: PluginData) {
		purging = data;
		purgeError = null;
		purgeOpen = true;
	}

	async function confirmPurge() {
		if (!purging) return;
		working = true;
		purgeError = null;
		notice = null;
		try {
			const dropped = await purge.mutateAsync(purging.plugin);
			notice = `Dropped ${dropped.tables.length} table(s) and ${dropped.records} record(s) of ${dropped.plugin}.`;
			purgeOpen = false;
			await load(params.db);
		} catch (error) {
			purgeError = reportError(error, 'The data could not be purged.');
		} finally {
			working = false;
		}
	}

	$effect(() => {
		void load(params.db);
	});
</script>

{#snippet tables(data: PluginData[])}
	<ul class="max-h-56 space-y-2 overflow-y-auto rounded-md border border-border p-3 text-sm">
		{#each data as owned (owned.plugin)}
			<li>
				<p class="font-medium">
					{labelOf(owned.plugin)}
					<span class="font-normal text-muted-foreground">
						· {owned.tables.length} table(s), {owned.records} record(s)
					</span>
				</p>
				{#if owned.tables.length > 0}
					<ul class="mt-1 space-y-0.5 pl-3 font-mono text-xs text-muted-foreground">
						{#each owned.tables as table (table.table)}
							<li>{table.table} ({table.records})</li>
						{/each}
					</ul>
				{/if}
			</li>
		{/each}
	</ul>
{/snippet}

{#snippet chip(label: string, active: boolean, onclick: () => void)}
	<button
		type="button"
		class="h-8 rounded-chip px-3 text-xs transition-colors focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring {active
			? 'bg-secondary text-secondary-foreground'
			: 'bg-muted text-foreground hover:bg-layer-hover'}"
		aria-pressed={active}
		{onclick}>{label}</button
	>
{/snippet}

{#snippet status(dot: string, text: string, title?: string)}
	<!-- Carbon status indicator: a coloured dot and a word, never colour alone. -->
	<span class="inline-flex items-center gap-2 whitespace-nowrap" {title}>
		<span class="size-2 shrink-0 rounded-full {dot}"></span>{text}
	</span>
{/snippet}

<div class="flex min-h-0 w-full flex-1 flex-col gap-6">
	<p class="max-w-3xl text-sm text-muted-foreground">
		Disable switches a plugin off and keeps everything. Uninstall keeps its data; uninstall and
		purge also drops the tables its models created.
	</p>
	{#if notice}
		<!-- Carbon inline notifications: a coloured edge on the layer colour. -->
		<p class="border-l-[3px] border-l-success bg-card px-4 py-3 text-sm" role="status">{notice}</p>
	{/if}
	{#if failed && plugins && plugins.length > 0}
		<p class="border-l-[3px] border-l-destructive bg-card px-4 py-3 text-sm" role="alert">
			{failed}
		</p>
	{/if}
	{#if plugins === null}
		<div class="space-y-px">
			<Skeleton class="h-12 w-full" />
			{#each Array(5) as _, i (i)}
				<Skeleton class="h-16 w-full" />
			{/each}
		</div>
	{:else if failed && plugins.length === 0}
		<LoadFailed message={failed} onRetry={() => load(params.db)} />
	{:else if plugins.length === 0}
		<Empty
			icon="puzzle"
			title="No plugins installed"
			description="Install apps on this organization from the Apps page."
		/>
	{:else}
		<section aria-label="Installed plugins">
			<header class="mb-4 flex flex-wrap items-baseline gap-3">
				<h2 class="type-heading">Installed plugins</h2>
				<span class="type-label text-muted-foreground tabular-nums" aria-live="polite">
					{visible.length === plugins.length
						? plugins.length
						: `${visible.length} of ${plugins.length}`}
				</span>
			</header>
			{#if categories.length > 0}
				<div class="mb-4 flex flex-wrap gap-2" role="group" aria-label="Category">
					{@render chip('All', category === null, () => (category = null))}
					{#each categories as name (name)}
						{@render chip(
							name,
							category === name,
							() => (category = category === name ? null : name)
						)}
					{/each}
					{#if hasUncategorized}
						{@render chip('Other', category === '', () => (category = category === '' ? null : ''))}
					{/if}
				</div>
			{/if}
			<!-- Carbon table toolbar; with rows selected it becomes the batch-action bar. -->
			{#if selected.length > 0}
				<div
					class="flex h-12 items-center bg-primary text-primary-foreground"
					role="toolbar"
					aria-label="Selected plugins"
				>
					<span class="flex-1 px-4 text-sm">
						{selected.length}
						{selected.length === 1 ? 'plugin' : 'plugins'} selected
					</span>
					<button
						type="button"
						class="h-12 px-4 text-sm hover:bg-primary-hover focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-primary-foreground disabled:opacity-50"
						disabled={working}
						onclick={() => askRemove(selected, false)}>Uninstall</button
					>
					<button
						type="button"
						class="h-12 px-4 text-sm hover:bg-primary-hover focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-primary-foreground disabled:opacity-50"
						disabled={working}
						onclick={() => askRemove(selected, true)}>Uninstall and purge</button
					>
					<span class="h-6 w-px bg-primary-foreground/40" aria-hidden="true"></span>
					<button
						type="button"
						class="h-12 px-4 text-sm hover:bg-primary-hover focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-primary-foreground"
						onclick={() => (selected = [])}>Cancel</button
					>
				</div>
			{:else}
				<div class="flex h-12 items-center bg-card">
					<div class="relative h-full flex-1">
						<AppIcon
							name="search"
							class="pointer-events-none absolute top-1/2 left-4 z-10 size-4 -translate-y-1/2 text-muted-foreground"
						/>
						<Input
							type="search"
							placeholder="Search plugins"
							aria-label="Search plugins"
							class="h-12 border-b-0 bg-transparent pl-11"
							bind:value={query}
						/>
					</div>
				</div>
			{/if}
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head class="w-12">
							<input
								type="checkbox"
								aria-label="Select all"
								checked={allSelected}
								onchange={toggleAll}
								disabled={working || visible.length === 0}
							/>
						</Table.Head>
						<Table.Head>Plugin</Table.Head>
						<Table.Head class="hidden lg:table-cell">Category</Table.Head>
						<Table.Head class="hidden md:table-cell">Version</Table.Head>
						<Table.Head>Status</Table.Head>
						<Table.Head class="w-24 text-right">Enabled</Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each visible as plugin (plugin.name)}
						{@const Icon = iconRef(plugin.icon)}
						{@const accent = appAccent(plugin.name)}
						<Table.Row data-state={selected.includes(plugin.name) ? 'selected' : undefined}>
							<Table.Cell>
								<input
									type="checkbox"
									aria-label={`Select ${plugin.label}`}
									checked={selected.includes(plugin.name)}
									onchange={() => toggle(plugin.name)}
									disabled={working}
								/>
							</Table.Cell>
							<Table.Cell class="h-auto py-3 whitespace-normal">
								<div class="flex items-start gap-3" class:opacity-60={!plugin.is_enabled}>
									<span
										class="flex size-8 shrink-0 items-center justify-center overflow-hidden rounded-tile"
										style="background-color: color-mix(in oklab, {accent} 14%, transparent); color: {accent}"
										aria-hidden="true"
									>
										{#if plugin.logo_url}
											<img src={plugin.logo_url} alt="" class="size-6 object-contain" />
										{:else if Icon}
											<AppIcon name={Icon} class="size-4" />
										{:else}
											<span class="text-xs font-semibold"
												>{plugin.label.charAt(0).toUpperCase()}</span
											>
										{/if}
									</span>
									<div class="min-w-0">
										<p class="font-semibold">
											{plugin.label}
											{#if plugin.is_app}
												<span class="ml-1 rounded-chip bg-muted px-2 py-0.5 text-xs font-normal"
													>App</span
												>
											{/if}
										</p>
										<p class="font-mono text-xs text-muted-foreground">{plugin.name}</p>
										{#if plugin.description}
											<p class="mt-1 max-w-prose text-xs text-muted-foreground">
												{plugin.description}
											</p>
										{/if}
										{#if plugin.dependencies.length > 0 || plugin.dependents.length > 0}
											<p class="mt-1 text-xs text-muted-foreground">
												{#if plugin.dependencies.length > 0}
													Needs {plugin.dependencies.map(labelOf).join(', ')}.
												{/if}
												{#if plugin.dependents.length > 0}
													Needed by {plugin.dependents.map(labelOf).join(', ')}.
												{/if}
											</p>
										{/if}
									</div>
								</div>
							</Table.Cell>
							<Table.Cell class="hidden text-muted-foreground lg:table-cell">
								{plugin.category ?? 'Other'}
							</Table.Cell>
							<Table.Cell class="hidden font-mono text-xs md:table-cell"
								>v{plugin.version}</Table.Cell
							>
							<Table.Cell>
								{#if plugin.load_failure}
									{@render status('bg-destructive', 'Load failed', plugin.load_failure.message)}
								{:else if plugin.is_enabled}
									{@render status('bg-success', 'Enabled')}
								{:else}
									{@render status('bg-border-strong', 'Disabled')}
								{/if}
							</Table.Cell>
							<Table.Cell class="text-right">
								<Switch
									size="sm"
									aria-label={`${plugin.is_enabled ? 'Disable' : 'Enable'} ${plugin.label}`}
									bind:checked={() => plugin.is_enabled, (checked) => void flip(plugin, checked)}
									disabled={working || toggling !== null}
								/>
							</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
			{#if visible.length === 0}
				<p class="bg-card px-4 py-6 text-center text-sm text-muted-foreground">
					No plugins match.
					<button
						type="button"
						class="text-primary hover:underline"
						onclick={() => {
							query = '';
							category = null;
						}}>Clear filters</button
					>
				</p>
			{/if}
		</section>
	{/if}

	{#if plugins !== null && orphans.length > 0}
		<section aria-label="Orphaned data" class="pt-4">
			<header class="mb-2 flex items-baseline gap-3">
				<h2 class="type-heading">Orphaned data</h2>
				<span class="type-label text-muted-foreground tabular-nums">{orphans.length}</span>
			</header>
			<p class="mb-4 max-w-3xl text-sm text-muted-foreground">
				Data left by plugins uninstalled earlier. Installing a plugin again picks its data back up;
				purging drops it for good (the records are backed up first).
			</p>
			<Table.Root>
				<Table.Header>
					<Table.Row>
						<Table.Head>Plugin</Table.Head>
						<Table.Head>Tables</Table.Head>
						<Table.Head>Records</Table.Head>
						<Table.Head class="w-32"><span class="sr-only">Actions</span></Table.Head>
					</Table.Row>
				</Table.Header>
				<Table.Body>
					{#each orphans as data (data.plugin)}
						<Table.Row>
							<Table.Cell class="font-mono">{data.plugin}</Table.Cell>
							<Table.Cell class="tabular-nums">{data.tables.length}</Table.Cell>
							<Table.Cell class="tabular-nums">{data.records.toLocaleString()}</Table.Cell>
							<Table.Cell class="text-right">
								<Button
									size="sm"
									variant="ghost"
									class="text-destructive hover:bg-destructive hover:text-white"
									disabled={working}
									onclick={() => askPurge(data)}
								>
									Purge
									<AppIcon name="trash" data-icon="inline-end" />
								</Button>
							</Table.Cell>
						</Table.Row>
					{/each}
				</Table.Body>
			</Table.Root>
		</section>
	{/if}
</div>

<ConfirmDialog
	bind:open={removeOpen}
	title={removeTitle}
	description={removing?.purge
		? 'Every table these plugins’ models created is dropped. The records are written to purge-backups first, but this cannot be undone from the desk.'
		: 'Their data is kept and comes back if you install them again.'}
	confirmLabel={removing?.purge ? 'Uninstall and purge' : 'Uninstall'}
	destructive={removing?.purge ?? false}
	typeToConfirm={removing?.purge ? params.db : null}
	busy={working}
	disabled={preview === null}
	error={removeError}
	onConfirm={confirmRemove}
>
	{#if previewError}
		<p class="text-sm text-destructive" role="alert">{previewError}</p>
	{:else if preview === null}
		<Skeleton class="h-16 w-full rounded-md" />
	{:else}
		{#if preview.plan.length > 1}
			<p class="text-sm text-muted-foreground">
				Removed in this order: {preview.plan.map((row) => labelOf(row.name)).join(', ')}.
			</p>
		{/if}
		{#if preview.data.some((row) => row.tables.length > 0)}
			<p class="text-sm">
				{removing?.purge ? 'Will drop' : 'Keeps'}
				{previewRecords} record(s):
			</p>
			{@render tables(preview.data.filter((row) => row.tables.length > 0))}
		{:else}
			<p class="text-sm text-muted-foreground">These plugins have no data of their own.</p>
		{/if}
	{/if}
</ConfirmDialog>

<ConfirmDialog
	bind:open={purgeOpen}
	title={`Purge the data of ${purging?.plugin ?? ''}?`}
	description="The tables below are dropped. The records are written to purge-backups first."
	confirmLabel="Purge"
	destructive
	typeToConfirm={params.db}
	busy={working}
	error={purgeError}
	onConfirm={confirmPurge}
>
	{#if purging}
		{@render tables([purging])}
	{/if}
</ConfirmDialog>
