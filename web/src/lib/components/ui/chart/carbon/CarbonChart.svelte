<script lang="ts">
	import type { Component } from 'svelte';
	import { loadCarbon } from './load';
	import type { Card } from '$lib/components/widgets/board/types';
	import { chartColors } from '../registry';
	import { carbonData, emptyText, pickOf, type CarbonSpec, type Mode } from './options';

	let {
		card,
		onsegment
	}: {
		card: Card;
		/** A bar, slice or point was clicked: dimension field → raw value. */
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	/** The Carbon events that carry a clicked mark. */
	const CLICKS = [
		'bar-click',
		'pie-slice-click',
		'scatter-click',
		'heatmap-click',
		'leaf-click',
		'box-click',
		'wordcloud-word-click',
		'radar-x-axis-click',
		'alluvial-line-click',
		'alluvial-node-click'
	];

	interface CarbonInstance {
		services: {
			events: {
				addEventListener(type: string, fn: (e: Event) => void): void;
				removeEventListener(type: string, fn: (e: Event) => void): void;
			};
		};
	}

	let host = $state<HTMLElement>();
	let lib = $state<Record<string, unknown> | null>(null);
	let failed = $state(false);
	let mode = $state<Mode>('light');
	let chart = $state<CarbonInstance>();

	const empty = $derived(emptyText(card));

	$effect(() => {
		let live = true;
		loadCarbon().then(
			(l) => live && (lib = l),
			() => live && (failed = true)
		);
		return () => (live = false);
	});

	// The shell flips `dark` on <html>; Carbon gets the matching theme without a reload.
	$effect(() => {
		const root = document.documentElement;
		const read = () => (mode = root.classList.contains('dark') ? 'dark' : 'light');
		read();
		const watch = new MutationObserver(read);
		watch.observe(root, { attributes: true, attributeFilter: ['class'] });
		return () => watch.disconnect();
	});

	const spec = $derived.by((): CarbonSpec | null => {
		if (empty) return null;
		return carbonData(card, mode, chartColors(host ?? document.documentElement));
	});
	const Chart = $derived(
		spec && lib
			? (lib[spec.component] as Component<Record<string, unknown>> | undefined)
			: undefined
	);

	$effect(() => {
		const events = chart?.services.events;
		const current = spec;
		if (!events || !current) return;
		const handle = (e: Event) => {
			const pick = pickOf(current, (e as CustomEvent<{ datum?: unknown }>).detail?.datum);
			if (pick) onsegment?.(pick.segment, pick.summary);
		};
		for (const type of CLICKS) events.addEventListener(type, handle);
		return () => {
			for (const type of CLICKS) events.removeEventListener(type, handle);
		};
	});

	const truncatedNote = $derived.by(() => {
		if (!('truncated' in card) || !card.truncated) return null;
		if ('groups' in card) return 'Showing a sample of the values.';
		if ('links' in card) return `Showing the largest ${card.links.length} flows.`;
		if ('categories' in card) return `Showing the first ${card.categories.length} groups.`;
		return 'Showing part of the data.';
	});
</script>

<div bind:this={host} class="carbon w-full min-w-0 overflow-hidden" data-part="chart.carbon">
	{#if empty}
		<div
			class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
		>
			{empty}
		</div>
	{:else if failed || (lib && !Chart)}
		<p class="text-sm text-destructive" role="alert">This chart could not be shown.</p>
	{:else if !Chart || !spec}
		<div class="h-[260px] animate-pulse rounded-md bg-muted/40" aria-busy="true"></div>
	{:else}
		<Chart data={spec.data} options={spec.options} bind:chart />
	{/if}
	{#if truncatedNote}
		<p class="mt-1 text-xs text-muted-foreground">{truncatedNote}</p>
	{/if}
</div>

<style>
	/* Theme fonts and the card's own background, not Carbon's. */
	.carbon {
		font-family: var(--font-sans);
	}
	.carbon :global(.cds--chart-holder),
	.carbon :global(.cds--chart-holder text) {
		font-family: var(--font-sans);
	}
	.carbon :global(.cds--chart-holder) {
		background: transparent;
	}
</style>
