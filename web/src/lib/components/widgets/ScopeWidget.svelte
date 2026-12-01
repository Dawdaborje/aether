<script lang="ts">
	import type { PageNode } from '$lib/dsl/types';
	import PageRenderer from './PageRenderer.svelte';
	import PluginScope from './PluginScope.svelte';

	/**
	 * One plugin's part of a tab that several plugins share (the kernel makes these when contributions to a page have
	 * the same title): its widgets call `plugin`'s functions with the page's values renamed by `params`, under the
	 * `title` heading the contribution gave as `section`. Not written in pages.
	 */
	let { node }: { node: PageNode } = $props();
	const title = $derived(typeof node.title === 'string' ? node.title.trim() : '');
</script>

<section class="flex w-full min-w-0 flex-col gap-3" data-part="scope">
	{#if title}
		<h3 class="text-base font-semibold text-foreground" data-part="scope-title">{title}</h3>
	{/if}
	<PluginScope plugin={String(node.plugin ?? '')} params={String(node.params ?? '')}>
		{#each node.children ?? [] as child, i (child.name ?? `${child.type}-${i}`)}
			<PageRenderer node={child} />
		{/each}
	</PluginScope>
</section>
