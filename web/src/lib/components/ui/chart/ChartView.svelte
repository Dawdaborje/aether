<script lang="ts">
	import type { Card, SeriesCard } from '$lib/components/widgets/board/types';
	import { rendererFor } from './registry';
	import SeriesChart from './layerchart/SeriesChart.svelte';

	let {
		card,
		onsegment
	}: {
		card: Card;
		/** A bar, slice or point was clicked: dimension field → raw value. */
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	// shortcut: only the series kinds have a renderer so far; the other kinds land with their renderers.
	const SERIES = ['bar', 'stacked_bar', 'row', 'line', 'area', 'pie', 'donut'];
	const renderer = $derived(rendererFor(card.kind, card.renderer));
</script>

{#if renderer === 'layerchart' && SERIES.includes(card.kind)}
	<SeriesChart card={card as SeriesCard} {onsegment} />
{:else}
	<p class="text-sm text-destructive" role="alert">This chart could not be shown.</p>
{/if}
