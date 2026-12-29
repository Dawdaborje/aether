<script lang="ts">
	import { tabName } from '$lib/components/layout/pageTrail.svelte';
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
	import { iconRef } from '$lib/icons';
	import { appAccent } from '$lib/apps/accent';
	import InstallAppsModal from '$lib/components/apps/InstallAppsModal.svelte';
	import UpgradeAppsModal from '$lib/components/apps/UpgradeAppsModal.svelte';
	import PluginDetailModal from '$lib/components/apps/PluginDetailModal.svelte';
	import * as Dialog from '$lib/components/ui/dialog/index.js';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import * as Tabs from '$lib/components/ui/tabs';
	import { categoriesOf, categoryLabel, labelCounts } from '$lib/apps/categories';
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
	const VIEWS = ['workspaces', 'apps'] as const;
	type View = (typeof VIEWS)[number];
	/** What the side list filters by: the plugins' workspaces, or their categories. */
	let view = $state<View>(choiceParam(page.url.searchParams, 'view', VIEWS, 'workspaces'));
	/** Workspaces or categories currently checked. Empty = show every plugin (the default). */
	let selectedCategories = $state<string[]>(
		(page.url.searchParams.get('category') ?? '').split(',').filter(Boolean)
	);
	let query = $state(textParam(page.url.searchParams, 'q'));
	const STATUSES = ['all', 'installed', 'available'] as const;
	type Status = (typeof STATUSES)[number];
	let status = $state<Status>(choiceParam(page.url.searchParams, 'status', STATUSES, 'all'));
	syncFilters(() => ({
		q: query,
		view: view === 'workspaces' ? '' : view,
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

	/** Where the open tab lists a plugin: its workspace, or each of its categories. */
	const labelsOf = (group: CatalogPluginGroup): string[] =>
		view === 'workspaces'
			? [categoryLabel(group.latest.category, group.latest.category_label)]
			: categoriesOf(group.latest);

	const categories = $derived(labelCounts(groups, labelsOf));
	const listName = $derived(view === 'workspaces' ? 'Workspaces' : 'Categories');

	/** Installed (any version) in an organization. */
	const isInstalled = (group: CatalogPluginGroup) =>
		group.versions.some((plugin) => plugin.installed_in.length > 0);

	const installedCount = $derived(groups.filter(isInstalled).length);

	const visible = $derived.by(() => {
		const chosen = selectedCategories.length === 0 ? null : new Set(selectedCategories);
		return groups.filter((group) => {
			if (chosen && !labelsOf(group).some((label) => chosen.has(label))) return false;
			if (status !== 'all' && isInstalled(group) !== (status === 'installed')) return false;
			return group.versions.some((plugin) => matchPlugin(plugin, query));
		});
	});

	/** The visible plugins under their workspace or categories, in rail order. */
	const sections = $derived.by(() => {
		const order = new Map(categories.map((c, i) => [c.label, i]));
		const map = new Map<string, CatalogPluginGroup[]>();
		for (const group of visible) {
			for (const label of labelsOf(group)) {
				if (selectedCategories.length > 0 && !selectedCategories.includes(label)) continue;
				map.set(label, [...(map.get(label) ?? []), group]);
			}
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

	/** Install every plugin in the given workspaces or categories (or the sidebar filter selection). */
	function startInstallListed(labels = selectedCategories) {
		const byWorkspace = view === 'workspaces';
		installWorkspaces = byWorkspace ? [...labels] : [];
		installSeed = byWorkspace
			? []
			: groups
					.filter((group) => labelsOf(group).some((label) => labels.includes(label)))
					.map((group) => `${group.name}@${group.latest.version}`);
		installing = true;
	}

	function showView(next: string) {
		view = next as View;
		selectedCategories = [];
	}

	tabName(() => 'Apps');
</script>

<Tabs.Root value={view} onValueChange={showView} class="flex min-h-0 w-full flex-1 flex-col gap-0">
	<header
		class="flex flex-wrap items-end justify-between gap-x-6 gap-y-4 border-b border-border px-4 pt-6 md:px-8"
	>
		<div class="min-w-0 flex-1 basis-72">
			<p class="type-label text-muted-foreground">Plugin catalog</p>
			<h1 class="mt-1 text-3xl leading-tight font-light">Apps</h1>
			<p class="mt-1 text-sm text-muted-foreground">
				Members open installed apps from
				<a class="text-primary hover:underline" href={resolve('/apps')}>the app launcher</a>.
			</p>
			<!-- The status filter, as Carbon line tabs that carry their counts. -->
			<div class="mt-6 flex gap-8" role="group" aria-label="Show">
				{#each [['all', 'All plugins', groups.length], ['installed', 'Installed', installedCount], ['available', 'Not installed', groups.length - installedCount]] as const as [value, label, count] (value)}
					<button
						type="button"
						class="-mb-px flex flex-col items-start border-b-2 pb-3 text-left transition-colors focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring {status ===
						value
							? 'border-primary text-foreground'
							: 'border-transparent text-muted-foreground hover:border-border-strong hover:text-foreground'}"
						aria-pressed={status === value}
						onclick={() => (status = value)}
					>
						<span class="text-2xl leading-8 font-light tabular-nums"
							>{catalog === null ? '–' : count}</span
						>
						<span class="type-label {status === value ? 'font-semibold' : ''}">{label}</span>
					</button>
				{/each}
				{#if plugins.length !== groups.length}
					<span class="flex flex-col pb-3 text-muted-foreground">
						<span class="text-2xl leading-8 font-light tabular-nums">{plugins.length}</span>
						<span class="type-label">Revisions</span>
					</span>
				{/if}
			</div>
		</div>
		<input
			bind:this={zipInput}
			type="file"
			accept=".zip,application/zip"
			class="sr-only"
			onchange={onZipChosen}
		/>
		<div class="flex flex-wrap items-center gap-2 pb-6">
			<DropdownMenu.Root>
				<DropdownMenu.Trigger>
					{#snippet child({ props })}
						<Button {...props} size="sm" variant="ghost" disabled={reloading || uploading}>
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
			<Button size="sm" variant="secondary" onclick={() => (upgrading = true)}>Upgrade apps</Button>
			<Button size="sm" onclick={() => startInstall()}>Install apps</Button>
		</div>
	</header>

	<Tabs.List variant="line" class="shrink-0 md:px-4">
		<Tabs.Trigger value="workspaces" class="flex-none">Workspaces</Tabs.Trigger>
		<Tabs.Trigger value="apps" class="flex-none">Apps</Tabs.Trigger>
	</Tabs.List>

	<Tabs.Content value={view} class="flex min-h-0 flex-1">
		<aside
			class="hidden w-64 shrink-0 flex-col border-r border-border md:flex"
			aria-label={listName}
		>
			<div class="flex items-center justify-between gap-2 px-4 pt-6 pb-2">
				<h2 class="text-sm font-semibold">{listName}</h2>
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
			<ul class="flex-1 overflow-y-auto pb-4">
				{#each categories as category (category.label)}
					<li
						class="group flex items-center gap-1 border-l-[3px] hover:bg-layer-hover {selectedCategories.includes(
							category.label
						)
							? 'border-l-primary bg-layer-hover'
							: 'border-l-transparent'}"
					>
						<label
							class="flex min-w-0 flex-1 cursor-pointer items-center gap-3 py-2 pr-2 pl-[calc(1rem-3px)] text-sm"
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
							class="mr-2 shrink-0 px-1.5 py-0.5 text-xs text-primary opacity-0 group-hover:opacity-100 hover:underline focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-ring"
							title={`Install all ${category.label} plugins`}
							onclick={() => startInstallListed([category.label])}
						>
							Install
						</button>
					</li>
				{/each}
				{#if categories.length === 0 && catalog !== null}
					<li class="px-4 py-2 text-xs text-muted-foreground">No {listName.toLowerCase()} yet.</li>
				{/if}
			</ul>
		</aside>

		<div class="min-w-0 flex-1 overflow-y-auto px-4 py-6 md:px-8">
			<!-- Mobile category filters -->
			<div class="mb-4 flex flex-wrap gap-2 md:hidden">
				{#each categories as category (category.label)}
					<label
						class="inline-flex cursor-pointer items-center gap-1.5 rounded-chip border border-border px-3 py-1 text-xs {selectedCategories.includes(
							category.label
						)
							? 'border-primary bg-layer-hover'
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

			<div class="mb-8 flex flex-wrap items-center gap-2">
				<div class="relative w-full max-w-md">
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
				{#each selectedCategories as label (label)}
					<button
						type="button"
						class="inline-flex items-center gap-1.5 rounded-chip bg-secondary py-1 pr-2 pl-3 text-xs text-secondary-foreground hover:bg-secondary-hover"
						aria-label={`Remove the ${label} filter`}
						onclick={() => toggleCategory(label)}
					>
						{label}
						<AppIcon name="close" class="size-3.5" />
					</button>
				{/each}
				{#if selectedCategories.length > 0}
					<Button size="sm" variant="ghost" onclick={() => startInstallListed()}>
						Install {selectedCategories.length === 1
							? `all ${selectedCategories[0]}`
							: `${selectedCategories.length} ${listName.toLowerCase()}`}
					</Button>
				{/if}
				{#if catalog !== null && !loadError && groups.length > 0}
					<span class="ml-auto text-xs text-muted-foreground" aria-live="polite">
						{visible.length === groups.length
							? `${groups.length} plugin${groups.length === 1 ? '' : 's'}`
							: `${visible.length} of ${groups.length} plugins`}
					</span>
				{/if}
			</div>

			{#if catalog === null}
				<div class="grid grid-cols-[repeat(auto-fill,minmax(19rem,1fr))] gap-4">
					{#each Array(12) as _, i (i)}
						<Skeleton class="h-44 w-full rounded-card" />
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
				<div class="space-y-10">
					{#each sections as section (section.label)}
						<section aria-label={section.label}>
							<header class="mb-4 flex items-baseline gap-3 border-b border-border pb-2">
								<h2 class="type-heading">{section.label}</h2>
								<span class="type-label text-muted-foreground tabular-nums">
									{section.list.length} plugin{section.list.length === 1 ? '' : 's'}
								</span>
								<span class="flex-1"></span>
								{#if section.list.some((group) => !isInstalled(group))}
									<Button
										variant="ghost"
										size="sm"
										class="h-8 text-primary"
										onclick={() => startInstallListed([section.label])}
									>
										Install all
										<AppIcon name="arrow-right" data-icon="inline-end" />
									</Button>
								{/if}
							</header>
							<ul class="grid grid-cols-[repeat(auto-fill,minmax(19rem,1fr))] gap-4">
								{#each section.list as group (group.name)}
									{@const plugin = group.latest}
									{@const Icon = iconRef(plugin.icon)}
									{@const installed = isInstalled(group)}
									{@const problem = groupLoadProblem(group)}
									{@const accent = appAccent(plugin.name)}
									<li
										class="relative flex flex-col rounded-card bg-card transition-colors hover:bg-layer-hover"
									>
										<!-- Carbon's clickable tile: the whole tile opens the details. -->
										<button
											type="button"
											class="flex flex-1 flex-col items-start gap-4 p-4 pb-2 text-left after:absolute after:inset-0 focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-ring"
											aria-label={`Details of ${plugin.label}`}
											onclick={() => openDetail(group)}
										>
											<span
												class="flex size-12 shrink-0 items-center justify-center overflow-hidden rounded-tile"
												style="background-color: color-mix(in oklab, {accent} 14%, transparent); color: {accent}"
												aria-hidden="true"
											>
												{#if plugin.logo_url}
													<img src={plugin.logo_url} alt="" class="size-9 object-contain" />
												{:else if Icon}
													<AppIcon name={Icon} class="size-6" />
												{:else}
													<span class="text-lg font-semibold"
														>{plugin.label.charAt(0).toUpperCase()}</span
													>
												{/if}
											</span>
											<span class="min-w-0 self-stretch">
												<span class="block truncate text-base font-semibold">{plugin.label}</span>
												<span class="mt-1 line-clamp-2 text-sm text-muted-foreground">
													{plugin.description ?? plugin.app_description ?? plugin.name}
												</span>
											</span>
										</button>
										<div class="flex h-12 items-center gap-2 px-4 text-xs">
											<span class="font-mono text-muted-foreground" title={plugin.version}
												>v{shownVersion(group)}</span
											>
											{#if group.versions.length > 1}
												<span class="text-muted-foreground">· {group.versions.length} versions</span
												>
											{/if}
											<span class="flex-1"></span>
											{#if problem}
												<!-- Carbon status indicator: a coloured dot and a word, never colour alone. -->
												<span class="flex items-center gap-1.5 text-destructive" title={problem}>
													<span class="size-2 rounded-full bg-destructive"></span>Load failed
												</span>
											{:else if installed}
												<span class="flex items-center gap-1.5 text-foreground">
													<span class="size-2 rounded-full bg-success"></span>Installed
												</span>
											{/if}
											{#if !installed}
												<!-- Above the tile's full-size button, so it installs instead of opening details. -->
												<Button
													size="sm"
													variant="ghost"
													class="relative z-10 -mr-2 h-8 text-primary"
													onclick={() => startInstall(plugin)}
												>
													Install
													<AppIcon name="plus" data-icon="inline-end" />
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
	</Tabs.Content>
</Tabs.Root>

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
