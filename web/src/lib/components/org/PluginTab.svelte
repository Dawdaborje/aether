<script lang="ts">
	import PageRenderer from '$lib/components/widgets/PageRenderer.svelte';
	import PluginScope from '$lib/components/widgets/PluginScope.svelte';
	import type { PageNode } from '$lib/dsl/types';
	import { PageState, setPageState } from '$lib/pages/pageContext.svelte';

	/** A tab a plugin added to a screen of the app (`<page extends="/users/{id}">`). */
	let { tab, params }: { tab: PageNode; params: Record<string, string> } = $props();

	const state = new PageState();
	setPageState(state);
	$effect.pre(() => {
		state.plugin = String(tab.plugin ?? '');
		state.params = params;
		state.route = location.pathname;
	});
</script>

<PluginScope plugin={String(tab.plugin ?? '')} params={String(tab.params ?? '')}>
	<div class="flex w-full min-w-0 flex-col gap-4">
		{#each tab.children ?? [] as child, i (child.name ?? `${child.type}-${i}`)}
			<PageRenderer node={child} />
		{/each}
	</div>
</PluginScope>
