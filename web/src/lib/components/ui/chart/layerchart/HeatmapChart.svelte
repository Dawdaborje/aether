<script lang="ts">
	import { Chart, Svg } from 'layerchart';
	import type { PivotCard } from '$lib/components/widgets/board/types';
	import { clip, formatValue } from '$lib/components/widgets/board/format';
	import ChartContainer from '../chart-container.svelte';
	import MarkTooltip from './MarkTooltip.svelte';
	import { act, hover } from '../marks';

	let {
		card,
		onsegment
	}: {
		card: PivotCard;
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	const ROW = 28;
	let width = $state(480);

	const peak = $derived(Math.max(0, ...card.matrix.flat()));
	const hasColumns = $derived(Boolean(card.dimensions[1]));
	const pad = $derived({
		top: 22,
		right: 4,
		bottom: 4,
		left: Math.min(140, Math.max(70, width * 0.28))
	});
	const height = $derived(card.rows.length * ROW + pad.top + pad.bottom);

	function shade(value: number): string {
		const pct = !peak || value <= 0 ? 0 : Math.round(6 + (value / peak) * 80);
		return `fill: color-mix(in oklab, var(--chart-1) ${pct}%, var(--muted))`;
	}
	function pick(r: number, c: number | null) {
		const out: Record<string, unknown> = {};
		const [rowField, colField] = card.dimensions;
		if (rowField) out[rowField] = card.row_keys[r] ?? null;
		if (colField && c !== null) out[colField] = card.column_keys[c] ?? null;
		onsegment?.(out, c === null ? card.rows[r] : `${card.rows[r]} · ${card.columns[c]}`);
	}
	const cellLabel = (r: number, c: number) =>
		`${card.rows[r]} · ${card.columns[c]}: ${formatValue(card.matrix[r][c], card.format, card.currency)}`;
</script>

<div bind:clientWidth={width} class="w-full min-w-0 overflow-hidden">
	{#if card.rows.length === 0 || card.columns.length === 0 || peak <= 0}
		<div
			class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
		>
			No data for this selection
		</div>
	{:else}
		<ChartContainer config={{}} class="aspect-auto w-full" style="height: {height}px">
			<Chart padding={pad} tooltipContext={{ mode: 'manual' }}>
				{#snippet children({ context })}
					{@const cw = context.width / card.columns.length}
					<Svg>
						{#each card.columns as name, c (c)}
							<text
								x={(c + 0.5) * cw}
								y="-8"
								text-anchor="middle"
								class="pointer-events-none fill-muted-foreground text-[10px]"
								>{clip(name, Math.max(3, Math.floor(cw / 6)))}</text
							>
						{/each}
						{#each card.rows as name, r (r)}
							<!-- The whole label strip is the row's hit target. -->
							<rect
								x={-pad.left}
								y={r * ROW}
								width={pad.left}
								height={ROW}
								fill="transparent"
								{...act(name, () => pick(r, null))}
							/>
							<text
								x="-6"
								y={r * ROW + ROW / 2 + 3}
								text-anchor="end"
								class="pointer-events-none fill-foreground text-[11px]"
								>{clip(name, Math.floor(pad.left / 6.5))}</text
							>
							{#each card.matrix[r] as value, c (c)}
								<rect
									x={c * cw + 1}
									y={r * ROW + 1}
									width={Math.max(1, cw - 2)}
									height={ROW - 2}
									rx="2"
									style={shade(value)}
									{...hover(context.tooltip, cellLabel(r, c))}
									{...act(cellLabel(r, c), () => pick(r, hasColumns ? c : null))}
								/>
								{#if cw >= 40}
									<text
										x={(c + 0.5) * cw}
										y={r * ROW + ROW / 2 + 3}
										text-anchor="middle"
										class="pointer-events-none fill-foreground text-[10px] tabular-nums"
										>{formatValue(value, 'compact')}</text
									>
								{/if}
							{/each}
						{/each}
					</Svg>
					<MarkTooltip />
				{/snippet}
			</Chart>
		</ChartContainer>
	{/if}
</div>
