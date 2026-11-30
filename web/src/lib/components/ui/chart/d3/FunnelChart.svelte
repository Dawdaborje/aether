<script lang="ts">
	import type { SeriesCard } from '$lib/components/widgets/board/types';
	import { formatValue, seriesColor } from '$lib/components/widgets/board/format';
	import { act } from '../marks';

	let {
		card,
		onsegment
	}: {
		card: SeriesCard;
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	const ROW = 28;
	const GAP = 6;
	const LABEL = 112; // stage names, right-aligned
	const KEPT = 48; // "kept from the stage above"

	let width = $state(0);
	const plot = $derived(Math.max(0, width - LABEL - KEPT - 24));
	const short = $derived(card.format === 'number' ? 'compact' : card.format);

	/** Stages run from the largest down; a stage's width is its share of the first (at least 4 %). */
	const stages = $derived.by(() => {
		const values = card.series[0]?.values ?? [];
		const order = card.categories
			.map((name, c) => ({ name, c, value: Math.max(0, values[c] ?? 0) }))
			.sort((a, b) => b.value - a.value);
		const top = order[0]?.value || 1;
		return order.map((stage, i) => ({
			...stage,
			share: Math.max(0.04, stage.value / top),
			// The share kept from the stage above; the first has nothing above it.
			kept: i === 0 || order[i - 1].value === 0 ? null : stage.value / order[i - 1].value
		}));
	});
	const empty = $derived(stages.every((s) => !s.value));

	/** A trapezoid from this stage's width at the top to the next stage's at the bottom. */
	function trapezoid(i: number) {
		const mid = LABEL + 12 + plot / 2;
		const top = (stages[i].share * plot) / 2;
		const bottom = ((stages[i + 1]?.share ?? stages[i].share) * plot) / 2;
		const y = i * (ROW + GAP);
		return `M${mid - top},${y}H${mid + top}L${mid + bottom},${y + ROW}H${mid - bottom}Z`;
	}

	function pick(c: number, name: string) {
		const field = card.dimensions[0];
		onsegment?.(field ? { [field]: card.keys[c] ?? null } : {}, name);
	}
</script>

<div bind:clientWidth={width} class="w-full min-w-0 overflow-hidden">
	{#if empty}
		<div
			class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
		>
			No data for this selection
		</div>
	{:else if width}
		<svg
			{width}
			height={stages.length * (ROW + GAP) - GAP}
			class="block text-xs"
			role="list"
			aria-label={card.title}
		>
			{#each stages as stage, i (stage.c)}
				{@const y = i * (ROW + GAP)}
				{@const fits = stage.share * plot >= 56}
				{@const full = formatValue(stage.value, card.format, card.currency)}
				<g role="listitem">
					<!-- The whole row is the hit target, so narrow stages stay easy to click. -->
					<g {...act(`${stage.name}: ${full}`, () => pick(stage.c, stage.name))}>
						<title>{stage.name}: {full}</title>
						<rect x="0" {y} {width} height={ROW} rx="4" fill="transparent" />
						<path
							data-part="chart.stage"
							d={trapezoid(i)}
							fill={seriesColor(i)}
							class="transition-opacity hover:opacity-80"
						/>
					</g>
					<g class="pointer-events-none" stroke="none">
						<text
							x={LABEL}
							y={y + ROW / 2}
							dy="0.35em"
							text-anchor="end"
							class="fill-muted-foreground"
						>
							{stage.name.length > 18 ? `${stage.name.slice(0, 17)}…` : stage.name}
						</text>
						<text
							x={LABEL + 12 + plot / 2 + (fits ? 0 : (stage.share * plot) / 2 + 6)}
							y={y + ROW / 2}
							dy="0.35em"
							text-anchor={fits ? 'middle' : 'start'}
							class="font-medium tabular-nums {fits ? 'fill-background' : 'fill-foreground'}"
						>
							{formatValue(stage.value, short, card.currency)}
						</text>
						{#if stage.kept !== null}
							<text
								x={width - 4}
								y={y + ROW / 2}
								dy="0.35em"
								text-anchor="end"
								class="fill-muted-foreground tabular-nums"
							>
								<title>Kept from the stage above</title>{Math.round(stage.kept * 100)}%
							</text>
						{/if}
					</g>
				</g>
			{/each}
		</svg>
	{/if}
	{#if card.truncated && !empty}
		<p class="mt-1 text-xs text-muted-foreground">Showing the first {stages.length} stages.</p>
	{/if}
</div>
