<script lang="ts">
	import { resolve } from '$app/paths';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { Input } from '$lib/components/ui/input';
	import { library, manualPath, search, type Library, type SearchHit } from '$lib/manuals/api';
	import { navHref } from '$lib/components/layout/nav';
	import { m } from '$lib/paraglide/messages';
	import { browser } from '$app/environment';
	import { createQuery } from '@tanstack/svelte-query';
	import AppIcon from '$lib/icons/AppIcon.svelte';

	const libraryQuery = createQuery(() => ({
		queryKey: ['manuals', 'library'],
		queryFn: () => library()
	}));
	const apps = $derived<Library['apps'] | null>(libraryQuery.data?.apps ?? null);
	const failed = $derived(libraryQuery.isError);
	let query = $state('');
	/** The search as last asked: it is sent once typing pauses. */
	let searched = $state('');

	$effect(() => {
		const typed = query.trim();
		const timer = setTimeout(() => (searched = typed), typed ? 200 : 0);
		return () => clearTimeout(timer);
	});

	const searchQuery = createQuery(() => ({
		queryKey: ['manuals', 'search', searched],
		queryFn: () => search(searched),
		enabled: browser && searched !== ''
	}));
	const hits = $derived<SearchHit[] | null>(
		!query.trim() || !searched ? null : searchQuery.isError ? [] : (searchQuery.data?.hits ?? null)
	);

	function hitHref(hit: SearchHit) {
		return hit.kind === 'term'
			? `${resolve('/manuals/glossary')}#${hit.plugin}-${hit.id}`
			: navHref(manualPath(hit.plugin, hit.slug ?? '', hit.anchor));
	}
</script>

<ControlPanel crumbs={[{ label: m.manuals_title() }]} />

<header class="mb-8 border-b border-border pb-8">
	<h1 class="text-3xl font-semibold tracking-tight">{m.manuals_title()}</h1>
	<p class="mt-2 text-muted-foreground">{m.manuals_intro()}</p>
	<label class="sr-only" for="manual-search">{m.manuals_search_label()}</label>
	<div class="relative mt-6 max-w-xl">
		<AppIcon
			name="search"
			class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
		/>
		<Input
			id="manual-search"
			type="search"
			bind:value={query}
			placeholder={m.manuals_search_placeholder()}
			class="h-11 pl-9"
		/>
	</div>
</header>

{#if hits}
	{#if hits.length === 0}
		<p class="text-sm text-muted-foreground">{m.manuals_search_none({ query: query.trim() })}</p>
	{:else}
		<ul class="divide-y divide-border rounded-lg border border-border" data-testid="manual-hits">
			{#each hits as hit, index (index)}
				<li>
					<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- built with resolve() above -->
					<a href={hitHref(hit)} class="block px-4 py-3 hover:bg-accent">
						<span class="text-sm font-medium">{hit.title}</span>
						<span class="mt-0.5 block text-sm text-muted-foreground">{hit.snippet}</span>
					</a>
				</li>
			{/each}
		</ul>
	{/if}
{:else if failed}
	<p class="text-sm text-destructive">{m.manuals_load_failed()}</p>
{:else if !apps}
	<p class="text-sm text-muted-foreground">{m.manuals_loading()}</p>
{:else if apps.length === 0}
	<p class="text-sm text-muted-foreground">{m.manuals_library_empty()}</p>
{:else}
	{#each apps as app (app.plugin)}
		<section class="mb-10">
			<h2 class="mb-4 text-lg font-semibold">{app.app}</h2>
			<ul class="grid gap-4 sm:grid-cols-2 xl:grid-cols-3">
				{#each app.manuals as item (item.slug)}
					<li>
						<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
						<a
							href={navHref(manualPath(app.plugin, item.slug))}
							class="group flex h-full flex-col rounded-lg border border-border bg-card p-4 transition-colors hover:border-primary/50 hover:bg-accent/40"
						>
							<span
								class="mb-3 grid size-9 place-items-center rounded-md bg-primary/10 text-primary"
							>
								<AppIcon name="file-text" class="size-4" />
							</span>
							<span class="font-medium group-hover:text-primary">{item.title}</span>
							{#if item.summary}
								<span class="mt-1 text-sm text-muted-foreground">{item.summary}</span>
							{/if}
						</a>
					</li>
				{/each}
			</ul>
		</section>
	{/each}
{/if}
