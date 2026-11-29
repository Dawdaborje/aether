<script lang="ts">
	import { Chart, Circle, Svg } from 'layerchart';
	import type { SeriesCard } from '$lib/components/widgets/board/types';
	import { findCountry, LAND, LAT, LNG } from '$lib/components/widgets/board/geo';
	import { formatValue } from '$lib/components/widgets/board/format';
	import ChartContainer from '../chart-container.svelte';
	import MarkTooltip from './MarkTooltip.svelte';
	import { act, hover } from './marks';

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
	/** The rough continent outlines, drawn on the chart's own scales. */
	const land = (x: (v: number) => number, y: (v: number) => number) =>
		LAND.map((ring) => `M ${ring.map(([lng, lat]) => `${x(lng)} ${y(lat)}`).join(' L ')} Z`).join(
			' '
		);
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
				data={placed}
				x="lng"
				y="lat"
				xDomain={[LNG[0], LNG[1]]}
				yDomain={[LAT[1], LAT[0]]}
				tooltipContext={{ mode: 'manual' }}
			>
				{#snippet children({ context })}
					<Svg>
						<g class="pointer-events-none" aria-hidden="true">
							{#each [-120, -60, 0, 60, 120] as lng (lng)}
								<line
									x1={context.xScale(lng)}
									x2={context.xScale(lng)}
									y1="0"
									y2={context.height}
									class="stroke-border"
									stroke-dasharray="2 4"
								/>
							{/each}
							{#each [60, 30, 0, -30] as lat (lat)}
								<line
									x1="0"
									x2={context.width}
									y1={context.yScale(lat)}
									y2={context.yScale(lat)}
									class="stroke-border"
									stroke-dasharray="2 4"
								/>
							{/each}
							<path
								d={land(context.xScale, context.yScale)}
								class="fill-muted stroke-border"
								stroke-width="0.6"
							/>
						</g>
						{#each placed as p (p.c)}
							<Circle
								cx={context.xScale(p.lng)}
								cy={context.yScale(p.lat)}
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
