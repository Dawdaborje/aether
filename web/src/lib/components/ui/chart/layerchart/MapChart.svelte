<script lang="ts">
	import { Chart, GeoPath, GeoPoint, Svg } from 'layerchart';
	import {
		geoEquirectangular,
		type GeoIdentityTransform,
		type GeoProjection,
		type GeoStream
	} from 'd3-geo';
	import type { SeriesCard } from '$lib/components/widgets/board/types';
	import { findCountry, LAND, LAT, LNG } from '$lib/components/widgets/board/geo';
	import { formatValue } from '$lib/components/widgets/board/format';
	import ChartContainer from '../chart-container.svelte';
	import MarkTooltip from './MarkTooltip.svelte';
	import { act, hover } from '../marks';

	let {
		card,
		onsegment
	}: {
		card: SeriesCard;
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	let width = $state(720);

	/** Every category that is a country, with where it sits and what it holds. */
	const placed = $derived.by(() => {
		const values = card.series[0]?.values ?? [];
		const out: { c: number; name: string; value: number; lng: number; lat: number }[] = [];
		card.categories.forEach((name, c) => {
			const country = findCountry(name) ?? findCountry(card.keys[c]);
			if (country)
				out.push({
					c,
					name: country.name,
					value: values[c] ?? 0,
					lng: country.lng,
					lat: country.lat
				});
		});
		return out;
	});
	const lost = $derived(
		card.categories.filter((name, c) => !placed.some((p) => p.c === c) && name !== '(none)')
	);
	const peak = $derived(Math.max(1, ...placed.map((p) => Math.abs(p.value))));
	// At least 5px, so a small country is still a 10px target.
	const radius = (value: number) => 5 + Math.sqrt(Math.abs(value) / peak) * 21;

	function pick(c: number, name: string) {
		const field = card.dimensions[0];
		onsegment?.(field ? { [field]: card.keys[c] ?? null } : {}, name);
	}
	// The map's frame: longitude LNG and latitude LAT fill the chart.
	const FRAME: GeoJSON.MultiPoint = {
		type: 'MultiPoint',
		coordinates: [
			[LNG[0], LAT[0]],
			[LNG[1], LAT[1]]
		]
	};
	const LAND_SHAPE: GeoJSON.MultiPolygon = {
		type: 'MultiPolygon',
		coordinates: LAND.map((ring) => [ring])
	};
	const GRID: GeoJSON.MultiLineString = {
		type: 'MultiLineString',
		coordinates: [
			...[-120, -60, 0, 60, 120].map((lng) => [
				[lng, LAT[0]],
				[lng, LAT[1]]
			]),
			...[60, 30, 0, -30].map((lat) => [
				[LNG[0], lat],
				[LNG[1], lat]
			])
		]
	};
	/** Project each vertex but join them straight, as the rough outlines are drawn (and no ring winding applies). */
	const straight = (projection: GeoProjection | GeoIdentityTransform) => ({
		point(this: { stream: GeoStream }, lng: number, lat: number) {
			const [x, y] = (projection as GeoProjection)([lng, lat]) ?? [0, 0];
			this.stream.point(x, y);
		}
	});
	const label = (p: (typeof placed)[number]) =>
		`${p.name}: ${formatValue(p.value, card.format, card.currency)}`;
</script>

<div bind:clientWidth={width} class="w-full min-w-0 overflow-hidden">
	{#if !card.series[0]?.values.some((v) => v)}
		<div
			class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
		>
			No data for this selection
		</div>
	{:else}
		<ChartContainer
			config={{}}
			class="aspect-auto w-full"
			style="height: {Math.round((width * (LAT[0] - LAT[1])) / (LNG[1] - LNG[0]))}px"
		>
			<Chart
				geo={{ projection: geoEquirectangular, fitGeojson: FRAME }}
				tooltipContext={{ mode: 'manual' }}
			>
				{#snippet children({ context })}
					<Svg>
						<g class="pointer-events-none" aria-hidden="true">
							<GeoPath
								geojson={GRID}
								geoTransform={straight}
								fill="none"
								class="stroke-border"
								stroke-dasharray="2 4"
							/>
							<GeoPath
								geojson={LAND_SHAPE}
								geoTransform={straight}
								class="fill-muted stroke-border"
								strokeWidth={0.6}
							/>
						</g>
						{#each placed as p (p.c)}
							<GeoPoint
								long={p.lng}
								lat={p.lat}
								r={radius(p.value)}
								fill="var(--chart-1)"
								fillOpacity={0.55}
								stroke="var(--chart-1)"
								{...hover(context.tooltip, label(p))}
								{...act(label(p), () => pick(p.c, p.name))}
							/>
						{/each}
					</Svg>
					<MarkTooltip />
				{/snippet}
			</Chart>
		</ChartContainer>
		{#if lost.length > 0}
			<p class="mt-1 text-xs text-muted-foreground">
				Not shown on the map, because they are not countries: {lost
					.slice(0, 5)
					.join(', ')}{lost.length > 5 ? ` and ${lost.length - 5} more` : ''}.
			</p>
		{/if}
		{#if card.truncated}
			<p class="mt-1 text-xs text-muted-foreground">
				Showing the first {card.categories.length} places.
			</p>
		{/if}
	{/if}
</div>
