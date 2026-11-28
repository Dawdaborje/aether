<script lang="ts">
	import { onMount } from 'svelte';
	import { Button } from '$lib/components/ui/button';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { themeStore } from '$lib/theme';
	import { manualHost } from './manualHost.svelte';

	let { tone }: { tone?: string; block?: unknown; vertical?: boolean } = $props();
	let element = $state<HTMLButtonElement | null>(null);

	onMount(() => {
		if (!element) return;
		const button = element;
		const unregister = manualHost.register(button);
		// Layout settles after mount (fonts, regions that collapse): check again on the next frames.
		const frame = requestAnimationFrame(() => manualHost.check());
		const later = setTimeout(() => manualHost.check(), 500);
		const observer = new ResizeObserver(() => manualHost.check());
		observer.observe(button);
		window.addEventListener('resize', onResize);
		return () => {
			cancelAnimationFrame(frame);
			clearTimeout(later);
			observer.disconnect();
			window.removeEventListener('resize', onResize);
			unregister();
		};
	});

	function onResize() {
		manualHost.check();
	}

	// A theme change can restyle the button: check once the new styles apply.
	$effect(() => {
		void themeStore.theme;
		const frame = requestAnimationFrame(() => manualHost.check());
		return () => cancelAnimationFrame(frame);
	});
</script>

<Button
	bind:ref={element}
	variant="ghost"
	size="icon"
	class={tone === 'on-primary' ? 'text-primary-foreground hover:bg-primary-foreground/10' : ''}
	aria-label="Manual for this page"
	title="Manual for this page (?)"
	data-part="shell.manual"
	aria-expanded={manualHost.open}
	onclick={() => manualHost.toggle()}
>
	<AppIcon name="book" />
</Button>
