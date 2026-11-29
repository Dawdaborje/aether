<script lang="ts">
	import { Arc, Area, Bar, Chart, Circle, Pie, Spline, Svg } from 'layerchart';
	import type { SeriesCard } from '$lib/components/widgets/board/types';
	import { clip, formatValue, niceScale, seriesColor } from '$lib/components/widgets/board/format';
	import ChartContainer from '../chart-container.svelte';
	import ChartTooltip from '../chart-tooltip.svelte';

	let {
		card,
		onsegment
	}: {
		card: SeriesCard;
		/** A bar, slice or point was clicked: dimension field → raw value. */
		onsegment?: (segment: Record<string, unknown>, summary?: string) => void;
	} = $props();

	const HEIGHT = 240;

	let width = $state(480);

	const stacked = $derived(card.kind === 'stacked_bar' || card.kind === 'area');
	const horizontal = $derived(card.kind === 'row');
	const round = $derived(card.kind === 'pie' || card.kind === 'donut');
	const lines = $derived(card.kind === 'line' || card.kind === 'area');
	const multi = $derived(card.series.length > 1);
	const empty = $derived(
		card.categories.length === 0 || card.series.every((s) => s.values.every((v) => !v))
	);

	/** One row per category; series `i` is under `s{i}`. */
	const rows = $derived(
		card.categories.map((_, c) => {
			const row: Record<string, number> = { c };
			card.series.forEach((s, i) => (row[`s${i}`] = s.values[c] ?? 0));
			return row;
		})
	);
	const series = $derived(
		card.series.map((s, i) => ({ key: `s${i}`, label: s.name, color: seriesColor(i) }))
	);
	const config = $derived(
		Object.fromEntries(series.map((s) => [s.key, { label: s.label, color: s.color }]))
	);
	const layout = $derived(
		stacked ? (card.kind === 'area' ? 'stack' : 'stackDiverging') : multi && !lines ? 'group' : 'overlap'
	);

	const goal = $derived(card.target != null && !round ? card.target : null);
	// A guide line over the first series: its average, its median, or the straight line that fits it best.
	const guideLine = $derived.by((): { from: number; to: number; label: string } | null => {
		const values = card.series[0]?.values ?? [];
		if (!card.guide || values.length < 2 || round || horizontal || stacked) return null;
		if (card.guide === 'average') {
			const mean = values.reduce((a, b) => a + b, 0) / values.length;
			return { from: mean, to: mean, label: `Average ${formatValue(mean, 'compact')}` };
		}
		if (card.guide === 'median') {
			const sorted = [...values].sort((a, b) => a - b);
			const mid = sorted.length >> 1;
			const median = sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
			return { from: median, to: median, label: `Median ${formatValue(median, 'compact')}` };
		}
		// Least squares through (index, value).
		const n = values.length;
		const meanX = (n - 1) / 2;
		const meanY = values.reduce((a, b) => a + b, 0) / n;
		let num = 0;
		let den = 0;
		values.forEach((v, i) => {
			num += (i - meanX) * (v - meanY);
			den += (i - meanX) ** 2;
		});
		const slope = den ? num / den : 0;
		const at = (i: number) => meanY + slope * (i - meanX);
		return { from: at(0), to: at(n - 1), label: 'Trend' };
	});

	/** Where series `s` tops out in category `c`: its value, or the running sum when stacked. */
	function top(c: number, s: number): number {
		if (!stacked) return card.series[s].values[c] ?? 0;
		return card.series.slice(0, s + 1).reduce((sum, other) => sum + (other.values[c] ?? 0), 0);
	}

	const scale = $derived.by(() => {
		const extra = goal === null ? [] : [goal];
		if (stacked) {
			const sums = (sign: 1 | -1) =>
				card.categories.map((_, c) =>
					card.series.reduce((sum, s) => sum + Math.max(0, sign * (s.values[c] ?? 0)), 0)
				);
			return niceScale(-Math.max(0, ...sums(-1)), Math.max(0, ...sums(1), ...extra));
		}
		const all = [...card.series.flatMap((s) => s.values), ...extra];
		return niceScale(Math.min(0, ...all), Math.max(0, ...all));
	});

	const count = $derived(Math.max(1, card.categories.length));
	const PAD = $derived(
		horizontal
			? { top: 4, right: 16, bottom: 20, left: Math.min(140, Math.max(70, width * 0.28)) }
			: { top: 12, right: 12, bottom: 28, left: 44 }
	);
	const rowH = $derived(Math.max(18, Math.min(34, 220 / count)));
	const height = $derived(horizontal ? Math.max(HEIGHT, count * rowH + 28) : HEIGHT);
	// Show about as many category labels as fit, each clipped to its slot.
	const every = $derived(
		horizontal ? 1 : Math.max(1, Math.ceil(count / Math.max(1, Math.floor((width - 56) / 64))))
	);
	const ticks = $derived(rows.map((r) => r.c).filter((c) => c % every === 0));
	const labelChars = $derived(
		horizontal ? 22 : Math.max(6, Math.floor((((width - 56) / count) * every) / 6))
	);

	function segment(c: number, s: number | null): Record<string, unknown> {
		const out: Record<string, unknown> = {};
		const [first, second] = card.dimensions;
		if (first) out[first] = card.keys[c] ?? null;
		if (second && s !== null) out[second] = card.series[s]?.key ?? null;
		return out;
	}
	function pick(c: number, s: number | null) {
		const one = s === null ? null : card.series[s];
		onsegment?.(
			segment(c, s),
			one && multi ? `${card.categories[c]} · ${one.name}` : card.categories[c]
		);
	}
	function label(c: number, s: number): string {
		const one = card.series[s];
		const prefix = multi ? `${one.name} · ` : '';
		return `${card.categories[c]}: ${prefix}${formatValue(one.values[c], card.format, card.currency)}`;
	}
	/** A line/area category band: the category and every series' value. */
	function bandLabel(c: number): string {
		if (!multi) return label(c, 0);
		const values = card.series.map(
			(one) => `${one.name} · ${formatValue(one.values[c], card.format, card.currency)}`
		);
		return `${card.categories[c]}: ${values.join(', ')}`;
	}
	/** Click and Enter/Space on a mark. */
	function act(c: number, s: number | null) {
		return {
			role: 'button',
			tabindex: 0,
			'data-part': 'chart.mark',
			class: 'cursor-pointer outline-none focus-visible:opacity-70',
			onclick: () => pick(c, s),
			onkeydown: (e: KeyboardEvent) => (e.key === 'Enter' || e.key === ' ') && pick(c, s)
		};
	}

	const pieTotal = $derived((card.series[0]?.values ?? []).reduce((a, b) => a + b, 0));
	const compact = (v: unknown) => formatValue(v, 'compact');
	const category = (c: unknown) => clip(card.categories[c as number] ?? '', labelChars);
