<script lang="ts">
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { navHref } from '$lib/components/layout/nav';
	import { library, manualPath } from '$lib/manuals/api';
	import { m } from '$lib/paraglide/messages';
	import { createQuery } from '@tanstack/svelte-query';
	import AppIcon from '$lib/icons/AppIcon.svelte';

	let { children } = $props();

	// Same key as the pages: one request feeds the sidebar, the library and Previous / Next.
	const libraryQuery = createQuery(() => ({
		queryKey: ['manuals', 'library'],
		queryFn: () => library()
	}));
	const apps = $derived(libraryQuery.data?.apps ?? []);

	const routeId = $derived(page.route.id ?? '');
	const current = $derived(`${page.params.plugin ?? ''}/${page.params.slug ?? ''}`);

	const top = (active: boolean) =>
		`flex items-center gap-2 rounded-md px-2 py-1.5 text-sm font-medium ${active ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-accent hover:text-foreground'}`;
</script>

<div class="flex w-full gap-8 py-6 pr-4 pl-2 md:pr-6">
	<aside
		class="sticky top-4 hidden max-h-[calc(100vh-6rem)] w-60 shrink-0 self-start overflow-y-auto pr-2 md:block"
		aria-label={m.manuals_title()}
	>
		<nav class="space-y-6">
			<div class="space-y-0.5">
				<a href={resolve('/manuals')} class={top(routeId === '/(app)/(system)/manuals')}>
					<AppIcon name="book-open" class="size-4" />{m.manuals_tab_manuals()}
				</a>
				<a
					href={resolve('/manuals/glossary')}
					class={top(routeId === '/(app)/(system)/manuals/glossary')}
				>
					<AppIcon name="list-tree" class="size-4" />{m.manuals_tab_glossary()}
				</a>
			</div>
			{#each apps as app (app.plugin)}
				<div>
					<p class="mb-1.5 px-2 text-xs font-semibold tracking-wide text-foreground uppercase">
						{app.app}
					</p>
					<ul class="ml-2 space-y-0.5 border-l border-border">
						{#each app.manuals as item (item.slug)}
							{@const active = current === `${app.plugin}/${item.slug}`}
							<li>
								<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
								<a
									href={navHref(manualPath(app.plugin, item.slug))}
									aria-current={active ? 'page' : undefined}
									class="-ml-px block border-l py-1 pl-3 text-sm {active
										? 'border-primary font-medium text-primary'
										: 'border-transparent text-muted-foreground hover:border-foreground/40 hover:text-foreground'}"
									>{item.title}</a
								>
							</li>
						{/each}
					</ul>
				</div>
			{/each}
		</nav>
	</aside>
	<div class="min-w-0 flex-1">
		<!-- Phones get no sidebar; keep the way to the glossary. -->
		<nav class="mb-4 flex gap-1 md:hidden">
			<a href={resolve('/manuals')} class={top(routeId === '/(app)/(system)/manuals')}>
				{m.manuals_tab_manuals()}
			</a>
			<a
				href={resolve('/manuals/glossary')}
				class={top(routeId === '/(app)/(system)/manuals/glossary')}
			>
				{m.manuals_tab_glossary()}
			</a>
		</nav>
		{@render children()}
	</div>
</div>
