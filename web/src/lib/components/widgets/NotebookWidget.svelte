<script lang="ts">
	import { getContext, setContext } from 'svelte';
	import type { PageNode } from '$lib/dsl/types';
	import PageRenderer from './PageRenderer.svelte';
	import PluginScope from './PluginScope.svelte';
	import * as Tabs from '$lib/components/ui/tabs';
	import { page } from '$app/state';
	import { syncFilters } from '$lib/url/syncFilters.svelte';

	let { node }: { node: PageNode } = $props();

	const tabs = $derived((node.children ?? []).filter((c) => c.type === 'page'));
	/** Unique per tab: two plugins may add a tab with the same title. */
	const keyOf = (tab: PageNode, i: number) => `${i}:${tab.plugin ?? ''}:${tab.title ?? ''}`;
	/** The tab's name in the address (`?tab=documents-and-bank`), so a refresh reopens it. */
	const slugOf = (tab: PageNode) =>
		String(tab.title ?? '')
			.toLowerCase()
			.replace(/[^a-z0-9]+/g, '-')
			.replace(/^-|-$/g, '');
	/** Tabs inside a tab have a parameter of their own: `?tab=devices&tab2=found`. */
	const level = (getContext<number>('notebook-level') ?? 0) + 1;
	setContext('notebook-level', level);
	const param = level === 1 ? 'tab' : `tab${level}`;
	let active = $state('');

	$effect(() => {
		if (!tabs.length) {
			active = '';
			return;
		}
		if (!tabs.some((tab, i) => keyOf(tab, i) === active)) {
			const wanted = page.url.searchParams.get(param);
			const at = wanted ? tabs.findIndex((tab) => slugOf(tab) === wanted) : -1;
			active = keyOf(tabs[Math.max(at, 0)]!, Math.max(at, 0));
		}
	});

	// shortcut: two notebooks side by side share a parameter; key it by notebook if that happens.
	syncFilters(() => {
		const at = tabs.findIndex((tab, i) => keyOf(tab, i) === active);
		if (at < 0) return {};
		return { [param]: at === 0 ? null : slugOf(tabs[at]!) };
	});
</script>

{#snippet body(tab: PageNode)}
	<!-- The tab's own content, full width, one block under another. A tab is not a page of
	     its own, so it gets no sheet or padding of its own either. -->
	<div class="flex w-full min-w-0 flex-col gap-4">
		{#each tab.children ?? [] as child, i (child.name ?? `${child.type}-${i}`)}
			<PageRenderer node={child} />
		{/each}
	</div>
{/snippet}

{#if tabs.length > 0}
	<Tabs.Root bind:value={active} class="w-full gap-4">
		<Tabs.List data-part="notebook.tabs" class="h-auto min-h-12 flex-wrap">
			{#each tabs as tab, i (keyOf(tab, i))}
				{@const key = keyOf(tab, i)}
				<Tabs.Trigger value={key} class="h-12 min-w-0">
					{tab.title ?? `Tab ${i + 1}`}
				</Tabs.Trigger>
			{/each}
		</Tabs.List>
		{#each tabs as tab, i (keyOf(tab, i))}
			{@const key = keyOf(tab, i)}
			<Tabs.Content value={key} class="mt-0 space-y-4 outline-none">
				<!-- A tab's widgets call their functions only once it is opened. -->
				{#if key === active}
					{#if typeof tab.plugin === 'string' && tab.plugin}
						<PluginScope plugin={tab.plugin} params={String(tab.params ?? '')}>
							{@render body(tab)}
						</PluginScope>
					{:else}
						{@render body(tab)}
					{/if}
				{/if}
			</Tabs.Content>
		{/each}
	</Tabs.Root>
{/if}
