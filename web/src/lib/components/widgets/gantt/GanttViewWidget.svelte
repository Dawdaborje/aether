<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { Button } from '$lib/components/ui/button';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { navHref } from '$lib/components/layout/nav';
	import { argOf, getPageState, interpolate, rowsOf, text } from '$lib/pages/pageContext.svelte';
	import { useLiveTopic } from '$lib/pages/liveTopic.svelte';
	import type { PageNode } from '$lib/dsl/types';
	import PageRenderer from '../PageRenderer.svelte';
	import type { Row } from '../tree/tree';
	import { DAY_WIDTH, bars, shift, ticks, type Bar, type Scale } from './gantt';

	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	const live = useLiveTopic(() => node.topic);
	const source = $derived(text(node.source));
	const move = $derived(text(node.move));
	const openTemplate = $derived(text(node.open));
	const empty = $derived((node.children ?? []).find((c) => c.type === 'empty'));
	const SCALES: Scale[] = ['day', 'week', 'month'];
	const LINE = 32;

	let picked = $state<Scale | null>(null);
	const scale = $derived(
		picked ?? SCALES.find((s) => s === node.scale) ?? ('week' satisfies Scale)
	);
	let asTable = $state(false);
	let rows = $state<Row[] | null>(null);
	let error = $state<string | null>(null);
	let latest = 0;

	async function load() {
		const now = ++latest;
		if (!source || !page) {
			rows = [];
			return;
		}
		const result = await page.call(source, page.args);
		if (now !== latest) return;
		if (result.ok) rows = rowsOf(result.data) as Row[];
		else rows ??= [];
		error = result.ok ? null : (result.error ?? 'The plan could not be loaded.');
	}

	$effect(() => {
		void [page?.plugin, page?.tick, live.n, source];
		untrack(() => void load());
	});

	const list = $derived(bars(rows ?? []));
	const from = $derived(Math.min(...list.map((b) => b.start)) - 3);
	const to = $derived(Math.max(...list.map((b) => b.end)) + 14);
	const width = $derived(DAY_WIDTH[scale]);

	// ---- moving and resizing ----
	/** What a drag has changed so far, in days. */
	let drag = $state<{ id: string; x: number; start: number; end: number; resize: boolean } | null>(
		null
	);
	const offset = (bar: Bar, edge: 'start' | 'end') => (drag?.id === bar.id ? drag[edge] : 0);
	const left = (bar: Bar) => (bar.start + offset(bar, 'start') - from) * width;
	const right = (bar: Bar) =>
		(Math.max(bar.end + offset(bar, 'end'), bar.start + offset(bar, 'start')) - from + 1) * width;

	async function change(bar: Bar, byStart: number, byEnd: number) {
		if (!move || (!byStart && !byEnd)) return;
		const end = bar.row.end ?? bar.row.start;
		const result = await page!.call(move, {
			...page!.params,
			id: argOf(bar.row.id),
			start: shift(bar.row.start, byStart),
			end: shift(end, Math.max(byEnd, bar.start + byStart - bar.end))
		});
		if (!result.ok) error = result.error ?? 'The change could not be saved.';
		await load();
	}

	function press(event: PointerEvent, bar: Bar) {
		if (!move || event.button !== 0) return;
		const target = event.currentTarget as HTMLElement;
		target.setPointerCapture(event.pointerId);
		const resize = event.clientX > target.getBoundingClientRect().right - 8;
		drag = { id: bar.id, x: event.clientX, start: 0, end: 0, resize };
	}
	function dragged(event: PointerEvent) {
		if (!drag) return;
		const days = Math.round((event.clientX - drag.x) / width);
		drag = { ...drag, start: drag.resize ? 0 : days, end: days };
	}
	async function release(bar: Bar) {
		const done = drag;
		if (!done) return;
		if (!done.start && !done.end) {
			drag = null;
			open(bar);
			return;
		}
		await change(bar, done.start, done.end);
		drag = null;
	}

	function open(bar: Bar) {
		if (openTemplate) void goto(navHref(interpolate(openTemplate, bar.row)));
	}

	function keydown(event: KeyboardEvent, bar: Bar) {
		const days = event.key === 'ArrowLeft' ? -1 : event.key === 'ArrowRight' ? 1 : 0;
		if (days) void change(bar, event.shiftKey ? 0 : days, days);
		else if (event.key === 'Enter') open(bar);
		else return;
		event.preventDefault();
	}

	const arrows = $derived.by(() => {
		const at = new Map(list.map((b, i) => [b.id, i]));
		return list.flatMap((bar, i) =>
			bar.depends.flatMap((id) => {
				const j = at.get(id);
				if (j === undefined) return [];
				const x1 = right(list[j]);
				const y1 = j * LINE + LINE / 2;
				const x2 = left(bar);
				const y2 = i * LINE + LINE / 2;
				return [{ key: `${id}>${bar.id}`, d: `M${x1} ${y1} h6 V${y2} H${x2}` }];
			})
		);
	});

	const show = (day: number) =>
		new Date(day * 86_400_000).toLocaleDateString(undefined, { timeZone: 'UTC' });
