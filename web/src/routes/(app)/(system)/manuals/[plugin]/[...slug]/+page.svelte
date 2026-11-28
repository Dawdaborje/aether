<script lang="ts">
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { navHref } from '$lib/components/layout/nav';
	import ManualBody from '$lib/manuals/ManualBody.svelte';
	import { manual, ManualsError, type ManualPage } from '$lib/manuals/api';
	import { m } from '$lib/paraglide/messages';
	import { createQuery } from '@tanstack/svelte-query';

	const plugin = $derived(page.params.plugin ?? '');
	const slug = $derived(page.params.slug ?? '');
	const manualQuery = createQuery(() => ({
		queryKey: ['manuals', 'page', plugin, slug],
		queryFn: () => manual(plugin, slug),
		// A missing page stays missing; do not ask again.
		retry: (count: number, error: Error) => !(error instanceof ManualsError) && count < 1
	}));
	const doc = $derived<ManualPage | null>(manualQuery.data ?? null);
	const status = $derived<number | null>(
		manualQuery.error
			? manualQuery.error instanceof ManualsError
				? manualQuery.error.status
				: 500
			: null
	);

	// Go to the heading the link names once the page is there.
	$effect(() => {
		if (!doc) return;
		const anchor = decodeURIComponent(page.url.hash.slice(1));
		if (anchor) requestAnimationFrame(() => document.getElementById(anchor)?.scrollIntoView());
	});
</script>

<ControlPanel
	crumbs={[{ label: m.manuals_title(), href: resolve('/manuals') }, { label: doc?.title ?? '…' }]}
/>

{#if status === 404}
	<p class="text-sm text-muted-foreground">{m.manuals_not_found()}</p>
{:else if status}
	<p class="text-sm text-destructive">{m.manuals_load_failed()}</p>
{:else if !doc}
	<p class="text-sm text-muted-foreground">{m.manuals_loading()}</p>
{:else}
	<div class="flex flex-col gap-6 md:flex-row-reverse">
		{#if doc.headings.length > 1}
			<nav class="shrink-0 md:w-52" aria-label={m.manuals_contents()}>
				<h2 class="mb-1 text-xs font-medium text-muted-foreground uppercase">
					{m.manuals_contents()}
				</h2>
				<ul class="space-y-1 text-sm">
					{#each doc.headings as heading (heading.id)}
						<li style:padding-left="{Math.max(0, heading.level - 1) * 0.75}rem">
							<a href="#{heading.id}" class="hover:underline">{heading.text}</a>
						</li>
					{/each}
				</ul>
			</nav>
		{/if}
		<article class="min-w-0 flex-1">
			<p class="mb-2 text-xs text-muted-foreground">{doc.app}</p>
			<ManualBody html={doc.html} />
			{#if doc.pages.length > 0}
				<section class="mt-6 border-t border-border pt-3">
					<h2 class="mb-1 text-xs font-medium text-muted-foreground uppercase">
						{m.manuals_applies_to()}
					</h2>
					<ul class="flex flex-wrap gap-2 text-sm">
						{#each doc.pages as route (route)}
							<li>
								{#if route.includes('{')}
									<code class="text-xs">{route}</code>
								{:else}
									<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
									<a href={navHref(route)} class="text-primary hover:underline">{route}</a>
								{/if}
							</li>
						{/each}
					</ul>
				</section>
			{/if}
		</article>
	</div>
{/if}
