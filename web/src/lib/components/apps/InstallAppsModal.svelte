<script lang="ts">
	import { TableSkeleton } from '$lib/components/ui/skeleton';
	import * as Dialog from '$lib/components/ui/dialog/index.js';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Badge } from '$lib/components/ui/badge';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { appsStore } from '$lib/apps/appsStore.svelte';
	import { OTHER_CATEGORY, categoryLabel } from '$lib/apps/categories';
	import {
		fetchCatalog,
		installApps,
		type CatalogPlugin,
		type InstallOutcome
	} from '$lib/apps/catalogApi';
	import { groupCatalogByName } from '$lib/apps/catalogGroup';
	import { matchPlugin } from '$lib/apps/matchPlugin';
	import { iconRef } from '$lib/icons';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import OrgPicker from '$lib/components/apps/OrgPicker.svelte';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';

	let {
		open = $bindable(false),
		preselected = [],
		preselectedWorkspaces = []
	}: {
		open?: boolean;
		/** `name@version` keys to check when the modal opens (single-plugin install). */
		preselected?: string[];
		/** Category labels to select entirely when the modal opens. */
		preselectedWorkspaces?: string[];
	} = $props();

	const client = useQueryClient();
	const installMutation = createMutation(() => ({
		mutationFn: (input: { apps: string[]; orgs: string[] }) => installApps(input.apps, input.orgs),
		onSuccess: () => client.invalidateQueries({ queryKey: ['catalog'] })
	}));
	let catalog = $state<CatalogPlugin[] | null>(null);
	let loadError = $state<string | null>(null);
	let chosenWorkspaces = $state<string[]>([]);
	let chosenApps = $state<string[]>([]);
	let chosenOrgs = $state<string[]>([]);
	let working = $state(false);
	let results = $state<InstallOutcome[] | null>(null);
	let failed = $state<string | null>(null);
	let query = $state('');
	/** Category shown in the main area; `null` shows every category. */
	let activeCategory = $state<string | null>(null);

	const key = (plugin: CatalogPlugin) => `${plugin.name}@${plugin.version}`;
	const organizations = $derived(orgStore.organizations);
	const orgName = (dbName: string) =>
		organizations.find((org) => org.db_name === dbName)?.name ?? dbName;

	/** Chosen version per plugin name (defaults to newest when selecting). */
	let versionByName = $state<Record<string, string>>({});

	const groups = $derived(groupCatalogByName(catalog ?? []));

	/** Installed (any version) in every chosen organization: nothing to install, so not offered. */
	function installedEverywhere(
		group: ReturnType<typeof groupCatalogByName>[number],
		orgs: string[]
	) {
		return (
			orgs.length > 0 &&
			orgs.every((db) => group.versions.some((plugin) => plugin.installed_in.includes(db)))
		);
	}

	/** The plugins this dialog offers. Upgrades of installed ones are done from Upgrade instead. */
	const available = $derived(groups.filter((group) => !installedEverywhere(group, chosenOrgs)));

	const filteredGroups = $derived.by(() =>
		available.filter((group) => group.versions.some((plugin) => matchPlugin(plugin, query)))
	);

	function selectedKey(name: string): string | null {
		const group = groups.find((g) => g.name === name);
		if (!group) return null;
		const version = versionByName[name] ?? group.latest.version;
		return `${name}@${version}`;
	}

	function byCategoryOrder(a: string, b: string): number {
		if (a === OTHER_CATEGORY) return 1;
		if (b === OTHER_CATEGORY) return -1;
		return a.localeCompare(b);
	}

	const workspaces = $derived.by(() => {
		const map = new Map<string, typeof filteredGroups>();
		for (const group of filteredGroups) {
			const label = categoryLabel(group.latest.category, group.latest.category_label);
			const list = map.get(label) ?? [];
			list.push(group);
			map.set(label, list);
		}
		return [...map.entries()]
			.sort(([a], [b]) => byCategoryOrder(a, b))
			.map(([label, plugins]) => ({
				label,
				plugins,
				keys: plugins.map((g) => selectedKey(g.name)!).filter(Boolean)
			}));
	});

	/** Full workspace membership (unfiltered) — one key per plugin name (chosen/latest version). */
	const workspaceAllKeys = $derived.by(() => {
		const map = new Map<string, string[]>();
		for (const group of available) {
			const label = categoryLabel(group.latest.category, group.latest.category_label);
			const list = map.get(label) ?? [];
			const k = selectedKey(group.name);
			if (k) list.push(k);
			map.set(label, list);
		}
		return map;
	});

	/** Every category for the rail (unfiltered), in display order. */
	const categories = $derived(
		[...workspaceAllKeys.entries()]
			.sort(([a], [b]) => byCategoryOrder(a, b))
			.map(([label, keys]) => ({ label, keys }))
	);

	async function load() {
		catalog = null;
		loadError = null;
		try {
			catalog = await client.fetchQuery({
				queryKey: ['catalog'],
				queryFn: fetchCatalog,
				staleTime: 0
			});
		} catch (error) {
			loadError = error instanceof Error ? error.message : 'Could not load the catalog';
			catalog = [];
		}
	}

	function keysForGroups(
		labels: string[],
		pluginGroups: ReturnType<typeof groupCatalogByName>,
		versions: Record<string, string>
	): string[] {
		const wanted = new Set(labels);
		return pluginGroups
			.filter((group) =>
				wanted.has(categoryLabel(group.latest.category, group.latest.category_label))
			)
			.map((group) => `${group.name}@${versions[group.name] ?? group.latest.version}`);
	}

	function setVersion(name: string, version: string) {
		const prev = selectedKey(name);
		versionByName = { ...versionByName, [name]: version };
		const next = `${name}@${version}`;
		if (prev && chosenApps.includes(prev) && prev !== next) {
			chosenApps = chosenApps.map((k) => (k === prev ? next : k));
		}
	}

	// Start fresh each time the modal opens.
	$effect(() => {
		if (!open) return;
		results = null;
		failed = null;
		query = '';
		activeCategory = preselectedWorkspaces.length === 1 ? preselectedWorkspaces[0]! : null;
		versionByName = {};
		chosenOrgs = orgStore.current ? [orgStore.current] : [];
		chosenWorkspaces = [...preselectedWorkspaces];
		chosenApps = [...preselected];
		void load().then(() => {
			if (!open || !catalog) return;
			const pluginGroups = groupCatalogByName(catalog).filter(
				(group) => !installedEverywhere(group, chosenOrgs)
			);
			const nextVersions: Record<string, string> = {};
			for (const group of pluginGroups) {
				const seeded = preselected.find((k) => k.startsWith(`${group.name}@`));
				nextVersions[group.name] = seeded
					? seeded.slice(group.name.length + 1)
					: group.latest.version;
			}
			versionByName = nextVersions;
			if (preselectedWorkspaces.length > 0) {
				chosenWorkspaces = [...preselectedWorkspaces];
				chosenApps = keysForGroups(preselectedWorkspaces, pluginGroups, nextVersions);
				return;
			}
			if (preselected.length > 0) {
				chosenApps = [...preselected];
				const selected = new Set(preselected);
				const byWorkspace = new Map<string, string[]>();
				for (const group of pluginGroups) {
					const label = categoryLabel(group.latest.category, group.latest.category_label);
					const list = byWorkspace.get(label) ?? [];
					list.push(`${group.name}@${nextVersions[group.name] ?? group.latest.version}`);
					byWorkspace.set(label, list);
				}
				chosenWorkspaces = [...byWorkspace.entries()]
					.filter(([, keys]) => keys.length > 0 && keys.every((k) => selected.has(k)))
					.map(([label]) => label);
				return;
			}
			chosenWorkspaces = [];
			chosenApps = [];
		});
	});

	function toggle(list: string[], value: string): string[] {
		return list.includes(value) ? list.filter((item) => item !== value) : [...list, value];
	}

	function toggleWorkspace(label: string) {
		const allKeys = workspaceAllKeys.get(label) ?? [];
		if (allKeys.length === 0) return;
		const selecting = !chosenWorkspaces.includes(label);
		chosenWorkspaces = selecting
			? [...chosenWorkspaces, label]
			: chosenWorkspaces.filter((item) => item !== label);
		if (selecting) {
			const set = new Set(chosenApps);
			for (const k of allKeys) set.add(k);
			chosenApps = [...set];
		} else {
			const drop = new Set(allKeys);
			chosenApps = chosenApps.filter((k) => !drop.has(k));
		}
	}

	function togglePlugin(pluginKey: string, workspaceLabel: string) {
		const next = toggle(chosenApps, pluginKey);
		chosenApps = next;
		const allKeys = workspaceAllKeys.get(workspaceLabel) ?? [];
		const selected = new Set(next);
		const fullySelected = allKeys.length > 0 && allKeys.every((k) => selected.has(k));
		if (fullySelected && !chosenWorkspaces.includes(workspaceLabel)) {
			chosenWorkspaces = [...chosenWorkspaces, workspaceLabel];
		} else if (!fullySelected && chosenWorkspaces.includes(workspaceLabel)) {
			chosenWorkspaces = chosenWorkspaces.filter((item) => item !== workspaceLabel);
		}
	}

	function workspaceState(label: string): 'all' | 'some' | 'none' {
		const allKeys = workspaceAllKeys.get(label) ?? [];
		if (allKeys.length === 0) return 'none';
		const selected = new Set(chosenApps);
		const count = allKeys.filter((k) => selected.has(k)).length;
		if (count === 0) return 'none';
		if (count === allKeys.length) return 'all';
		return 'some';
	}

	const searching = $derived(query.trim().length > 0);
	const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;

	/** Searching looks across every category; otherwise the rail picks one (or all). */
	const shown = $derived(
		searching || activeCategory === null
			? workspaces
			: workspaces.filter((ws) => ws.label === activeCategory)
	);

	const selectedIn = (keys: string[]) => keys.filter((k) => chosenApps.includes(k)).length;

	function groupOfKey(pluginKey: string) {
		const name = pluginKey.slice(0, pluginKey.lastIndexOf('@'));
		return groups.find((g) => g.name === name) ?? null;
	}

	/** Label of a chosen `name@version` key, for the selection tray. */
	function labelOf(pluginKey: string): string {
		return groupOfKey(pluginKey)?.latest.label ?? pluginKey;
	}

	function removeChosen(pluginKey: string) {
		const group = groupOfKey(pluginKey);
		const label = group
			? categoryLabel(group.latest.category, group.latest.category_label)
			: OTHER_CATEGORY;
		togglePlugin(pluginKey, label);
	}

	const TRAY_CAP = 8;

	/** "Nov 28, 15:38": enough to tell same-day rebuilds apart in a narrow select. */
	function shortDate(iso: string | null): string | null {
		if (!iso) return null;
		const date = new Date(iso);
		if (Number.isNaN(date.getTime())) return null;
		return date.toLocaleString(undefined, {
			month: 'short',
			day: 'numeric',
			hour: '2-digit',
			minute: '2-digit'
		});
	}

	/** How many of the chosen organizations already have this plugin (any version). */
	function installedCount(plugin: CatalogPlugin): number {
		const there = new Set(plugin.installed_in);
		return chosenOrgs.filter((db) => there.has(db)).length;
	}

	const hint = $derived(
		chosenApps.length === 0
			? 'Choose at least one app'
			: chosenOrgs.length === 0
				? 'Choose at least one organization'
				: null
	);

	const totals = $derived.by(() => {
		const sum = { installed: 0, upgraded: 0, already: 0, failed: 0 };
		for (const o of results ?? []) {
			if (o.error) sum.failed += 1;
			sum.installed += o.installed.length;
			sum.upgraded += o.upgraded.length;
			sum.already += o.already_installed.length;
		}
		return sum;
	});

	async function install() {
		working = true;
		failed = null;
		try {
			results = await installMutation.mutateAsync({ apps: chosenApps, orgs: chosenOrgs });
			await load();
			// The launcher list needs an organization; skip it on the desk when none is chosen.
			if (orgStore.current) {
				await appsStore.load();
			}
		} catch (error) {
			failed = error instanceof Error ? error.message : 'Could not install';
		} finally {
			working = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content
		class="flex h-[min(92vh,60rem)] w-[min(84rem,calc(100%-2rem))] max-w-[min(84rem,calc(100%-2rem))] flex-col gap-0 overflow-hidden p-0 sm:max-w-[min(84rem,calc(100%-2rem))]"
	>
		<Dialog.Header class="shrink-0 border-b border-border px-6 pt-5 pr-12 pb-4">
			<Dialog.Title>{results ? 'Install finished' : 'Install apps'}</Dialog.Title>
			<Dialog.Description>
				{#if results}
					Here is what happened{orgStore.isSingle ? '.' : ' in each organization.'}
				{:else}
					Pick the apps to install. Anything they depend on is installed with them.
				{/if}
			</Dialog.Description>
		</Dialog.Header>

		{#if results}
			<div class="flex min-h-0 flex-1 flex-col gap-4 px-6 py-4">
				<div class="flex shrink-0 flex-wrap gap-2">
					<Badge>{plural(totals.installed, 'app')} installed</Badge>
					{#if totals.upgraded > 0}<Badge variant="secondary">{totals.upgraded} upgraded</Badge
						>{/if}
					{#if totals.already > 0}
						<Badge variant="outline">{totals.already} already there</Badge>
					{/if}
					{#if totals.failed > 0}
						<Badge variant="destructive">{plural(totals.failed, 'organization')} failed</Badge>
					{/if}
				</div>
				<ul class="min-h-0 flex-1 space-y-2 overflow-auto text-sm">
					{#each results as outcome (outcome.organization)}
						<li class="rounded-md border border-border p-3">
							<div class="flex items-center gap-2">
								{#if outcome.error}
									<AppIcon name="error-filled" class="size-4 shrink-0 text-destructive" />
								{:else}
									<AppIcon name="check-circle-filled" class="size-4 shrink-0 text-primary" />
								{/if}
								<p class="min-w-0 flex-1 truncate font-medium">{orgName(outcome.organization)}</p>
							</div>
							{#if outcome.error}
								<p class="mt-1 pl-6 text-destructive" role="alert">{outcome.error}</p>
							{:else}
								<dl class="mt-2 space-y-1.5 pl-6">
									{#each [['Installed', outcome.installed], ['Upgraded', outcome.upgraded], ['Already there', outcome.already_installed]] as [label, names] (label)}
										{#if (names as string[]).length > 0}
											<div class="flex flex-wrap items-baseline gap-x-2 gap-y-1">
												<dt class="w-24 shrink-0 text-xs text-muted-foreground">{label}</dt>
												<dd class="flex min-w-0 flex-1 flex-wrap gap-1">
													{#each names as string[] as name (name)}
														<Badge variant="secondary" class="font-mono">{name}</Badge>
													{/each}
												</dd>
											</div>
										{/if}
									{/each}
								</dl>
							{/if}
						</li>
					{/each}
				</ul>
			</div>
			<Dialog.Footer class="shrink-0 border-t border-border px-6 py-4">
				<Button onclick={() => (open = false)}>Done</Button>
			</Dialog.Footer>
		{:else}
			<div
				class="grid min-h-0 flex-1 grid-cols-1 md:grid-cols-[14rem_minmax(0,1fr)] {orgStore.isSingle
					? ''
					: 'xl:grid-cols-[14rem_minmax(0,1fr)_17rem]'}"
			>
				<!-- Category rail -->
				<nav
					class="hidden min-h-0 flex-col gap-0.5 overflow-auto border-r border-border bg-muted/30 p-3 md:flex"
					aria-label="Categories"
				>
					{#each [{ label: null, keys: categories.flatMap((c) => c.keys) }, ...categories] as cat (cat.label ?? '')}
						{@const picked = selectedIn(cat.keys)}
						{@const active = !searching && activeCategory === cat.label}
						<button
							type="button"
							class="flex items-center gap-2 rounded-md px-2.5 py-2 text-left text-sm transition-colors {active
								? 'bg-background font-medium text-foreground shadow-xs ring-1 ring-border'
								: 'text-muted-foreground hover:bg-background/70 hover:text-foreground'}"
							aria-current={active ? 'true' : undefined}
							onclick={() => {
								activeCategory = cat.label;
								query = '';
							}}
						>
							<span class="min-w-0 flex-1 truncate" title={cat.label ?? undefined}
								>{cat.label ?? 'All apps'}</span
							>
							{#if picked > 0}
								<span
									class="rounded-full bg-primary px-1.5 text-[11px] leading-5 font-medium text-primary-foreground tabular-nums"
									title={`${picked} selected`}>{picked}</span
								>
							{/if}
							<span class="text-xs tabular-nums">{cat.keys.length}</span>
						</button>
					{/each}
				</nav>

				<!-- Apps -->
				<section class="flex min-h-0 flex-col">
					<div class="flex shrink-0 items-center gap-3 border-b border-border px-5 py-3">
						<div class="relative flex-1">
							<AppIcon
								name="search"
								class="pointer-events-none absolute top-1/2 left-3 z-10 size-4 -translate-y-1/2 text-muted-foreground"
							/>
							<Input
								bind:value={query}
								type="search"
								placeholder="Search every app…"
								aria-label="Search apps"
								class="pl-9"
							/>
						</div>
						<!-- Small screens have no rail: a plain select instead. -->
						<select
							class="h-9 rounded-md border border-border bg-background px-2 text-sm md:hidden"
							aria-label="Category"
							value={activeCategory ?? ''}
							onchange={(e) => {
								const v = (e.currentTarget as HTMLSelectElement).value;
								activeCategory = v === '' ? null : v;
							}}
						>
							<option value="">All apps</option>
							{#each categories as cat (cat.label)}
								<option value={cat.label}>{cat.label}</option>
							{/each}
						</select>
					</div>

					<div class="min-h-0 flex-1 overflow-auto px-5 py-4">
						{#if catalog === null}
							<TableSkeleton rows={8} columns={2} label="Loading the catalog…" class="border-0" />
						{:else if loadError}
							<LoadFailed message={loadError} onRetry={load} />
						{:else if shown.length === 0}
							<p class="py-10 text-center text-sm text-muted-foreground">
								{#if searching}
									No apps match “{query.trim()}”.
								{:else if groups.length > 0}
									Every app is already installed.
								{:else}
									No plugins are loaded. Load with <code>aether --load-plugins</code>.
								{/if}
							</p>
						{:else}
							<div class="space-y-7">
								{#each shown as ws (ws.label)}
									{@const state = workspaceState(ws.label)}
									<section aria-label={ws.label}>
										<header class="mb-3 flex items-center gap-3">
											<h3 class="text-sm font-semibold">{ws.label}</h3>
											<span class="text-xs text-muted-foreground tabular-nums">
												{#if searching}
													{ws.plugins.length} of {(workspaceAllKeys.get(ws.label) ?? []).length}
												{:else}
													{plural(ws.plugins.length, 'app')}
												{/if}
											</span>
											<span class="flex-1"></span>
											<Button
												variant="ghost"
												size="sm"
												class="h-7 text-xs"
												onclick={() => toggleWorkspace(ws.label)}
											>
												{state === 'all' ? 'Clear' : 'Select all'}
											</Button>
										</header>
										<ul class="grid grid-cols-1 gap-3 sm:grid-cols-2 2xl:grid-cols-3">
											{#each ws.plugins as group (group.name)}
												{@const plugin =
													group.versions.find(
														(v) => v.version === (versionByName[group.name] ?? group.latest.version)
													) ?? group.latest}
												{@const pluginKey = key(plugin)}
												{@const picked = chosenApps.includes(pluginKey)}
												{@const Icon = iconRef(plugin.icon)}
												{@const there = installedCount(plugin)}
												<li
													class="relative flex flex-col rounded-lg border bg-card transition-colors {picked
														? 'border-primary ring-1 ring-primary'
														: 'border-border hover:border-foreground/25'}"
												>
													<button
														type="button"
														class="flex flex-1 items-start gap-3 rounded-t-lg p-3 pr-9 text-left focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
														aria-pressed={picked}
														aria-label={`${picked ? 'Remove' : 'Add'} ${plugin.label}`}
														onclick={() => togglePlugin(pluginKey, ws.label)}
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
													<!-- Selection mark -->
													<span
														class="pointer-events-none absolute top-3 right-3 flex size-5 items-center justify-center rounded-full border {picked
															? 'border-primary bg-primary text-primary-foreground'
															: 'border-border bg-background'}"
														aria-hidden="true"
													>
														{#if picked}<AppIcon name="check" class="size-3.5" />{/if}
													</span>
													<div
														class="flex items-center gap-2 border-t border-border/60 px-3 py-2 text-xs"
													>
														{#if group.versions.length > 1}
															<select
																class="max-w-[75%] min-w-0 rounded-sm border border-border bg-background py-0.5 pr-6 pl-1 font-mono text-xs"
																title={plugin.version}
																value={plugin.version}
																aria-label={`Version of ${plugin.label}`}
																onchange={(e) =>
																	setVersion(
																		group.name,
																		(e.currentTarget as HTMLSelectElement).value
																	)}
															>
																{#each group.versions as version (version.version)}
																	{@const when = shortDate(version.date_created)}
																	<!-- The build stamp after `+` is noise; a short date tells rebuilds apart. -->
																	<option value={version.version} title={version.version}>
																		v{version.version.split('+')[0]}{when ? ` · ${when}` : ''}
																	</option>
																{/each}
															</select>
														{:else}
															<span
																class="truncate font-mono text-muted-foreground"
																title={plugin.version}>v{plugin.version.split('+')[0]}</span
															>
														{/if}
														<span class="flex-1"></span>
														{#if plugin.load_failure}
															<Badge variant="destructive" title={plugin.load_failure.message}>
																Load failed
															</Badge>
														{/if}
														{#if chosenOrgs.length > 0 && there > 0}
															<Badge
																variant={there === chosenOrgs.length ? 'secondary' : 'outline'}
															>
																{there === chosenOrgs.length
																	? 'Installed'
																	: `Installed in ${there}/${chosenOrgs.length}`}
															</Badge>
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
				</section>

				{#if !orgStore.isSingle}
					<section class="hidden min-h-0 flex-col border-l border-border p-4 xl:flex">
						<OrgPicker orgs={organizations} bind:selected={chosenOrgs} heading="Organizations" />
					</section>
				{/if}
			</div>

			<!-- Selection tray -->
			<div class="shrink-0 border-t border-border bg-muted/30 px-6 py-3">
				{#if failed}
					<p class="mb-2 text-sm text-destructive" role="alert">{failed}</p>
				{/if}
				<div class="flex flex-wrap items-center gap-3">
					<div class="flex min-w-0 flex-1 flex-wrap items-center gap-1.5" aria-live="polite">
						{#if chosenApps.length === 0}
							<span class="text-sm text-muted-foreground">{hint}</span>
						{:else}
							<span class="mr-1 text-sm font-medium">{plural(chosenApps.length, 'app')}:</span>
							{#each chosenApps.slice(0, TRAY_CAP) as chosen (chosen)}
								<button
									type="button"
									class="inline-flex items-center gap-1 rounded-full border border-border bg-background py-0.5 pr-1.5 pl-2.5 text-xs hover:border-destructive/50 hover:text-destructive"
									aria-label={`Remove ${labelOf(chosen)}`}
									onclick={() => removeChosen(chosen)}
								>
									{labelOf(chosen)}
									<AppIcon name="close" class="size-3" />
								</button>
							{/each}
							{#if chosenApps.length > TRAY_CAP}
								<span class="text-xs text-muted-foreground"
									>+{chosenApps.length - TRAY_CAP} more</span
								>
							{/if}
							{#if hint}
								<span class="text-sm text-muted-foreground">· {hint}</span>
							{/if}
						{/if}
					</div>
					<div class="flex shrink-0 gap-2">
						{#if chosenApps.length > 0}
							<Button
								variant="ghost"
								onclick={() => {
									chosenApps = [];
									chosenWorkspaces = [];
								}}>Clear</Button
							>
						{/if}
						<Button variant="outline" onclick={() => (open = false)}>Cancel</Button>
						<Button disabled={working || hint !== null} onclick={install}>
							{working
								? 'Installing…'
								: chosenApps.length > 0
									? `Install ${plural(chosenApps.length, 'app')}`
									: 'Install'}
						</Button>
					</div>
				</div>
			</div>
		{/if}
	</Dialog.Content>
</Dialog.Root>
