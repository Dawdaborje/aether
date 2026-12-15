<script lang="ts">
	import { titleCrumb } from '$lib/components/layout/pageTrail.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Empty } from '$lib/components/ui/empty';
	import AppTile from '$lib/components/apps/AppTile.svelte';
	import SetupDialog from '$lib/components/apps/SetupDialog.svelte';
	import CategoryAppsModal from '$lib/components/apps/CategoryAppsModal.svelte';
	import CategoryFolderTile from '$lib/components/apps/CategoryFolderTile.svelte';
	import type { AppCategory, AppTileData } from '$lib/components/apps/types';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { appsStore } from '$lib/apps/appsStore.svelte';
	import { buildHomeEntries } from '$lib/apps/homeEntries';
	import { authSession } from '$lib/auth/session.svelte';
	import { categoryLabel } from '$lib/apps/categories';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { resolve } from '$app/paths';
	let openStep = $state<string | null>(null);
	import { navHref } from '$lib/components/layout/nav';

	import { themeStore } from '$lib/theme/themeStore.svelte';

	const launcher = $derived(themeStore.theme.tokens.launcher);
	const WIDTHS: Record<string, string> = {
		narrow: 'max-w-3xl',
		wide: 'max-w-7xl',
		full: 'max-w-none'
	};
	const widthClass = $derived(WIDTHS[launcher?.width ?? ''] ?? 'max-w-6xl');
	const gridClass = $derived(
		launcher?.variant === 'list'
			? 'grid w-full grid-cols-1 gap-1 md:grid-cols-2'
			: launcher?.variant === 'cards'
				? 'grid w-full grid-cols-[repeat(auto-fill,minmax(14rem,1fr))] gap-3'
				: 'grid w-full grid-cols-[repeat(auto-fill,minmax(9rem,1fr))] gap-2 sm:grid-cols-[repeat(auto-fill,minmax(10rem,1fr))]'
	);

	let query = $state('');
	let searchInput = $state<HTMLInputElement | null>(null);

	const firstName = $derived(
		(authSession.me?.user.display_name || authSession.me?.user.username || '').split(/\s+/)[0]
	);
	const hour = new Date().getHours();
	const greeting = hour < 12 ? 'Good morning' : hour < 18 ? 'Good afternoon' : 'Good evening';
	const today = new Date().toLocaleDateString(undefined, {
		weekday: 'long',
		month: 'long',
		day: 'numeric'
	});
	// Apps with a live number take two columns, so the number reads as a figure, not a footnote.
	const wide = (app: AppTileData) =>
		app.tile && launcher?.variant !== 'list' ? 'sm:col-span-2' : '';

	// `/` jumps to the search, unless the person is already typing somewhere.
	function onKeydown(event: KeyboardEvent) {
		const target = event.target as HTMLElement;
		if (
			event.key !== '/' ||
			target.isContentEditable ||
			/^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName)
		)
			return;
		event.preventDefault();
		searchInput?.focus();
	}
	let openFolderId = $state<string | null>(null);
	let modalOpen = $state(false);

	const apps = $derived(appsStore.apps ?? []);

	const homeEntries = $derived(buildHomeEntries(apps, appsStore.categories));

	const searching = $derived(query.trim().length > 0);

	const searchHits = $derived(
		apps.filter((app) => {
			const group = categoryLabel(
				app.category,
				appsStore.categories?.find((c) => c.id === app.category)?.label
			);
			const folder = app.folder?.trim() ?? '';
			return `${app.label} ${app.description ?? ''} ${group} ${folder}`
				.toLowerCase()
				.includes(query.trim().toLowerCase());
		})
	);

	const openFolder = $derived.by(() => {
		if (!openFolderId) return null;
		const entry = homeEntries.find((e) => e.kind === 'folder' && e.id === openFolderId);
		if (!entry || entry.kind !== 'folder') return null;
		const category: AppCategory = {
			id: entry.id,
			label: entry.label,
			icon: entry.icon,
			logo_url: entry.logo_url
		};
		return { category, apps: entry.apps as AppTileData[] };
	});

	// Reload whenever the organization changes.
	$effect(() => {
		void orgStore.current;
		void appsStore.load();
		openFolderId = null;
		modalOpen = false;
		query = '';
	});

	$effect(() => {
		if (!modalOpen) openFolderId = null;
	});

	function openFolderModal(id: string) {
		openFolderId = id;
		modalOpen = true;
		query = '';
	}

	titleCrumb('Apps');
</script>

<svelte:window onkeydown={onKeydown} />

