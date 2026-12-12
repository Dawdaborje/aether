<script lang="ts">
	import { areaY, barX, barY, defineChart, dot, lineY, ruleY } from '@tanstack/charts';
	import { group } from '@tanstack/charts/group';
	import { decorative } from '@tanstack/charts/mark/decorative';
	import { colorLegend } from '@tanstack/charts/legend';
	import { pie, polar, radialArc } from '@tanstack/charts/polar';
	import { scaleBand } from '@tanstack/charts/scales/band';
	import { scaleLinear } from '@tanstack/charts/scales/linear';
	import { scalePoint } from '@tanstack/charts/scales/point';
	import { stack } from '@tanstack/charts/stack';
	import { Chart } from '@tanstack/charts/svelte';
	import { tooltip } from '@tanstack/charts/tooltip';
	import type { BubbleCard, SeriesCard } from '$lib/components/widgets/board/types';
	import { clip, formatValue, guideFor, seriesColor } from '$lib/components/widgets/board/format';

	let {
		card,
		onsegment
	}: {
		card: SeriesCard | BubbleCard;
		/** A bar, slice or point was clicked: dimension field → raw value. */
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	/** One mark's datum: category `c`, series `s` (-1 for a bubble card's point). */
	interface Row {
		c: number;
		s: number;
		name: string;
		v: number;
		x: number;
	}

	const points = $derived(card.kind === 'bubble' || card.kind === 'scatter');
	const empty = $derived(
		'points' in card
			? !card.points.some((p) => p.x || p.y || p.size)
			: !card.categories.length || card.series.every((s) => s.values.every((v) => !v))
	);
	const rows = $derived.by((): Row[] => {
		if ('points' in card)
			return card.points.map((p, c) => ({ c, s: -1, name: p.label, v: p.y, x: p.x }));
		return card.series.flatMap((one, s) =>
			card.categories.map((_, c) => ({ c, s, name: one.name, v: one.values[c] ?? 0, x: c }))
		);
	});

	const fmt = (v: number) => formatValue(v, card.format, card.currency);
	const compact = (v: number) => formatValue(v, 'compact');

	const definition = $derived.by(() => {
		if ('points' in card) {
			const biggest = Math.max(1, ...card.points.map((p) => Math.abs(p.size ?? 0)));
			const radius = (row: Row) => {
				const size = card.points[row.c]?.size;
				if (card.kind === 'scatter') return 5;
				return size == null ? 7 : 5 + Math.sqrt(Math.abs(size) / biggest) * 20;
			};
			return defineChart({
				marks: [
					dot(rows, {
						x: 'x',
						y: 'v',
						r: radius,
						key: (row: Row) => row.c,
						fill: seriesColor(0),
						fillOpacity: 0.7
					})
				],
				scales: {
					x: {
						scale: scaleLinear,
						nice: true,
						axis: { label: card.axes.x, ticks: { format: compact } }
					},
					y: {
						scale: scaleLinear,
						nice: true,
						grid: true,
						axis: { label: card.axes.y, ticks: { format: compact } }
					}
				},
				tooltip
			});
		}

		const color = {
			domain: card.series.map((s) => s.name),
			range: card.series.map((_, i) => seriesColor(i)),
			...(card.series.length > 1 ? { legend: colorLegend() } : {})
		};

		if (card.kind === 'pie' || card.kind === 'donut') {
			const first = rows.filter((row) => row.s === 0 && row.v > 0);
			const slices = pie(first, { value: (row: Row) => row.v });
			return defineChart({
				marks: [
					polar({
						marks: [
							radialArc(slices, {
								innerRadius: ({ radius }) => (card.kind === 'donut' ? radius * 0.58 : 0),
								color: (row) => card.categories[row.c],
								key: (row) => row.c
							})
						],
						scales: { angle: null, radius: null }
					})
				],
				scales: { x: null, y: null },
				color: {
					domain: card.categories,
					range: card.categories.map((_, i) => seriesColor(i)),
					legend: colorLegend()
				},
				tooltip
			});
		}

		const horizontal = card.kind === 'row';
		const categories = card.categories.map((_, c) => c);
		const names = (c: number) => clip(card.categories[c] ?? '', 18);
		const band = () => scaleBand<number>().domain(categories).padding(0.2);
		const channels = { z: 'name', color: 'name', key: (row: Row) => `${row.s}:${row.c}` } as const;
		const layout =
			card.kind === 'stacked_bar' || card.kind === 'area'
				? stack()
				: card.series.length > 1
					? group()
					: undefined;

		const goal = card.target ?? null;
		const guide =
			horizontal || card.kind === 'stacked_bar' || card.kind === 'area' ? null : guideFor(card);
		const value = {
			scale: scaleLinear,
			nice: true,
			grid: true,
			axis: { ticks: { format: compact } }
		};
		const lines = card.kind === 'line' || card.kind === 'area';
		const category = {
			scale: lines ? () => scalePoint<number>().domain(categories).padding(0.2) : band,
			axis: { ticks: { format: names } }
		};

		const data =
			card.kind === 'area'
				? areaY(rows, { x: 'c', y: 'v', layout: stack(), fillOpacity: 0.6, ...channels })
				: card.kind === 'line'
					? lineY(rows, { x: 'c', y: 'v', points: true, ...channels })
					: horizontal
						? barX(rows, { x: 'v', y: 'c', layout, ...channels })
						: barY(rows, { x: 'c', y: 'v', layout, ...channels });

		return defineChart({
			marks: [
				data,
				...(goal === null || horizontal ? [] : [ruleY([goal], { strokeDasharray: '4 3' })]),
				...(guide
					? [
							// Drawn only: a guide has no record behind it, so it takes no focus.
							decorative(
								lineY(
									[
										{ c: 0, v: guide.from },
										{ c: categories.length - 1, v: guide.to }
									],
									{ x: 'c', y: 'v', strokeDasharray: '2 2', stroke: 'currentColor' }
								)
							)
						]
					: [])
			],
			scales: horizontal ? { x: value, y: category } : { x: category, y: value },
			color,
			tooltip
		});
	});

	function pick(row: Row) {
		const segment: Record<string, unknown> = {};
		if ('points' in card) {
			const field = card.dimensions[0];
			const point = card.points[row.c];
			if (field) segment[field] = point?.key ?? null;
			onsegment?.(segment, point?.label);
			return;
		}
		const [first, second] = card.dimensions;
		const round = card.kind === 'pie' || card.kind === 'donut';
		if (first) segment[first] = card.keys[row.c] ?? null;
		if (second && !round) segment[second] = card.series[row.s]?.key ?? null;
		const category = card.categories[row.c] ?? '';
		onsegment?.(segment, card.series.length > 1 && !round ? `${category} · ${row.name}` : category);
	}

	/** The chart's figures as words, for readers who cannot see it. */
	const summary = $derived(
		'points' in card
			? card.points
					.map((p) => `${p.label}: ${card.axes.x} ${fmt(p.x)}, ${card.axes.y} ${fmt(p.y)}`)
					.join('; ')
			: rows
					.map(
						(r) =>
							`${card.categories[r.c]}${card.series.length > 1 ? ` · ${r.name}` : ''}: ${fmt(r.v)}`
					)
					.join('; ')
	);
</script>

{#if empty}
	<p class="py-10 text-center text-sm text-muted-foreground">No data for this selection</p>
{:else}
	<div data-part="chart.tanstack" class="w-full text-foreground">
		<Chart
			{definition}
			height={240}
			ariaLabel={card.title}
			ariaDescription={summary}
			onSelect={(point) => {
				// A goal or guide line has no row behind it.
				const row = point?.datum as Partial<Row> | undefined;
				if (row && row.s !== undefined) pick(row as Row);
			}}
		/>
	</div>
{/if}
{#if !empty && card.truncated}
	<p class="mt-1 text-xs text-muted-foreground">Showing the first groups only.</p>
{/if}
