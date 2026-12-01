<script lang="ts">
	import { Chart, Svg, Treemap } from 'layerchart';
	import type { TreemapCard } from '$lib/components/widgets/board/types';
	import { clip, formatValue, seriesColor } from '$lib/components/widgets/board/format';
	import ChartContainer from '../chart-container.svelte';
	import MarkTooltip from './MarkTooltip.svelte';
	import { act, hover } from '../marks';
	import { hierarchy } from 'd3-hierarchy';

	interface Tile {
		c: number;
		s: number | null;
		value: number;
		children?: Tile[];
	}

	let {
		card,
		onsegment
	}: {
		card: TreemapCard;
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	const nested = $derived(Boolean(card.dimensions[1]));
	const root = $derived.by(() => {
		const tiles: Tile[] = card.categories.map((_, c) => {
			if (!nested) return { c, s: null, value: Math.max(0, card.series[0]?.values[c] ?? 0) };
			const children = card.series
				.map((one, s) => ({ c, s, value: Math.max(0, one.values[c] ?? 0) }))
				.filter((t) => t.value > 0);
			return { c, s: null, value: 0, children };
		});
		return hierarchy<Tile>({
			c: -1,
			s: null,
			value: 0,
			children: tiles.filter((t) => t.value > 0 || t.children?.length)
		})
			.sum((t) => (t.children ? 0 : t.value))
			.sort((a, b) => (b.value ?? 0) - (a.value ?? 0));
	});

	function pick(t: Tile) {
		const out: Record<string, unknown> = {};
		const [first, second] = card.dimensions;
		if (first) out[first] = card.keys[t.c] ?? null;
		if (second && t.s !== null) out[second] = card.series[t.s]?.key ?? null;
		onsegment?.(out, name(t));
	}
	const name = (t: Tile) =>
		t.s === null ? card.categories[t.c] : `${card.categories[t.c]} · ${card.series[t.s].name}`;
	const label = (t: Tile) => `${name(t)}: ${formatValue(t.value, card.format, card.currency)}`;
</script>

{#if !root.value}
	<div
		class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
	>
		No data for this selection
	</div>
{:else}
	<ChartContainer config={{}} class="aspect-auto h-[260px] w-full">
		<Chart tooltipContext={{ mode: 'manual' }}>
			{#snippet children({ context })}
				<Svg>
					<Treemap hierarchy={root} paddingInner={2} paddingTop={nested ? 16 : 0}>
						{#snippet children({ nodes })}
							{#each nodes as n, i (i)}
								{@const w = (n.x1 ?? 0) - (n.x0 ?? 0)}
								{@const h = (n.y1 ?? 0) - (n.y0 ?? 0)}
								{#if n.depth > 0 && !n.children}
									<rect
										x={n.x0}
										y={n.y0}
										width={w}
										height={h}
										rx="2"
										fill={seriesColor(n.data.c)}
										fill-opacity="0.8"
										stroke="var(--card)"
										{...hover(context.tooltip, label(n.data))}
										{...act(label(n.data), () => pick(n.data))}
									/>
								{/if}
								{#if n.depth > 0 && w > 40 && h > 14}
									<text
										x={(n.x0 ?? 0) + 4}
										y={(n.y0 ?? 0) + 12}
										class="pointer-events-none text-[10px] {n.children
											? 'fill-muted-foreground'
											: 'fill-foreground'}"
										>{clip(
											n.data.s === null ? card.categories[n.data.c] : card.series[n.data.s].name,
											Math.floor((w - 8) / 6)
										)}</text
									>
								{/if}
							{/each}
						{/snippet}
					</Treemap>
				</Svg>
				<MarkTooltip />
			{/snippet}
		</Chart>
	</ChartContainer>
	{#if card.truncated}
		<p class="mt-1 text-xs text-muted-foreground">
			Showing the first {card.categories.length} groups.
		</p>
	{/if}
{/if}
