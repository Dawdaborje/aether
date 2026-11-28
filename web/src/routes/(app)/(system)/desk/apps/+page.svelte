<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { page } from '$app/state';
	import { choiceParam, textParam } from '$lib/url/filterParams';
	import { syncFilters } from '$lib/url/syncFilters.svelte';
	import { onMount } from 'svelte';
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import * as DropdownMenu from '$lib/components/ui/dropdown-menu/index.js';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { loadFailure } from '$lib/errors/report';
	import { Empty } from '$lib/components/ui/empty';
	import { Badge } from '$lib/components/ui/badge';
	import { iconRef } from '$lib/icons';
	import InstallAppsModal from '$lib/components/apps/InstallAppsModal.svelte';
	import UpgradeAppsModal from '$lib/components/apps/UpgradeAppsModal.svelte';
	import PluginDetailModal from '$lib/components/apps/PluginDetailModal.svelte';
	import * as Dialog from '$lib/components/ui/dialog/index.js';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { OTHER_CATEGORY, categoryLabel } from '$lib/apps/categories';
	import {
		fetchCatalog,
		reloadCatalog,
		uploadCatalogZip,
		type CatalogPlugin
	} from '$lib/apps/catalogApi';
	import {
		groupCatalogByName,
		groupLoadProblem,
		type CatalogPluginGroup
	} from '$lib/apps/catalogGroup';
	import { matchPlugin } from '$lib/apps/matchPlugin';
	import { pageError } from '$lib/pages/pageContext.svelte';
	import { currentSystemNavParent } from '$lib/systemStore';
	import { resolve } from '$app/paths';

	let installing = $state(false);
	let installSeed = $state<string[]>([]);
	let installWorkspaces = $state<string[]>([]);
	const client = useQueryClient();
	const catalogQuery = createQuery(() => ({ queryKey: ['catalog'], queryFn: fetchCatalog }));
	const catalog = $derived<CatalogPlugin[] | null>(
		catalogQuery.isError ? [] : (catalogQuery.data ?? null)
	);
	const loadError = $derived(
		catalogQuery.error ? loadFailure(catalogQuery.error, 'The catalog could not be loaded.') : null
	);
	const reloadMutation = createMutation(() => ({
		mutationFn: (apply: boolean) => reloadCatalog(undefined, { apply }),
		onSuccess: () => client.invalidateQueries({ queryKey: ['catalog'] })
	}));
	const uploadMutation = createMutation(() => ({
		mutationFn: (file: File) => uploadCatalogZip(file),
		onSuccess: () => client.invalidateQueries({ queryKey: ['catalog'] })
	}));
	/** Why the catalog could not be loaded; null when it did. */
	/** Category keys currently checked. Empty = show every plugin (the default). */
	let selectedCategories = $state<string[]>(
		(page.url.searchParams.get('category') ?? '').split(',').filter(Boolean)
	);
	let query = $state(textParam(page.url.searchParams, 'q'));
	const STATUSES = ['all', 'installed', 'available'] as const;
	type Status = (typeof STATUSES)[number];
	let status = $state<Status>(choiceParam(page.url.searchParams, 'status', STATUSES, 'all'));
	syncFilters(() => ({
		q: query,
		category: selectedCategories.join(','),
		status: status === 'all' ? '' : status
	}));
	let detailVersions = $state<CatalogPlugin[]>([]);
	let detailOpen = $state(false);
	let reloading = $state(false);
	let uploading = $state(false);
	/** What the last reload or upload did; shown in a dialog until dismissed. */
	let actionMessage = $state<string | null>(null);
	let messageOpen = $state(false);
	let zipInput: HTMLInputElement | undefined = $state();

	onMount(() => {
		currentSystemNavParent.set('apps');
	});

	async function load() {
		await catalogQuery.refetch();
	}

	function summarizeLoad(
		loaded: { name: string; created: boolean }[],
		applied: { ok: boolean; plugin: string; organization: string; error: string | null }[] = [],
		upgraded = true
	): string {
		const created = loaded.filter((row) => row.created).length;
		const unchanged = loaded.length - created;
		const parts: string[] = [];
		if (created) parts.push(`${created} new revision${created === 1 ? '' : 's'}`);
		if (unchanged) parts.push(`${unchanged} unchanged`);
		if (parts.length === 0) return 'No packages loaded.';
		let text = `Loaded ${loaded.length} package${loaded.length === 1 ? '' : 's'} (${parts.join(', ')}).`;
		if (!upgraded)
			text +=
				' Organizations were not changed: use Reload & upgrade to move them to the new revisions.';
		const moved = applied.filter((row) => row.ok).length;
		if (moved)
			text += ` Upgraded ${moved} installed module${moved === 1 ? '' : 's'} in your organizations.`;
		const failed = applied.filter((row) => !row.ok);
		if (failed.length) {
			text += ` Could not upgrade ${failed
				.map((row) => `${row.plugin} in ${row.organization}: ${row.error}`)
				.join('; ')}.`;
		}
		return text;
	}

	/** Surface a failure in the shared error modal rather than inline text. */
	function showError(error: unknown, fallback: string, fn: string) {
		pageError.current = {
			kind: 'validation',
			status: 0,
			message: error instanceof Error && error.message ? error.message : fallback,
			plugin: 'aether',
			fn
		};
	}

	async function onReload(apply = false) {
		reloading = true;
		actionMessage = null;
		try {
			const result = await reloadMutation.mutateAsync(apply);
			actionMessage = summarizeLoad(result.loaded, result.applied, apply);
			messageOpen = true;
		} catch (error) {
			showError(error, 'Could not reload the catalog', 'reload');
		} finally {
			reloading = false;
		}
	}

	async function onZipChosen(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		const file = input.files?.[0];
		input.value = '';
		if (!file) return;
		uploading = true;
		actionMessage = null;
		try {
			const result = await uploadMutation.mutateAsync(file);
			actionMessage = summarizeLoad(result.loaded, result.applied, false);
			messageOpen = true;
		} catch (error) {
			showError(error, 'Could not upload the zip', 'upload');
		} finally {
			uploading = false;
		}
	}

	const plugins = $derived(catalog ?? []);
	const groups = $derived(groupCatalogByName(plugins));

	const categories = $derived.by(() => {
		const counts = new Map<string, number>();
		for (const group of groups) {
			const key = categoryLabel(group.latest.category, group.latest.category_label);
			counts.set(key, (counts.get(key) ?? 0) + 1);
		}
		return [...counts.entries()]
			.sort(([a], [b]) => {
				if (a === OTHER_CATEGORY) return 1;
				if (b === OTHER_CATEGORY) return -1;
				return a.localeCompare(b);
			})
			.map(([label, count]) => ({ label, count }));
	});

	/** Installed (any version) in an organization. */
	const isInstalled = (group: CatalogPluginGroup) =>
		group.versions.some((plugin) => plugin.installed_in.length > 0);

	const installedCount = $derived(groups.filter(isInstalled).length);

	const visible = $derived.by(() => {
		const chosen = selectedCategories.length === 0 ? null : new Set(selectedCategories);
		return groups.filter((group) => {
			if (chosen && !chosen.has(categoryLabel(group.latest.category, group.latest.category_label)))
				return false;
			if (status !== 'all' && isInstalled(group) !== (status === 'installed')) return false;
			return group.versions.some((plugin) => matchPlugin(plugin, query));
		});
	});

	/** The visible plugins under their category, in rail order. */
	const sections = $derived.by(() => {
		const order = new Map(categories.map((c, i) => [c.label, i]));
		const map = new Map<string, CatalogPluginGroup[]>();
		for (const group of visible) {
			const label = categoryLabel(group.latest.category, group.latest.category_label);
			map.set(label, [...(map.get(label) ?? []), group]);
		}
		return [...map.entries()]
			.sort(([a], [b]) => (order.get(a) ?? 0) - (order.get(b) ?? 0))
			.map(([label, list]) => ({ label, list }));
	});

	/** The installed version, else the newest. */
	const shownVersion = (group: CatalogPluginGroup) =>
		(group.versions.find((plugin) => plugin.installed_in.length > 0) ?? group.latest).version.split(
			'+'
		)[0];

	function toggleCategory(label: string) {
		selectedCategories = selectedCategories.includes(label)
			? selectedCategories.filter((item) => item !== label)
			: [...selectedCategories, label];
	}

	function openDetail(group: CatalogPluginGroup) {
		detailVersions = group.versions;
		detailOpen = true;
	}

	let upgrading = $state(false);

	function startInstall(plugin?: CatalogPlugin) {
		installSeed = plugin ? [`${plugin.name}@${plugin.version}`] : [];
		installWorkspaces = [];
		installing = true;
	}

	/** Install every plugin in the given workspaces (or the sidebar filter selection). */
	function startInstallWorkspaces(labels?: string[]) {
		const workspaces = labels ?? selectedCategories;
		if (workspaces.length === 0) {
			startInstall();
			return;
		}
		installSeed = [];
		installWorkspaces = [...workspaces];
		installing = true;
	}
