<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { isTyping } from '$lib/search/shortcuts';
	import { manualHost } from './manualHost.svelte';

	// `?` opens the page manual, unless typed into a field. Registered once, here, since this is
	// mounted once in every layout.
	function onKeydown(event: KeyboardEvent) {
		if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return;
		if (event.key !== '?' || isTyping(event.target)) return;
		event.preventDefault();
		manualHost.toggle();
	}
</script>

<svelte:window onkeydown={onKeydown} />

<!-- Shown only when no manual button in the layout can be seen. -->
{#if !manualHost.anyVisible}
	<button
		type="button"
		class="fixed top-3 right-3 z-[60] flex size-10 items-center justify-center rounded-full bg-primary text-primary-foreground shadow-lg focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
		aria-label="Manual for this page"
		title="Manual for this page (?)"
		data-part="shell.manual-fab"
		aria-expanded={manualHost.open}
		onclick={() => manualHost.toggle()}
	>
		<AppIcon name="book" />
	</button>
{/if}
