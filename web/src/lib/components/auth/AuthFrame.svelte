<script lang="ts">
	import type { Snippet } from 'svelte';
	import { brandingStore } from '$lib/branding/brandingStore.svelte';

	/** One centred column for the pages around an account that a theme has no screen for. */
	let { children }: { children: Snippet } = $props();
</script>

<main data-part="auth.main" class="flex min-h-screen items-center justify-center bg-background px-6 py-12">
	<div class="w-full max-w-sm space-y-8">
		<p class="text-xs font-semibold tracking-[0.2em] text-muted-foreground uppercase">
			{brandingStore.appName}
		</p>
		{@render children()}
	</div>
</main>
