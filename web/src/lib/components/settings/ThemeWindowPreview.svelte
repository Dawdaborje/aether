<script lang="ts">
	import { base } from '$app/paths';
	import { onDestroy, onMount } from 'svelte';
	import type { ThemeApiResponse } from '$lib/theme/types';
	import { THEME_PREVIEW_MESSAGE, THEME_PREVIEW_READY } from '$lib/theme/previewFrame';

	/**
	 * The app in a narrow and a wide window, drawn with the theme being previewed. Each frame is
	 * this app, opened with `?theme_preview`, which takes its theme from this page (same origin
	 * only) instead of the server.
	 */

	let { theme, path = '/desk' }: { theme: ThemeApiResponse | null; path?: string } = $props();

	const SIZES = [
		{ key: 'narrow', label: 'Narrow window (390 px)', width: 390, height: 720, scale: 0.6 },
		{ key: 'wide', label: 'Wide window (1280 px)', width: 1280, height: 800, scale: 0.45 }
	] as const;

	const frames: Record<string, HTMLIFrameElement | undefined> = $state({});
	const src = $derived(`${base}${path}${path.includes('?') ? '&' : '?'}theme_preview=1`);

	function send(frame: HTMLIFrameElement | undefined) {
		if (!frame?.contentWindow || !theme) return;
		frame.contentWindow.postMessage(
			{ type: THEME_PREVIEW_MESSAGE, theme: $state.snapshot(theme) },
			window.location.origin
		);
	}

	$effect(() => {
		void theme;
		for (const frame of Object.values(frames)) send(frame);
	});

	function onReady(event: MessageEvent) {
		if (event.origin !== window.location.origin) return;
		if (event.data?.type !== THEME_PREVIEW_READY) return;
		const frame = Object.values(frames).find((f) => f?.contentWindow === event.source);
		send(frame);
	}

	onMount(() => window.addEventListener('message', onReady));
	onDestroy(() => window.removeEventListener('message', onReady));
</script>

<div class="flex flex-wrap items-start gap-4">
	{#each SIZES as size (size.key)}
		<figure class="space-y-1">
			<figcaption class="text-xs text-muted-foreground">{size.label}</figcaption>
			<div
				class="overflow-hidden rounded-md border border-border bg-background shadow-xs"
				style="width: {size.width * size.scale}px; height: {size.height * size.scale}px;"
			>
				<iframe
					bind:this={frames[size.key]}
					title={size.label}
					{src}
					class="origin-top-left border-0"
					style="width: {size.width}px; height: {size.height}px; transform: scale({size.scale});"
					onload={() => send(frames[size.key])}
				></iframe>
			</div>
		</figure>
	{/each}
</div>
