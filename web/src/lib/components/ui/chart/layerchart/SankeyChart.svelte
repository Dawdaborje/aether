<script lang="ts">
	import { Chart, Link, Sankey, Svg } from 'layerchart';
	import type { SankeyCard } from '$lib/components/widgets/board/types';
	import { clip, formatValue, seriesColor } from '$lib/components/widgets/board/format';
	import ChartContainer from '../chart-container.svelte';
	import MarkTooltip from './MarkTooltip.svelte';
	import { act, hover } from '../marks';

	let {
		card,
		onsegment
	}: {
		card: SankeyCard;
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	const NODE = 12;

	const levels = $derived(Math.max(0, ...card.nodes.map((n) => n.level)) + 1);
	const rows = $derived(
		Math.max(
			1,
			...Array.from({ length: levels }, (_, l) => card.nodes.filter((n) => n.level === l).length)
		)
	);
	const height = $derived(Math.max(200, rows * 30 + 12));
	// d3-sankey numbers the nodes in order, so a link's `source`/`target` index works as is.
	const graph = $derived({
		nodes: card.nodes.map((n, i) => ({ i, level: n.level })),
		links: card.links.map((l, i) => ({ i, source: l.source, target: l.target, value: l.value }))
	});

	const fmt = (value: number) => formatValue(value, card.format, card.currency);
	const nodeLabel = (i: number) => `${card.nodes[i].name}: ${fmt(card.nodes[i].value)}`;
	function linkLabel(i: number) {
		const l = card.links[i];
		return `${card.nodes[l.source].name} to ${card.nodes[l.target].name}: ${fmt(l.value)}`;
	}

	function pickNode(i: number) {
		const n = card.nodes[i];
		onsegment?.({ [n.field]: n.key ?? null }, n.name);
	}
	function pickLink(i: number) {
		const l = card.links[i];
		const from = card.nodes[l.source];
		const to = card.nodes[l.target];
		onsegment?.(
			{ [from.field]: from.key ?? null, [to.field]: to.key ?? null },
			`${from.name} → ${to.name}`
		);
	}
</script>

{#if card.links.length === 0}
	<div
		class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
	>
		No data for this selection
	</div>
{:else}
	<ChartContainer config={{}} class="aspect-auto w-full" style="height: {height}px">
		<Chart
			data={graph}
			padding={{ top: 6, right: 8, bottom: 6, left: 8 }}
			tooltipContext={{ mode: 'manual' }}
		>
			{#snippet children({ context })}
				<Svg>
					<Sankey nodeWidth={NODE} nodePadding={10} nodeAlign={(node) => node.level}>
						{#snippet children({ nodes, links })}
							{#each links as link (link.i)}
								<Link
									sankey
									data={link}
									fill="none"
									stroke={seriesColor(link.source.i)}
									strokeOpacity={0.3}
									strokeWidth={Math.max(1, link.width ?? 1)}
									class="pointer-events-none"
									aria-hidden="true"
								/>
							{/each}
							<!-- A thin flow still gets a 10px band to click. -->
							{#each links as link (link.i)}
								<Link
									sankey
									data={link}
									fill="none"
									stroke="transparent"
									strokeWidth={Math.max(10, link.width ?? 0)}
									{...hover(context.tooltip, linkLabel(link.i))}
									{...act(linkLabel(link.i), () => pickLink(link.i))}
								/>
							{/each}
							{#each nodes as node (node.i)}
								{@const h = (node.y1 ?? 0) - (node.y0 ?? 0)}
								{@const last = node.level === levels - 1 && levels > 1}
								<rect
									x={node.x0}
									y={(node.y0 ?? 0) + Math.min(0, h - 10) / 2}
									width={NODE}
									height={Math.max(10, h)}
									fill="transparent"
									{...hover(context.tooltip, nodeLabel(node.i))}
									{...act(nodeLabel(node.i), () => pickNode(node.i))}
								/>
								<rect
									x={node.x0}
									y={node.y0}
									width={NODE}
									height={Math.max(2, h)}
									rx="2"
									fill={seriesColor(node.i)}
									class="pointer-events-none"
									aria-hidden="true"
								/>
								<text
									x={last ? (node.x0 ?? 0) - 5 : (node.x1 ?? 0) + 5}
									y={(node.y0 ?? 0) + h / 2 + 3}
									text-anchor={last ? 'end' : 'start'}
									class="pointer-events-none fill-foreground text-[10px]"
									>{clip(card.nodes[node.i].name, 21)} · {formatValue(
										card.nodes[node.i].value,
										'compact'
									)}</text
								>
							{/each}
						{/snippet}
					</Sankey>
				</Svg>
				<MarkTooltip />
			{/snippet}
		</Chart>
	</ChartContainer>
	{#if card.truncated}
		<p class="mt-1 text-xs text-muted-foreground">Showing the largest {card.links.length} flows.</p>
	{/if}
{/if}
