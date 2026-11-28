<script lang="ts">
	import { page } from '$app/state';
	import * as Sheet from '$lib/components/ui/sheet';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { navHref } from '$lib/components/layout/nav';
	import { m } from '$lib/paraglide/messages';
	import { forRoute, manual, manualPath, type ForRoute, type ManualPage } from './api';
	import ManualBody from './ManualBody.svelte';
	import { manualHost } from './manualHost.svelte';
	import { useQueryClient } from '@tanstack/svelte-query';

	const client = useQueryClient();
	let list = $state<ForRoute | null>(null);
	let failed = $state(false);
	let open = $state<ManualPage | null>(null);
	let openFailed = $state(false);

	/** The current path without the app's base path, as the API expects it. */
	const route = $derived(page.url.pathname.replace(/^\/web(?=\/|$)/, '') || '/');

	// Fetch when opened, and again on navigation only while open.
	$effect(() => {
		if (!manualHost.open) return;
		const asked = route;
		let stale = false;
		list = null;
		failed = false;
		open = null;
		client
			.fetchQuery({ queryKey: ['manuals', 'for-route', asked], queryFn: () => forRoute(asked) })
			.then((answer) => !stale && (list = answer))
			.catch(() => !stale && (failed = true));
		return () => (stale = true);
	});

	const groups = $derived.by(() => {
		const by: { app: string; manuals: ForRoute['manuals'] }[] = [];
		for (const item of list?.manuals ?? []) {
			const group = by.find((g) => g.app === item.app);
			if (group) group.manuals.push(item);
			else by.push({ app: item.app, manuals: [item] });
		}
		return by;
	});

	async function show(plugin: string, slug: string, anchor = '') {
		openFailed = false;
		try {
			open = await client.fetchQuery({
				queryKey: ['manuals', 'page', plugin, slug],
				queryFn: () => manual(plugin, slug)
			});
			if (anchor) requestAnimationFrame(() => document.getElementById(anchor)?.scrollIntoView());
		} catch {
			openFailed = true;
		}
	}

	function close() {
		manualHost.open = false;
	}
</script>

<Sheet.Root bind:open={manualHost.open}>
	<Sheet.Content
		side="right"
		class="flex w-full flex-col gap-0 p-0 sm:max-w-md"
		data-part="shell.manual-panel"
	>
		<Sheet.Header class="border-b border-border">
			<Sheet.Title class="flex items-center gap-2">
				{#if open}
					<button
						type="button"
						class="rounded p-1 hover:bg-accent"
						aria-label={m.manuals_panel_back()}
						onclick={() => (open = null)}
					>
						<AppIcon name="arrow-left" />
					</button>
					<span class="truncate">{open.title}</span>
				{:else}
					<AppIcon name="book" />
					{m.manuals_panel_title()}
				{/if}
			</Sheet.Title>
			<Sheet.Description class="sr-only">{m.manuals_panel_description()}</Sheet.Description>
		</Sheet.Header>

		<div class="min-h-0 flex-1 overflow-y-auto px-4 py-3">
			{#if open}
				<p class="mb-3 text-xs text-muted-foreground">{open.app}</p>
				<ManualBody html={open.html} onManual={(p, s, a) => void show(p, s, a)} />
				<!-- eslint-disable svelte/no-navigation-without-resolve -- navHref() applies the base path -->
				<a
					href={navHref(manualPath(open.plugin, open.slug))}
					onclick={close}
					class="mt-4 inline-flex items-center gap-1 text-sm font-medium text-primary hover:underline"
				>
					{m.manuals_open_full_page()}
					<AppIcon name="arrow-up-right" class="size-3.5" />
				</a>
			{:else if openFailed || failed}
				<p class="text-sm text-destructive">{m.manuals_load_failed()}</p>
			{:else if !list}
				<p class="text-sm text-muted-foreground">{m.manuals_loading()}</p>
			{:else}
				{#if groups.length === 0}
					<p class="text-sm text-muted-foreground">{m.manuals_panel_empty()}</p>
				{/if}
				{#each groups as group, index (group.app)}
					<section class="mb-3">
						{#if groups.length > 1 || index > 0}
							<h3 class="px-2 pb-1 text-xs font-medium text-muted-foreground">{group.app}</h3>
						{/if}
						<ul>
							{#each group.manuals as item (`${item.plugin}/${item.slug}`)}
								<li>
									<button
										type="button"
										class="flex w-full flex-col items-start rounded-md px-2 py-1.5 text-left hover:bg-accent"
										onclick={() => void show(item.plugin, item.slug)}
									>
										<span class="text-sm font-medium">{item.title}</span>
										{#if item.summary}
											<span class="text-xs text-muted-foreground">{item.summary}</span>
										{/if}
									</button>
								</li>
							{/each}
						</ul>
					</section>
				{/each}
				{#if list.terms.length > 0}
					<section class="mt-2 border-t border-border pt-3">
						<h3 class="px-2 pb-1 text-xs font-medium text-muted-foreground">
							{m.manuals_panel_terms()}
						</h3>
						<dl class="space-y-2 px-2">
							{#each list.terms as term (`${term.plugin}/${term.id}`)}
								<div>
									<dt class="text-sm font-medium">{term.term}</dt>
									<dd class="text-muted-foreground">
										<ManualBody
											html={term.definition_html}
											termHref={(id) => `${navHref('/manuals/glossary')}#${term.plugin}-${id}`}
										/>
									</dd>
								</div>
							{/each}
						</dl>
					</section>
				{/if}
			{/if}
		</div>

		<Sheet.Footer class="border-t border-border">
			<a
				href={navHref('/manuals')}
				onclick={close}
				class="inline-flex items-center gap-1 text-sm font-medium text-primary hover:underline"
			>
				{m.manuals_open_all()}
				<AppIcon name="arrow-up-right" class="size-3.5" />
			</a>
			<!-- eslint-enable svelte/no-navigation-without-resolve -->
		</Sheet.Footer>
	</Sheet.Content>
</Sheet.Root>
