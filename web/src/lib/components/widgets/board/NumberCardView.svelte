<script lang="ts">
	import type { NumberCard } from './types';
	import { formatChange, formatValue } from './format';

	let { card }: { card: NumberCard } = $props();

	// Up to six tiles in a row; more are shared out over rows of about the same length, so none stands alone.
	const across = $derived(
		Math.ceil(card.readings.length / Math.max(1, Math.ceil(card.readings.length / 6)))
	);
	const trend = $derived(card.trend ?? []);
	const spark = $derived(sparkline(trend.map((p) => p.value)));
	const progress = $derived(card.progress == null ? null : Math.max(0, Math.min(1, card.progress)));

	function sparkline(values: number[]): string {
		if (values.length < 2) return '';
		const low = Math.min(...values);
		const span = Math.max(...values) - low || 1;
		return values
			.map((v, i) => {
				const x = (i / (values.length - 1)) * 100;
				return `${x.toFixed(2)},${(28 - ((v - low) / span) * 24).toFixed(2)}`;
			})
			.join(' ');
	}

	function toneClass(tone: string | undefined): string {
		if (tone === 'good') return 'bg-chart-2/15 text-foreground';
		if (tone === 'bad') return 'bg-destructive/10 text-destructive';
		return 'bg-muted text-muted-foreground';
	}

	function direction(change: number | null): 'up' | 'down' | 'flat' {
		if (change === null || change === 0) return 'flat';
		return change > 0 ? 'up' : 'down';
	}
</script>

{#if card.readings.length > 1}
	<!-- The tiles of every row grow to fill it. -->
	<dl class="flex flex-wrap gap-3">
		{#each card.readings as reading (reading.name)}
			{@const dir = direction(reading.change)}
			{@const line = sparkline(reading.trend ?? [])}
			{@const show = (v: unknown) =>
				formatValue(v, reading.format ?? card.format, reading.currency ?? card.currency)}
			<div
				class="flex min-w-0 flex-col gap-1 rounded-md bg-muted/50 p-3"
				style="flex: 1 1 max(min(100%, 9rem), calc({100 / across}% - 0.75rem))"
			>
				<dt class="truncate text-xs text-muted-foreground" title={reading.label}>
					{reading.label}
				</dt>
				<dd class="truncate text-2xl font-semibold" data-reading={reading.name}>
					{show(reading.value)}
				</dd>
				{#if card.compared && reading.previous !== null && reading.previous !== undefined}
					<dd class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs tabular-nums">
						{#if reading.change !== null && reading.change !== undefined}
							<span
								class="rounded px-1.5 py-0.5 font-medium {toneClass(reading.tone)}"
								title="Compared with the previous period"
							>
								{dir === 'up' ? '▲' : dir === 'down' ? '▼' : '•'}
								{formatChange(reading.change)}
							</span>
						{/if}
						<span class="text-muted-foreground">was {show(reading.previous)}</span>
					</dd>
				{/if}
				{#if reading.note}
					<dd class="text-xs text-muted-foreground">{reading.note}</dd>
				{/if}
				{#if line}
					<dd class="mt-auto pt-1" aria-hidden="true">
						<svg viewBox="0 0 100 32" preserveAspectRatio="none" class="h-8 w-full text-chart-1">
							<polyline
								fill="none"
								stroke="currentColor"
								stroke-width="1.5"
								vector-effect="non-scaling-stroke"
								points={line}
							/>
						</svg>
					</dd>
				{/if}
			</div>
		{/each}
	</dl>
{:else}
	<div class="flex flex-wrap items-start gap-x-8 gap-y-4">
		{#each card.readings as reading, i (reading.name)}
			{@const dir = direction(reading.change)}
			<div class="min-w-0">
				<p class="text-3xl font-semibold tabular-nums" data-reading={reading.name}>
					{formatValue(reading.value, card.format, card.currency)}
				</p>
				{#if card.compared}
					<p class="mt-1 flex items-center gap-2 text-xs tabular-nums">
						<span
							class="rounded px-1.5 py-0.5 font-medium {toneClass(reading.tone)}"
							title="Compared with the previous period"
						>
							{dir === 'up' ? '▲' : dir === 'down' ? '▼' : '•'}
							{formatChange(reading.change)}
						</span>
						<span class="text-muted-foreground">
							was {formatValue(reading.previous, card.format, card.currency)}
						</span>
					</p>
				{/if}
				{#if i === 0 && progress !== null}
					<div class="mt-3 w-48 max-w-full">
						<div
							class="h-1.5 overflow-hidden rounded-full bg-muted"
							role="progressbar"
							aria-valuenow={Math.round(progress * 100)}
							aria-valuemin="0"
							aria-valuemax="100"
						>
							<div
								class="h-full rounded-full {card.status === 'behind'
									? 'bg-destructive'
									: 'bg-chart-2'}"
								style="width: {progress * 100}%"
							></div>
						</div>
						<p class="mt-1 text-xs text-muted-foreground">
							{Math.round((card.progress ?? 0) * 100)}% of {formatValue(
								card.target,
								card.format,
								card.currency
							)}
							{card.lower_is_better ? 'limit' : 'goal'}{card.status === 'behind'
								? ' · behind'
								: card.status === 'on_track'
									? ' · on track'
									: ''}
						</p>
					</div>
				{/if}
			</div>
		{/each}
		{#if spark}
			<svg
				viewBox="0 0 100 32"
				preserveAspectRatio="none"
				class="h-10 min-w-24 flex-1 text-chart-1"
				role="img"
				aria-label="Trend"
			>
				<polyline
					fill="none"
					stroke="currentColor"
					stroke-width="1.5"
					vector-effect="non-scaling-stroke"
					points={spark}
				/>
			</svg>
		{/if}
	</div>
{/if}
