<script lang="ts">
	import { administrationLayout } from '../composed/builtins';
	import ComposedLayout from '../composed/ComposedLayout.svelte';

	let { children } = $props();
</script>

<!-- System administration: the default layout with the administration navigation. -->
<ComposedLayout def={administrationLayout}>
	{@render children()}
</ComposedLayout>
