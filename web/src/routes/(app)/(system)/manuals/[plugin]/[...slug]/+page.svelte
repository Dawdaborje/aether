<script lang="ts">
	import { page } from '$app/state';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { navHref } from '$lib/components/layout/nav';
	import ManualBody from '$lib/manuals/ManualBody.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { library, manual, manualPath, ManualsError, type ManualPage } from '$lib/manuals/api';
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

	// Every manual in library order, for Previous / Next. Shares the sidebar's query.
	const libraryQuery = createQuery(() => ({
		queryKey: ['manuals', 'library'],
		queryFn: () => library()
	}));
	const sequence = $derived(
		(libraryQuery.data?.apps ?? []).flatMap((app) =>
			app.manuals.map((item) => ({
				plugin: app.plugin,
				app: app.app,
				slug: item.slug,
				title: item.title
			}))
		)
	);
	const at = $derived(sequence.findIndex((item) => item.plugin === plugin && item.slug === slug));
	const previous = $derived(at > 0 ? sequence[at - 1] : null);
	const next = $derived(at >= 0 && at < sequence.length - 1 ? sequence[at + 1] : null);

	// The page title is the manual's own `#` heading; the rail lists the sections below it.
	const sections = $derived((doc?.headings ?? []).filter((heading) => heading.level > 1));

	// Highlight the section being read: the last heading that has scrolled past the top third.
	let activeId = $state('');
	$effect(() => {
		if (sections.length === 0) return;
		const ids = sections.map((section) => section.id);
		const update = () => {
			const line = window.innerHeight / 3;
			let found = ids[0];
			for (const id of ids) {
				const top = document.getElementById(id)?.getBoundingClientRect().top;
				if (top !== undefined && top <= line) found = id;
			}
			activeId = found;
		};
		// Capture: the shell may scroll an inner element rather than the window.
		document.addEventListener('scroll', update, { capture: true, passive: true });
		const frame = requestAnimationFrame(update);
		return () => {
			cancelAnimationFrame(frame);
			document.removeEventListener('scroll', update, { capture: true });
		};
	});

	// Go to the heading the link names once the page is there.
	$effect(() => {
		if (!doc) return;
		const anchor = decodeURIComponent(page.url.hash.slice(1));
		if (anchor) requestAnimationFrame(() => document.getElementById(anchor)?.scrollIntoView());
	});
</script>

<ControlPanel
	crumbs={[{ label: m.manuals_title(), href: '/manuals' }, { label: doc?.title ?? '…' }]}
/>

{#if status === 404}
	<p class="text-sm text-muted-foreground">{m.manuals_not_found()}</p>
{:else if status}
	<p class="text-sm text-destructive">{m.manuals_load_failed()}</p>
{:else if !doc}
	<p class="text-sm text-muted-foreground">{m.manuals_loading()}</p>
{:else}
	<div class="flex gap-10">
		<article class="min-w-0 flex-1">
			<p class="mb-3 text-sm font-medium text-primary">{doc.app}</p>
			<ManualBody html={doc.html} page />

			{#if doc.pages.length > 0}
				<section class="mt-10 rounded-lg border border-border bg-muted/40 p-4">
					<h2 class="mb-2 text-xs font-semibold tracking-wide text-muted-foreground uppercase">
						{m.manuals_applies_to()}
					</h2>
					<ul class="flex flex-wrap gap-2 text-sm">
						{#each doc.pages as route (route)}
							<li>
								{#if route.includes('{')}
									<code class="rounded bg-background px-2 py-1 text-xs">{route}</code>
								{:else}
									<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
									<a
										href={navHref(route)}
										class="inline-block rounded-md border border-border bg-background px-2 py-1 text-xs font-medium hover:border-primary hover:text-primary"
										>{route}</a
									>
								{/if}
							</li>
						{/each}
					</ul>
				</section>
			{/if}

			{#if previous || next}
				<nav
					class="mt-10 grid gap-4 border-t border-border pt-6 sm:grid-cols-2"
					aria-label={m.manuals_pager()}
				>
					{#if previous}
						<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
						<a
							href={navHref(manualPath(previous.plugin, previous.slug))}
							rel="prev"
							class="group rounded-lg border border-border p-4 transition-colors hover:border-primary/50"
						>
							<span class="flex items-center gap-1 text-xs text-muted-foreground">
								<AppIcon name="arrow-left" class="size-3" />{m.manuals_previous()}
							</span>
							<span class="mt-1 block font-medium group-hover:text-primary">{previous.title}</span>
						</a>
					{:else}
						<span></span>
					{/if}
					{#if next}
						<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
						<a
							href={navHref(manualPath(next.plugin, next.slug))}
							rel="next"
							class="group rounded-lg border border-border p-4 text-right transition-colors hover:border-primary/50"
						>
							<span class="flex items-center justify-end gap-1 text-xs text-muted-foreground">
								{m.manuals_next()}<AppIcon name="arrow-right" class="size-3" />
							</span>
							<span class="mt-1 block font-medium group-hover:text-primary">{next.title}</span>
						</a>
					{/if}
				</nav>
			{/if}
		</article>

		{#if sections.length > 0}
			<nav
				class="sticky top-4 hidden max-h-[calc(100vh-6rem)] w-52 shrink-0 self-start overflow-y-auto xl:block"
				aria-label={m.manuals_contents()}
			>
				<h2 class="mb-3 text-xs font-semibold tracking-wide text-foreground uppercase">
					{m.manuals_on_this_page()}
				</h2>
				<ul class="space-y-1 border-l border-border text-sm">
					{#each sections as section (section.id)}
						<li>
							<a
								href="#{section.id}"
								aria-current={activeId === section.id ? 'location' : undefined}
								class="-ml-px block border-l py-1 {activeId === section.id
									? 'border-primary font-medium text-primary'
									: 'border-transparent text-muted-foreground hover:text-foreground'}"
								style:padding-left="{0.75 + (section.level - 2) * 0.75}rem">{section.text}</a
							>
						</li>
					{/each}
				</ul>
			</nav>
		{/if}
	</div>
{/if}
