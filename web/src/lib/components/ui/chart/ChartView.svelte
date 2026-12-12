<script lang="ts">
	import type {
		BubbleCard,
		Card,
		PivotCard,
		SankeyCard,
		SeriesCard,
		TreemapCard
	} from '$lib/components/widgets/board/types';
	import { rendererFor } from './registry';
	import SeriesChart from './layerchart/SeriesChart.svelte';
	import BubbleChart from './layerchart/BubbleChart.svelte';
	import HeatmapChart from './layerchart/HeatmapChart.svelte';
	import SankeyChart from './layerchart/SankeyChart.svelte';
	import TreemapChart from './layerchart/TreemapChart.svelte';
	import MapChart from './layerchart/MapChart.svelte';
	import FunnelChart from './d3/FunnelChart.svelte';
	// Loads Carbon itself only when it draws, so pages without Carbon kinds never fetch it.
	import CarbonChart from './carbon/CarbonChart.svelte';

	let {
		card,
		onsegment
	}: {
		card: Card;
		/** A bar, slice or point was clicked: dimension field → raw value. */
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	const SERIES = ['bar', 'stacked_bar', 'row', 'line', 'area', 'pie', 'donut'];
	const renderer = $derived(rendererFor(card.kind, card.renderer));
	const kind = $derived(renderer === 'layerchart' ? card.kind : null);
</script>

{#if kind && SERIES.includes(kind)}
	<SeriesChart card={card as SeriesCard} {onsegment} />
{:else if kind === 'bubble' || kind === 'scatter'}
	<BubbleChart card={card as BubbleCard} {onsegment} />
{:else if kind === 'heatmap'}
	<HeatmapChart card={card as PivotCard} {onsegment} />
{:else if kind === 'sankey'}
	<SankeyChart card={card as SankeyCard} {onsegment} />
{:else if kind === 'treemap'}
	<TreemapChart card={card as TreemapCard} {onsegment} />
{:else if kind === 'map'}
	<MapChart card={card as SeriesCard} {onsegment} />
{:else if renderer === 'd3' && card.kind === 'funnel'}
	<FunnelChart {card} {onsegment} />
{:else if renderer === 'tanstack'}
	<!-- Loaded only when a card asks for it. -->
	{#await import('./tanstack/TanStackChart.svelte')}
		<div class="h-60" role="status" aria-label="Loading chart"></div>
	{:then module}
		<module.default card={card as SeriesCard | BubbleCard} {onsegment} />
	{:catch}
		<p class="text-sm text-destructive" role="alert">This chart could not be shown.</p>
	{/await}
{:else if renderer === 'carbon'}
	<CarbonChart {card} {onsegment} />
{:else}
	<p class="text-sm text-destructive" role="alert">This chart could not be shown.</p>
{/if}
