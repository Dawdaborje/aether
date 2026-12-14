<script lang="ts">
	// The only file that imports the drawing library: `<flow>` loads it when a page uses it.
	import { Controls, SvelteFlow, type Edge, type Node } from '@xyflow/svelte';
	import '@xyflow/svelte/dist/style.css';
	import StepNode from './StepNode.svelte';

	let { nodes, edges }: { nodes: Node[]; edges: Edge[] } = $props();

	const dark = document.documentElement.classList.contains('dark');
</script>

<!-- Drawn again when a step is added or removed, so the whole column stays in view. -->
{#key nodes.length}
	<SvelteFlow
		{nodes}
		{edges}
		nodeTypes={{ step: StepNode }}
		forceColorMode={dark ? 'dark' : 'light'}
		nodesDraggable={false}
		nodesConnectable={false}
		nodesFocusable={false}
		edgesFocusable={false}
		deleteKey={null}
		fitView
		fitViewOptions={{ maxZoom: 1 }}
	>
		<Controls showLock={false} />
	</SvelteFlow>
{/key}
