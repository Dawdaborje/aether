<script lang="ts">
	import { namedLogoUrl } from '$lib/bridges/logos';

	/** A bridge's logo inside a button. The button's words say the same, so it has no words of its own; a missing file shows nothing. */
	let { name }: { name: unknown } = $props();

	const src = $derived(namedLogoUrl(name));
	let missing = $state<string | null>(null);
</script>

{#if src && missing !== src}
	<img {src} alt="" onerror={() => (missing = src)} />
{/if}

<style>
	img {
		height: 1.5rem;
		width: auto;
		border-radius: 0.25rem;
	}
</style>
