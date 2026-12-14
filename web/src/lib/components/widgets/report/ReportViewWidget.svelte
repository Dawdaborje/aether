<script lang="ts">
	import { untrack } from 'svelte';
	import { Button } from '$lib/components/ui/button';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { ChartView } from '$lib/components/ui/chart';
	import { getPageState, text } from '$lib/pages/pageContext.svelte';
	import { useLiveTopic } from '$lib/pages/liveTopic.svelte';
	import type { PageNode } from '$lib/dsl/types';
	import PivotCardView from '../board/PivotCardView.svelte';
	import DrillDialog from '../board/DrillDialog.svelte';
	import type { DrillData, SeriesCard } from '../board/types';
	import { choices, pivotCard, reportData, seriesCard, type ReportData } from './shape';

	// `<view type="pivot">` and `<view type="graph">`: one source, grouped as the person picks.
	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	const live = useLiveTopic(() => node.topic);
	const graph = $derived((node.viewType ?? node.view_type) === 'graph');
	const source = $derived(text(node.source));
	const drillFn = $derived(text(node.drill));
	const dimensions = $derived(choices(node.dimensions));
	const measures = $derived(choices(node.measures ?? 'count'));
	const KINDS: [SeriesCard['kind'], string][] = [
		['bar', 'Bar'],
		['stacked_bar', 'Stacked bar'],
		['line', 'Line'],
		['area', 'Area'],
		['pie', 'Pie']
	];

	const listed = (name: unknown, list: { name: string }[], fallback: string) =>
		list.find((c) => c.name === name)?.name ?? fallback;

	let picked = $state<{ rows?: string; columns?: string; measure?: string; kind?: string }>({});
	const down = $derived(listed(picked.rows ?? node.rows, dimensions, dimensions[0]?.name ?? ''));
	const across = $derived.by(() => {
		const name = listed(picked.columns ?? node.columns, dimensions, '');
		return name === down ? '' : name;
	});
	const measure = $derived(
		measures.find((m) => m.name === (picked.measure ?? node.measure)) ?? measures[0]
	);
	const kind = $derived(
		(KINDS.find(([k]) => k === (picked.kind ?? node.kind))?.[0] ?? 'bar') as SeriesCard['kind']
	);
	let asTable = $state(false);

	let cells = $state<ReportData | null>(null);
	let rowTotals = $state<ReportData | null>(null);
	let colTotals = $state<ReportData | null>(null);
	let error = $state<string | null>(null);
	let latest = 0;

	async function ask(rows: string, columns: string) {
		const result = await page!.call(source!, {
			...page!.args,
			dimensions: [rows, columns].filter(Boolean),
			measure: measure.name
		});
		if (!result.ok) throw new Error(result.error ?? 'The report could not be loaded.');
		return reportData(result.data);
	}

	async function load() {
		const current = ++latest;
		if (!source || !page || !down) {
			error = 'This view needs a `source` function and `dimensions`.';
			return;
		}
		const table = !graph || asTable;
		try {
			// Totals are asked for by themselves: an average of averages would be wrong.
			const [a, b, c] = await Promise.all([
				ask(down, across),
				table && across ? ask(down, '') : null,
				table && across ? ask(across, '') : null
			]);
			if (current !== latest) return;
			cells = a;
			rowTotals = b ?? a;
			colTotals = c;
			error = null;
		} catch (e) {
			if (current === latest) error = e instanceof Error ? e.message : String(e);
		}
	}

	$effect(() => {
		void [page?.plugin, page?.tick, live.n, source, down, across, measure, graph && !asTable];
		untrack(() => void load());
	});

	const table = $derived(
		cells ? pivotCard(cells, rowTotals, colTotals, down, across, measure) : null
	);
	const chart = $derived(cells ? seriesCard(cells, kind, down, across, [measure]) : null);

	// ---- drill-down ----
	let drillOpen = $state(false);
	let segment = $state<Record<string, unknown>>({});
	let drillData = $state<DrillData | null>(null);
	let drillLoading = $state(false);
	let drillError = $state<string | null>(null);

	async function loadDrill(offset: number) {
		drillLoading = true;
		const result = await page!.call(drillFn!, {
			...page!.params,
			segment: $state.snapshot(segment),
			limit: 25,
			offset
		});
		drillLoading = false;
		drillData = result.ok ? (result.data as DrillData) : null;
		drillError = result.ok ? null : (result.error ?? 'The records could not be loaded.');
	}

	function drill(next: Record<string, unknown>) {
		if (!drillFn) return;
		segment = next;
		drillData = null;
		drillOpen = true;
		void loadDrill(0);
	}

	const select =
		'h-9 rounded-md border border-input bg-background pr-8 pl-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring';
</script>

{#snippet picker(name: string, value: string, list: [string, string][], set: (v: string) => void)}
	<label class="flex items-center gap-1.5 text-xs text-muted-foreground">
		{name}
		<select class={select} {value} onchange={(e) => set(e.currentTarget.value)}>
			{#each list as [v, l] (v)}
				<option value={v}>{l}</option>
			{/each}
		</select>
	</label>
{/snippet}

<div class="space-y-3" data-part={graph ? 'graph' : 'pivot'}>
	<div class="flex flex-wrap items-center gap-3">
		{@render picker(
			'Rows',
			down,
			dimensions.map((d) => [d.name, d.label]),
			(v) => (picked.rows = v)
		)}
		{@render picker(
			'Columns',
			across,
			[['', 'None'], ...dimensions.filter((d) => d.name !== down).map((d): [string, string] => [d.name, d.label])],
			(v) => (picked.columns = v)
		)}
		{@render picker(
			'Measure',
			measure.name,
			measures.map((m) => [m.name, m.label]),
			(v) => (picked.measure = v)
		)}
		{#if graph}
			{@render picker('Chart', kind, KINDS, (v) => (picked.kind = v))}
			<Button size="sm" variant="outline" aria-pressed={asTable} onclick={() => (asTable = !asTable)}>
				Table
			</Button>
		{/if}
	</div>

	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{:else if !table || !chart}
		<Skeleton class="h-64 w-full" />
	{:else if graph && !asTable}
		<ChartView card={chart} onsegment={drill} />
	{:else}
		<PivotCardView card={table} onsegment={drill} />
	{/if}
</div>

<DrillDialog
	bind:open={drillOpen}
	title={measure?.label ?? 'Records'}
	summary={Object.entries(segment)
		.map(([f, v]) => `${f.replaceAll('_', ' ')}: ${v ?? '(none)'}`)
		.join(' · ')}
	loading={drillLoading}
	error={drillError}
	data={drillData}
	onpage={(offset) => void loadDrill(offset)}
/>
