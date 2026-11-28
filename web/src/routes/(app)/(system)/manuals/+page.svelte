<script lang="ts">
	import { resolve } from '$app/paths';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { Input } from '$lib/components/ui/input';
	import { library, manualPath, search, type Library, type SearchHit } from '$lib/manuals/api';
	import { navHref } from '$lib/components/layout/nav';
	import { m } from '$lib/paraglide/messages';
	import { browser } from '$app/environment';
	import { createQuery } from '@tanstack/svelte-query';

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

<label class="sr-only" for="manual-search">{m.manuals_search_label()}</label>
<Input
	id="manual-search"
	type="search"
	bind:value={query}
	placeholder={m.manuals_search_placeholder()}
	class="mb-6"
/>

{#if hits}
	{#if hits.length === 0}
		<p class="text-sm text-muted-foreground">{m.manuals_search_none({ query: query.trim() })}</p>
	{:else}
		<ul class="space-y-2" data-testid="manual-hits">
			{#each hits as hit, index (index)}
				<li>
					<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- built with resolve() above -->
					<a href={hitHref(hit)} class="block rounded-md p-2 hover:bg-accent">
						<span class="text-sm font-medium">{hit.title}</span>
						<span class="block text-xs text-muted-foreground">{hit.snippet}</span>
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
		<section class="mb-6">
			<h2 class="mb-2 text-sm font-semibold">{app.app}</h2>
			<ul class="grid gap-2 sm:grid-cols-2">
				{#each app.manuals as item (item.slug)}
					<li>
						<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
						<a
							href={navHref(manualPath(app.plugin, item.slug))}
							class="block h-full rounded-md border border-border p-3 hover:bg-accent"
						>
							<span class="text-sm font-medium">{item.title}</span>
							{#if item.summary}<span class="block text-xs text-muted-foreground"
									>{item.summary}</span
								>{/if}
						</a>
					</li>
				{/each}
			</ul>
		</section>
	{/each}
{/if}