</script>

<div class="flex min-h-0 w-full flex-1 flex-col">
	<header
		class="flex flex-wrap items-center justify-between gap-x-6 gap-y-3 border-b border-border px-4 py-4 md:px-6"
	>
		<div class="min-w-0 flex-1 basis-72">
			<h1 class="text-lg font-semibold tracking-tight">Apps</h1>
			<p class="text-sm text-muted-foreground">
				{#if catalog === null}
					Loading the catalog…
				{:else}
					{groups.length} plugin{groups.length === 1 ? '' : 's'} in the catalog.
				{/if}
				Members open installed apps from
				<a class="underline underline-offset-2" href={resolve('/apps')}>the app launcher</a>.
			</p>
		</div>
		<input
			bind:this={zipInput}
			type="file"
			accept=".zip,application/zip"
			class="sr-only"
			onchange={onZipChosen}
		/>
		<div class="flex flex-wrap items-center gap-2">
			<DropdownMenu.Root>
				<DropdownMenu.Trigger>
					{#snippet child({ props })}
						<Button {...props} size="sm" variant="outline" disabled={reloading || uploading}>
							{reloading ? 'Reloading…' : uploading ? 'Uploading…' : 'Update catalog'}
							<AppIcon name="chevron-down" class="size-4" data-icon="inline-end" />
						</Button>
					{/snippet}
				</DropdownMenu.Trigger>
				<DropdownMenu.Content align="end" class="w-80">
					<DropdownMenu.Item
						class="h-auto flex-col items-start gap-0 py-2.5"
						onclick={() => void onReload()}
					>
						<span>Reload from disk</span>
						<span class="text-xs text-muted-foreground"
							>Read the plugin folders from aether.toml again.</span
						>
					</DropdownMenu.Item>
					<DropdownMenu.Item
						class="h-auto flex-col items-start gap-0 py-2.5"
						onclick={() => void onReload(true)}
					>
						<span>Reload and upgrade organizations</span>
						<span class="text-xs text-muted-foreground">
							Also move every organization with a changed plugin to its new revision.
						</span>
					</DropdownMenu.Item>
					<DropdownMenu.Separator />
					<DropdownMenu.Item
						class="h-auto flex-col items-start gap-0 py-2.5"
						onclick={() => zipInput?.click()}
					>
						<span>Upload a zip…</span>
						<span class="text-xs text-muted-foreground"
							>Add a plugin package without touching the server's disk.</span
						>
					</DropdownMenu.Item>
				</DropdownMenu.Content>
			</DropdownMenu.Root>
			<Button size="sm" variant="outline" onclick={() => (upgrading = true)}>Upgrade apps</Button>
			<Button size="sm" onclick={() => startInstall()}>Install apps</Button>
		</div>
	</header>

	<div class="flex min-h-0 flex-1">
		<aside
			class="hidden w-64 shrink-0 flex-col border-r border-border bg-muted/20 md:flex"
			aria-label="Categories"
		>
			<div class="flex items-center justify-between gap-2 px-4 py-3">
				<h2 class="text-xs font-medium tracking-wide text-muted-foreground uppercase">
					Categories
				</h2>
				{#if selectedCategories.length > 0}
					<button
						type="button"
						class="text-xs text-primary hover:underline"
						onclick={() => (selectedCategories = [])}
					>
						Clear
					</button>
				{/if}
			</div>
			<ul class="flex-1 space-y-0.5 overflow-y-auto px-2 pb-4">
				{#each categories as category (category.label)}
					<li class="group flex items-center gap-1 rounded-md hover:bg-accent">
						<label
							class="flex min-w-0 flex-1 cursor-pointer items-center gap-2 px-2 py-1.5 text-sm"
						>
							<input
								type="checkbox"
								class="rounded-sm"
								checked={selectedCategories.includes(category.label)}
								onchange={() => toggleCategory(category.label)}
							/>
							<span class="min-w-0 flex-1 leading-snug break-words" title={category.label}
								>{category.label}</span
							>
							<span class="text-xs text-muted-foreground tabular-nums">{category.count}</span>
						</label>
						<button
							type="button"
							class="mr-1 shrink-0 rounded px-1.5 py-0.5 text-xs font-medium text-primary opacity-0 group-hover:opacity-100 hover:bg-primary/10 focus-visible:opacity-100"
							title={`Install all ${category.label} plugins`}
							onclick={() => startInstallWorkspaces([category.label])}
						>
							Install
						</button>
					</li>
				{/each}
				{#if categories.length === 0 && catalog !== null}
					<li class="px-2 py-1.5 text-xs text-muted-foreground">No categories yet.</li>
				{/if}
			</ul>
		</aside>

		<div class="min-w-0 flex-1 overflow-y-auto px-4 py-4 md:px-6">
			<!-- Mobile category filters -->
			<div class="mb-4 flex flex-wrap gap-2 md:hidden">
				{#each categories as category (category.label)}
					<label
						class="inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-border px-2 py-1 text-xs {selectedCategories.includes(
							category.label
						)
							? 'bg-accent'
							: ''}"
					>
						<input
							type="checkbox"
							class="rounded-sm"
							checked={selectedCategories.includes(category.label)}
							onchange={() => toggleCategory(category.label)}
						/>
						{category.label}
						<span class="text-muted-foreground">({category.count})</span>
					</label>
				{/each}
			</div>

			<div class="mb-4 flex flex-wrap items-center gap-2">
				<div class="relative w-full max-w-sm">
					<AppIcon
						name="search"
						class="pointer-events-none absolute top-1/2 left-3 z-10 size-4 -translate-y-1/2 text-muted-foreground"
					/>
					<Input
						bind:value={query}
						type="search"
						placeholder="Search by name, category or description"
						aria-label="Search plugins"
						class="pl-9"
					/>
				</div>
				<div
					class="inline-flex rounded-md border border-border p-0.5 text-xs"
					role="group"
					aria-label="Show"
				>
					{#each [['all', 'All', groups.length], ['installed', 'Installed', installedCount], ['available', 'Not installed', groups.length - installedCount]] as const as [value, label, count] (value)}
						<button
							type="button"
							class="rounded-[5px] px-2.5 py-1 transition-colors {status === value
								? 'bg-primary text-primary-foreground'
								: 'text-muted-foreground hover:text-foreground'}"
							aria-pressed={status === value}
							onclick={() => (status = value)}
						>
							{label}
							<span class="ml-0.5 tabular-nums opacity-75">{catalog === null ? '' : count}</span>
						</button>
					{/each}
				</div>
				{#each selectedCategories as label (label)}
					<button
						type="button"
						class="inline-flex items-center gap-1.5 rounded-sm border border-border bg-accent px-2 py-1 text-xs"
						aria-label={`Remove the ${label} filter`}
						onclick={() => toggleCategory(label)}
					>
						{label} <span aria-hidden="true">×</span>
					</button>
				{/each}
				{#if selectedCategories.length > 0}
					<Button size="sm" variant="outline" onclick={() => startInstallWorkspaces()}>
						Install {selectedCategories.length === 1
							? `all ${selectedCategories[0]}`
							: `${selectedCategories.length} workspaces`}
					</Button>
				{/if}
				{#if catalog !== null && !loadError && groups.length > 0}
					<span class="ml-auto text-xs text-muted-foreground" aria-live="polite">
						{visible.length === groups.length
							? `${groups.length} plugin${groups.length === 1 ? '' : 's'}`
							: `${visible.length} of ${groups.length} plugins`}
						{#if plugins.length !== groups.length}· {plugins.length} revisions{/if}
					</span>
				{/if}
			</div>

			{#if catalog === null}
				<div class="grid grid-cols-[repeat(auto-fill,minmax(19rem,1fr))] gap-3">
					{#each Array(12) as _, i (i)}
						<Skeleton class="h-32 w-full" />
					{/each}
				</div>
			{:else if loadError}
				<LoadFailed message={loadError} onRetry={load} />
			{:else if groups.length === 0}
				<Empty
					icon="package-open"
					title="No plugins loaded"
					description="Open Update catalog and choose Reload from disk (the plugin folders in aether.toml) or Upload a zip. From a terminal, run aether --load-plugins."
				/>
			{:else if visible.length === 0}
				<p class="text-sm text-muted-foreground">
					No plugins match
					{#if query.trim()}
						“{query.trim()}”
					{:else}
						these filters
					{/if}.
					<button
						type="button"
						class="text-primary underline underline-offset-2"
						onclick={() => {
							selectedCategories = [];
							query = '';
							status = 'all';
						}}
					>
						Clear filters
					</button>
				</p>
			{:else}
				<div class="space-y-8">
					{#each sections as section (section.label)}
						<section aria-label={section.label}>
							<header class="mb-3 flex items-baseline gap-3">
								<h2 class="text-sm font-semibold">{section.label}</h2>
								<span class="text-xs text-muted-foreground tabular-nums">
									{section.list.length} plugin{section.list.length === 1 ? '' : 's'}
								</span>
								<span class="flex-1"></span>
								{#if section.list.some((group) => !isInstalled(group))}
									<Button
										variant="ghost"
										size="sm"
										class="h-7 text-xs"
										onclick={() => startInstallWorkspaces([section.label])}
									>
										Install all
									</Button>
								{/if}
							</header>
							<ul class="grid grid-cols-[repeat(auto-fill,minmax(19rem,1fr))] gap-3">
								{#each section.list as group (group.name)}
									{@const plugin = group.latest}
									{@const Icon = iconRef(plugin.icon)}
									{@const installed = isInstalled(group)}
									{@const problem = groupLoadProblem(group)}
									<li
										class="flex flex-col rounded-lg border border-border bg-card transition-colors hover:border-foreground/25"
									>
										<button
											type="button"
											class="flex flex-1 items-start gap-3 rounded-t-lg p-3 text-left focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
											aria-label={`Details of ${plugin.label}`}
											onclick={() => openDetail(group)}
										>
											<span
												class="flex size-10 shrink-0 items-center justify-center overflow-hidden rounded-md bg-primary/10 text-primary"
												aria-hidden="true"
											>
												{#if plugin.logo_url}
													<img src={plugin.logo_url} alt="" class="size-10 object-contain" />
												{:else if Icon}
													<AppIcon name={Icon} class="size-5" />
												{:else}
													<span class="text-sm font-semibold"
														>{plugin.label.charAt(0).toUpperCase()}</span
													>
												{/if}
											</span>
											<span class="min-w-0 flex-1">
												<span class="block truncate text-sm font-medium">{plugin.label}</span>
												<span class="line-clamp-2 text-xs text-muted-foreground">
													{plugin.description ?? plugin.app_description ?? plugin.name}
												</span>
											</span>
										</button>
										<div
											class="flex items-center gap-2 border-t border-border/60 px-3 py-2 text-xs"
										>
											<span class="font-mono text-muted-foreground" title={plugin.version}
												>v{shownVersion(group)}</span
											>
											{#if group.versions.length > 1}
												<span class="text-muted-foreground">· {group.versions.length} versions</span
												>
											{/if}
											<span class="flex-1"></span>
											{#if problem}
												<Badge variant="destructive" title={problem}>Load failed</Badge>
											{/if}
											{#if installed}
												<Badge variant="secondary">Installed</Badge>
											{:else}
												<Button
													size="sm"
													variant="outline"
													class="h-6 px-2 text-xs"
													onclick={() => startInstall(plugin)}
												>
													Install
												</Button>
											{/if}
										</div>
									</li>
								{/each}
							</ul>
						</section>
					{/each}
				</div>
			{/if}
		</div>
	</div>
</div>

<PluginDetailModal
	bind:open={detailOpen}
	versions={detailVersions}
	catalog={plugins}
	onInstall={(plugin) => startInstall(plugin)}
/>
<UpgradeAppsModal bind:open={upgrading} />
<InstallAppsModal
	bind:open={installing}
	preselected={installSeed}
	preselectedWorkspaces={installWorkspaces}
/>

<Dialog.Root bind:open={messageOpen}>
	<Dialog.Content class="sm:max-w-md">
		<Dialog.Header>
			<Dialog.Title>Catalog updated</Dialog.Title>
			<Dialog.Description class="text-left">{actionMessage}</Dialog.Description>
		</Dialog.Header>
		<Dialog.Footer>
			<Button onclick={() => (messageOpen = false)}>OK</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