</script>

{#snippet tooltip()}
	<ChartTooltip labelFormatter={(c) => card.categories[c as number] ?? ''}>
		{#snippet formatter({ value, name, item })}
			<div class="flex w-full items-center gap-2">
				<span class="size-2.5 shrink-0 rounded-[2px]" style="background: {item.color}"></span>
				<span class="text-muted-foreground">{name}</span>
				<span class="ml-auto font-medium text-foreground tabular-nums">
					{formatValue(value, card.format, card.currency)}
				</span>
			</div>
		{/snippet}
	</ChartTooltip>
{/snippet}

<div bind:clientWidth={width} class="w-full min-w-0 overflow-hidden">
	{#if empty}
		<div
			class="flex h-40 items-center justify-center rounded-md bg-muted/40 text-sm text-muted-foreground"
		>
			No data for this selection
		</div>
	{:else if round}
		{@const values = rows.map((r) => Math.max(0, r.s0))}
		<div class="flex flex-col items-center gap-4 sm:flex-row sm:justify-center">
			<ChartContainer config={{}} class="aspect-auto size-48 shrink-0">
				<Chart data={rows} x={(d: Record<string, number>) => Math.max(0, d.s0)} c="c">
					{#snippet children()}
						<Svg center>
							<Pie sort={null}>
								{#snippet children({ arcs })}
									{#each arcs as arc (arc.data.c)}
										{@const c = arc.data.c as number}
										<Arc
											startAngle={arc.startAngle}
											endAngle={arc.endAngle}
											innerRadius={card.kind === 'donut' ? 0.58 : 0}
											data={arc.data}
											tooltip
											fill={seriesColor(c)}
											stroke="var(--card)"
											strokeWidth={1.5}
											aria-label="{card.categories[c]}: {formatValue(
												values[c],
												card.format,
												card.currency
											)}"
											{...act(c, null)}
										/>
									{/each}
								{/snippet}
							</Pie>
							{#if card.kind === 'donut'}
								<text y="-2" text-anchor="middle" class="fill-foreground text-[15px] font-semibold">
									{formatValue(
										pieTotal,
										card.format === 'number' ? 'compact' : card.format,
										card.currency
									)}
								</text>
								<text y="14" text-anchor="middle" class="fill-muted-foreground text-[9px]">
									Total
								</text>
							{/if}
						</Svg>
						<ChartTooltip hideLabel nameKey="c" />
					{/snippet}
				</Chart>
			</ChartContainer>
			<ul class="max-h-48 min-w-0 space-y-1 overflow-auto text-xs">
				{#each card.categories as name, c (c)}
					<li class="flex items-center gap-2">
						<span class="size-2.5 shrink-0 rounded-sm" style="background: {seriesColor(c)}"></span>
						<button
							type="button"
							class="truncate text-left text-muted-foreground hover:text-foreground"
							onclick={() => pick(c, null)}
						>
							{name}
						</button>
						<span class="ml-auto pl-3 font-medium tabular-nums">
							{formatValue(values[c], card.format, card.currency)}
						</span>
					</li>
				{/each}
			</ul>
		</div>
	{:else}
		<ChartContainer {config} class="aspect-auto w-full" style="height: {height}px">
			<Chart
				data={rows}
				x={horizontal ? undefined : 'c'}
				y={horizontal ? 'c' : undefined}
				xDomain={horizontal ? [scale.min, scale.max] : undefined}
				yDomain={horizontal ? undefined : [scale.min, scale.max]}
				valueAxis={horizontal ? 'x' : 'y'}
				bandPadding={lines ? 0 : 0.25}
				groupPadding={0.1}
				{series}
				seriesLayout={layout}
				padding={PAD}
				tooltipContext={{ mode: 'manual' }}
				grid={{ class: 'stroke-border', style: 'stroke-dasharray: 2 3' }}
				props={{
					[horizontal ? 'xAxis' : 'yAxis']: { format: compact, ticks: scale.ticks },
					[horizontal ? 'yAxis' : 'xAxis']: { format: category, ticks }
				}}
				{tooltip}
			>
				{#snippet marks({ context })}
					{#if lines}
						{@const bw = (context.xScale.bandwidth?.() ?? 0) / 2}
						{#each series as s (s.key)}
							{#if card.kind === 'area'}
								<Area seriesKey={s.key} fill={s.color} fillOpacity={0.25} />
							{/if}
							<Spline seriesKey={s.key} stroke={s.color} strokeWidth={2} />
						{/each}
						{#each series as s, i (s.key)}
							{#each rows as d (d.c)}
								<Circle
									cx={context.xScale(d.c) + bw}
									cy={context.yScale(top(d.c, i))}
									r={count > 24 ? 2 : 3.5}
									fill={s.color}
									stroke="var(--card)"
									strokeWidth={1.5}
									class="pointer-events-none"
									aria-hidden="true"
								/>
							{/each}
						{/each}
						<!-- One full-height band per category, so a dense line is still easy to hit. -->
						{#each rows as d (d.c)}
							<rect
								x={context.xScale(d.c)}
								y="0"
								width={Math.max(1, bw * 2)}
								height={context.height}
								fill="transparent"
								aria-label={bandLabel(d.c)}
								onpointerenter={(e) => context.tooltip.show(e, d)}
								onpointermove={(e) => context.tooltip.show(e, d)}
								onpointerleave={() => context.tooltip.hide()}
								{...act(d.c, null)}
							/>
						{/each}
					{:else}
						{#each series as s, i (s.key)}
							{#each rows as d (d.c)}
								<Bar
									data={d}
									seriesKey={s.key}
									x1={layout === 'group' && !horizontal ? () => s.key : undefined}
									y1={layout === 'group' && horizontal ? () => s.key : undefined}
									radius={2}
									fill={s.color}
									strokeWidth={0}
									tooltip
									aria-label={label(d.c, i)}
									{...act(d.c, multi ? i : null)}
								/>
							{/each}
						{/each}
					{/if}
				{/snippet}
				{#snippet aboveMarks({ context })}
					{@const bw = (context.xScale.bandwidth?.() ?? 0) / 2}
					{#if guideLine}
						<g data-part="chart.guide">
							<line
								x1={context.xScale(0) + bw}
								x2={context.xScale(count - 1) + bw}
								y1={context.yScale(guideLine.from)}
								y2={context.yScale(guideLine.to)}
								class="stroke-muted-foreground"
								stroke-width="1.5"
								stroke-dasharray="2 4"
							/>
							<text
								x="4"
								y={context.yScale(guideLine.from) - 4}
								class="fill-muted-foreground text-[10px]"
							>
								{guideLine.label}
							</text>
						</g>
					{/if}
					{#if goal !== null}
						<g data-part="chart.target" class="pointer-events-none">
							{#if horizontal}
								<line
									x1={context.xScale(goal)}
									x2={context.xScale(goal)}
									y1="0"
									y2={context.height}
									class="stroke-destructive"
									stroke-width="1.5"
									stroke-dasharray="5 4"
								/>
							{:else}
								<line
									x1="0"
									x2={context.width}
									y1={context.yScale(goal)}
									y2={context.yScale(goal)}
									class="stroke-destructive"
									stroke-width="1.5"
									stroke-dasharray="5 4"
								/>
								<text
									x={context.width}
									y={context.yScale(goal) - 4}
									text-anchor="end"
									class="fill-destructive text-[10px]"
								>
									{card.lower_is_better ? 'Limit' : 'Goal'}
									{formatValue(goal, 'compact')}
								</text>
							{/if}
						</g>
					{/if}
				{/snippet}
			</Chart>
		</ChartContainer>
	{/if}

	{#if multi && !round && !empty}
		<ul class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
			{#each card.series as one, s (s)}
				<li class="flex items-center gap-1.5">
					<span class="size-2.5 rounded-sm" style="background: {seriesColor(s)}"></span>
					{one.name}
				</li>
			{/each}
		</ul>
	{/if}
	{#if card.truncated}
		<p class="mt-1 text-xs text-muted-foreground">
			Showing the first {card.categories.length} groups.
		</p>
	{/if}
</div>
