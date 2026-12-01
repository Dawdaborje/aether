<script lang="ts">
	import { Chart, Circle } from 'layerchart';
	import type { BubbleCard } from '$lib/components/widgets/board/types';
	import { clip, formatValue, niceScale, seriesColor } from '$lib/components/widgets/board/format';
	import ChartContainer from '../chart-container.svelte';
	import MarkTooltip from './MarkTooltip.svelte';
	import { act, hover } from '../marks';

	let {
		card,
		onsegment
	}: {
		card: BubbleCard;
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	const scatter = $derived(card.kind === 'scatter');
	const xs = $derived(
		niceScale(
			Math.min(0, ...card.points.map((p) => p.x)),
			Math.max(0, ...card.points.map((p) => p.x))
		)
	);
	const ys = $derived(
		niceScale(
			Math.min(0, ...card.points.map((p) => p.y)),
			Math.max(0, ...card.points.map((p) => p.y))
		)
	);
	const biggest = $derived(Math.max(1, ...card.points.map((p) => Math.abs(p.size ?? 0))));
	// At least 5px, so even a small point is a 10px target.
	const radius = (size: number | null) =>
		scatter ? 5 : size === null ? 7 : 5 + Math.sqrt(Math.abs(size) / biggest) * 20;

	function pick(i: number) {
		const field = card.dimensions[0];
		const point = card.points[i];
		onsegment?.(field ? { [field]: point.key ?? null } : {}, point.label);
	}
	function label(i: number): string {
		const p = card.points[i];
		const fmt = (v: number) => formatValue(v, card.format, card.currency);
		const size = scatter || p.size === null ? '' : `, ${card.axes.size} ${fmt(p.size)}`;
		return `${p.label}: ${card.axes.x} ${fmt(p.x)}, ${card.axes.y} ${fmt(p.y)}${size}`;
	}
	const compact = (v: unknown) => formatValue(v, 'compact');
</script>

{#snippet tooltip()}
	<MarkTooltip />
{/snippet}

{#if !card.points.some((p) => p.x || p.y || p.size)}
	<div
		class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
	>
		No data for this selection
	</div>
{:else}
	<ChartContainer config={{}} class="aspect-auto h-[280px] w-full">
		<Chart
			data={card.points}
			x="x"
			y="y"
			xDomain={[xs.min, xs.max]}
			yDomain={[ys.min, ys.max]}
			padding={{ top: 14, right: 22, bottom: 42, left: 56 }}
			tooltipContext={{ mode: 'manual' }}
			grid={{ class: 'stroke-border', style: 'stroke-dasharray: 2 3' }}
			props={{
				xAxis: { format: compact, ticks: xs.ticks, label: card.axes.x },
				yAxis: { format: compact, ticks: ys.ticks, label: card.axes.y }
			}}
			{tooltip}
		>
			{#snippet marks({ context })}
				{#each card.points as p, i (i)}
					<Circle
						cx={context.xScale(p.x)}
						cy={context.yScale(p.y)}
						r={radius(p.size)}
						fill={seriesColor(i)}
						fillOpacity={0.6}
						stroke={seriesColor(i)}
						{...hover(context.tooltip, label(i))}
						{...act(label(i), () => pick(i))}
					/>
				{/each}
				{#if card.points.length <= 12}
					{#each card.points as p, i (i)}
						<text
							x={context.xScale(p.x)}
							y={context.yScale(p.y) - radius(p.size) - 3}
							text-anchor="middle"
							class="pointer-events-none fill-foreground text-[10px]">{clip(p.label, 14)}</text
						>
					{/each}
				{/if}
			{/snippet}
		</Chart>
	</ChartContainer>
	{#if card.truncated}
		<p class="mt-1 text-xs text-muted-foreground">Showing the first {card.points.length} groups.</p>
	{/if}
{/if}