</script>

<div class="space-y-3" data-part="gantt">
	<div class="flex items-center gap-1">
		{#each SCALES as s (s)}
			<Button
				size="sm"
				variant={scale === s ? 'default' : 'outline'}
				class="capitalize"
				aria-pressed={scale === s}
				onclick={() => (picked = s)}>{s}</Button
			>
		{/each}
		<Button size="sm" variant="outline" aria-pressed={asTable} onclick={() => (asTable = !asTable)}>
			Table
		</Button>
	</div>

	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}

	{#if rows === null}
		<Skeleton class="h-64 w-full" />
	{:else if list.length === 0}
		{#if empty}<PageRenderer node={empty} />{:else}
			<p class="text-sm text-muted-foreground">Nothing with dates yet.</p>
		{/if}
	{:else if asTable}
		<div class="overflow-auto rounded-md border border-border">
			<table class="w-full text-sm">
				<thead class="bg-muted/70 text-left text-xs text-muted-foreground">
					<tr>
						{#each ['Task', 'Start', 'End', 'Progress', 'After'] as head (head)}
							<th class="px-3 py-2 font-medium">{head}</th>
						{/each}
					</tr>
				</thead>
				<tbody>
					{#each list as bar (bar.id)}
						<tr class="border-t border-border">
							<th class="px-3 py-1.5 text-left font-normal">{bar.label}</th>
							<td class="px-3 py-1.5">{show(bar.start)}</td>
							<td class="px-3 py-1.5">{show(bar.end)}</td>
							<td class="px-3 py-1.5 tabular-nums">{bar.progress}%</td>
							<td class="px-3 py-1.5">
								{bar.depends.map((id) => list.find((b) => b.id === id)?.label ?? id).join(', ')}
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else}
		{#if move}
			<p class="text-xs text-muted-foreground">
				Drag a bar to move it, or its right edge to resize. With the keyboard: ← and → move, Shift
				resizes.
			</p>
		{/if}
		<div class="flex rounded-md border border-border">
			<div class="w-28 shrink-0 border-r border-border sm:w-48">
				<div class="h-8 border-b border-border"></div>
				{#each list as bar (bar.id)}
					<div
						class="truncate px-2 text-sm leading-8"
						style="padding-left: {bar.depth + 0.5}rem"
						title={bar.label}
					>
						{bar.label}
					</div>
				{/each}
			</div>
			<div class="min-w-0 flex-1 overflow-x-auto">
				<div style="width: {(to - from + 1) * width}px">
					<div class="relative h-8 border-b border-border text-xs text-muted-foreground">
						{#each ticks(from, to, scale) as tick (tick.day)}
							<span
								class="absolute top-0 border-l border-border pl-1 leading-8 whitespace-nowrap"
								style="left: {(tick.day - from) * width}px">{tick.label}</span
							>
						{/each}
					</div>
					<div class="relative" style="height: {list.length * LINE}px">
						<svg class="pointer-events-none absolute inset-0 size-full" aria-hidden="true">
							{#each arrows as arrow (arrow.key)}
								<path d={arrow.d} fill="none" class="stroke-muted-foreground" />
							{/each}
						</svg>
						{#each list as bar, i (bar.id)}
							<button
								type="button"
								class="absolute h-5 touch-none overflow-hidden rounded bg-primary/30 outline-none focus-visible:ring-2 focus-visible:ring-ring {move
									? 'cursor-grab'
									: ''}"
								style="left: {left(bar)}px; width: {right(bar) - left(bar)}px; top: {i * LINE +
									6}px"
								aria-label="{bar.label}, {show(bar.start)} to {show(bar.end)}, {bar.progress}% done"
								onpointerdown={(e) => press(e, bar)}
								onpointermove={dragged}
								onpointerup={() => void release(bar)}
								onpointercancel={() => (drag = null)}
								onclick={() => !move && open(bar)}
								onkeydown={(e) => keydown(e, bar)}
							>
								<span class="block h-full bg-primary" style="width: {bar.progress}%"></span>
							</button>
						{/each}
					</div>
				</div>
			</div>
		</div>
	{/if}
</div>