<div class="mx-auto flex w-full {widthClass} flex-1 flex-col gap-10 px-4 py-6 md:px-8">
	<header class="flex flex-col gap-6 pt-2 sm:pt-6">
		<div class="flex flex-wrap items-end justify-between gap-4">
			<div class="min-w-0">
				<p class="type-label text-muted-foreground">
					{orgStore.currentName ? `${orgStore.currentName} · ` : ''}{today}
				</p>
				<h1 class="mt-2 text-4xl leading-tight font-light sm:text-[2.625rem]">
					{greeting}{firstName ? `, ${firstName}` : ''}
				</h1>
			</div>
			{#if authSession.isDeveloper}
				<Button class="shrink-0" size="sm" variant="ghost" href={resolve('/desk/apps')}>
					Manage apps
					<AppIcon name="arrow-right" data-icon="inline-end" />
				</Button>
			{/if}
		</div>
		<div class="relative w-full">
			<AppIcon
				name="search"
				class="pointer-events-none absolute top-1/2 left-4 z-10 size-5 -translate-y-1/2 text-muted-foreground"
			/>
			<Input
				bind:ref={searchInput}
				bind:value={query}
				type="search"
				placeholder="Search {apps.length || ''} apps by name, purpose or folder"
				aria-label="Search apps"
				aria-keyshortcuts="/"
				class="h-12 pr-12 pl-12 text-base"
			/>
			<kbd
				class="pointer-events-none absolute top-1/2 right-4 hidden -translate-y-1/2 border border-border px-1.5 font-mono text-xs text-muted-foreground sm:block"
				aria-hidden="true">/</kbd
			>
		</div>
	</header>

	{#if appsStore.setup.length > 0}
		<section aria-label="Setup" class="flex flex-col gap-2">
			<h2 class="type-heading">
				Finish setting up
				<span class="ml-2 type-label text-muted-foreground">
					{appsStore.setup.length}
					{appsStore.setup.length === 1 ? 'step' : 'steps'} left
				</span>
			</h2>
			<ol class="grid gap-px bg-border sm:grid-cols-2 lg:grid-cols-3">
				{#each appsStore.setup as step, i (step.href)}
					<li>
						{#if step.modal}
							<button
								type="button"
								class="group flex h-full w-full flex-col gap-1 bg-card p-4 text-left transition-colors hover:bg-layer-hover focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
								onclick={() => (openStep = step.href)}
							>
								<span class="font-mono text-xs text-primary">{String(i + 1).padStart(2, '0')}</span>
								<span class="text-sm font-medium">{step.title}</span>
								{#if step.description}
									<span class="text-xs text-muted-foreground">{step.description}</span>
								{/if}
							</button>
							<SetupDialog
								route={step.href}
								title={step.title}
								description={step.description}
								bind:open={() => openStep === step.href, (v) => (openStep = v ? step.href : null)}
								onsaved={() => void appsStore.load()}
							/>
						{:else}
							<!-- eslint-disable svelte/no-navigation-without-resolve -- navHref() applies the app's base path -->
							<a
								href={navHref(step.href)}
								class="group flex h-full flex-col gap-1 bg-card p-4 transition-colors hover:bg-layer-hover focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
							>
								<span class="font-mono text-xs text-primary">{String(i + 1).padStart(2, '0')}</span>
								<span class="text-sm font-medium">{step.title}</span>
								{#if step.description}
									<span class="text-xs text-muted-foreground">{step.description}</span>
								{/if}
							</a>
							<!-- eslint-enable svelte/no-navigation-without-resolve -->
						{/if}
					</li>
				{/each}
			</ol>
		</section>
	{/if}

	<main class="flex min-w-0 flex-1 flex-col items-center">
		{#if appsStore.apps === null}
			<ul data-part="apps.grid" class={gridClass}>
				{#each Array(8) as _, i (i)}
					<li><Skeleton class="h-36 w-full rounded-tile" /></li>
				{/each}
			</ul>
		{:else if appsStore.problem === 'failed'}
			<p class="text-sm text-muted-foreground">The apps could not be loaded.</p>
		{:else if apps.length === 0}
			<Empty
				icon="package-open"
				title="No apps yet"
				description={authSession.isDeveloper
					? 'Install apps for this organization from the desk.'
					: 'Ask an administrator to install apps for this organization.'}
			>
				{#if authSession.isDeveloper}
					<Button size="sm" href={resolve('/desk/apps')}>Manage apps</Button>
				{/if}
			</Empty>
		{:else if searching}
			{#if searchHits.length === 0}
				<Empty icon="search-x" title="No matching apps" description="Try a different search." />
			{:else}
				<ul data-part="apps.grid" class={gridClass}>
					{#each searchHits as app (app.plugin)}
						<li class={wide(app)}><AppTile {app} /></li>
					{/each}
				</ul>
			{/if}
		{:else}
			<ul data-part="apps.grid" class={gridClass}>
				{#each homeEntries as entry (entry.kind === 'app' ? entry.app.plugin : entry.id)}
					<li class={entry.kind === 'app' ? wide(entry.app) : ''}>
						{#if entry.kind === 'app'}
							<AppTile app={entry.app} />
						{:else}
							<CategoryFolderTile
								category={{
									id: entry.id,
									label: entry.label,
									icon: entry.icon,
									logo_url: entry.logo_url,
									description: entry.description
								}}
								count={entry.apps.length}
								apps={entry.apps}
								onclick={() => openFolderModal(entry.id)}
							/>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</main>
</div>

<CategoryAppsModal
	bind:open={modalOpen}
	category={openFolder?.category ?? null}
	apps={openFolder?.apps ?? []}
/>
