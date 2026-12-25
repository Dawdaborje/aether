<script lang="ts">
	import { untrack } from 'svelte';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { getPageState, text } from '$lib/pages/pageContext.svelte';
	import { useLiveTopic } from '$lib/pages/liveTopic.svelte';
	import type { PageNode } from '$lib/dsl/types';
	import BoardCard from './BoardCard.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Button } from '$lib/components/ui/button';
	import BoardFilterBar from './BoardFilterBar.svelte';
	import DrillDialog from './DrillDialog.svelte';
	import type { BoardData, BoardItem, DrillData } from './types';

	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	// `topic="…"`: load again whenever something is published on the live topic.
	const live = useLiveTopic(() => node.topic);
	const source = $derived(text(node.source));
	const drillFn = $derived(text(node.drill));

	let data = $state<BoardData | null>(null);
	let loading = $state(true);
	let error = $state<string | null>(null);
	/** What the filter bar holds now, by filter name; empty until the first answer names them. */
	let values = $state<Record<string, unknown>>({});
	let primed = false;
	let latest = 0;
	let timer: ReturnType<typeof setTimeout> | undefined;

	async function load() {
		if (!source || !page) {
			loading = false;
			return;
		}
		const current = ++latest;
		const payload: Record<string, unknown> = page.args;
		// Until the bar has been drawn the server applies each filter's default.
		if (primed) payload.filters = $state.snapshot(values);
		const result = await page.call(source, payload);
		if (current !== latest) return;
		loading = false;
		if (result.ok && result.data && typeof result.data === 'object') {
			data = result.data as BoardData;
			error = null;
			if (!primed) {
				values = Object.fromEntries(data.filters.map((f) => [f.name, f.value]));
				primed = true;
			}
		} else if (!result.ok) {
			error = result.error ?? 'The board could not be loaded.';
		}
	}

	// Going from one board to another (`/dashboards/{id}`) keeps this widget, so the route is watched and
	// nothing of the last board, its filters included, is carried over.
	let shown = '';
	$effect(() => {
		const board = `${page?.plugin} ${source} ${JSON.stringify(page?.args ?? {})}`;
		void page?.tick;
		void live.n;
		untrack(() => {
			if (shown && shown !== board) {
				clearTimeout(timer);
				data = null;
				error = null;
				values = {};
				primed = false;
				loading = true;
				drillOpen = false;
				drillLatest++;
			}
			shown = board;
			void load();
		});
	});

	// A dashboard may ask to be refreshed on a timer.
	$effect(() => {
		const secs = data?.refresh_secs ?? 0;
		if (secs < 5) return;
		const handle = setInterval(() => untrack(() => void load()), secs * 1000);
		return () => clearInterval(handle);
	});

	/** Prints this board alone, in the light colours whatever the screen shows. */
	async function print() {
		const root = document.documentElement;
		const dark = root.classList.contains('dark');
		root.classList.remove('dark');
		root.classList.add('printing-board');
		// Charts redraw first, at the width of the paper and in its colours: they cannot while printing.
		await new Promise((done) => setTimeout(done, 400));
		window.print();
		root.classList.remove('printing-board');
		if (dark) root.classList.add('dark');
	}

	function change(name: string, value: unknown, immediate: boolean) {
		values = { ...values, [name]: value };
		clearTimeout(timer);
		if (immediate) void load();
		else timer = setTimeout(() => void load(), 350);
	}

	// ---- drill-down ----
	let drillOpen = $state(false);
	let drillItem = $state<BoardItem | null>(null);
	let drillSegment = $state<Record<string, unknown>>({});
	let drillLabel = $state('');
	let drillData = $state<DrillData | null>(null);
	let drillLoading = $state(false);
	let drillError = $state<string | null>(null);
	let drillLatest = 0;

	async function loadDrill(offset: number) {
		if (!drillFn || !page || !drillItem) return;
		const current = ++drillLatest;
		drillLoading = true;
		const result = await page.call(drillFn, {
			...page.params,
			chart: drillItem.chart ?? drillItem.id,
			segment: $state.snapshot(drillSegment),
			filters: $state.snapshot(values),
			limit: 25,
			offset
		});
		if (current !== drillLatest) return;
		drillLoading = false;
		if (result.ok) {
			drillData = result.data as DrillData;
			drillError = null;
		} else {
			drillError = result.error ?? 'The records could not be loaded.';
		}
	}

	function openDrill(item: BoardItem, segment: Record<string, unknown>, summary?: string) {
		drillLabel = summary ?? '';
		if (!drillFn) return;
		drillItem = item;
		drillSegment = segment;
		drillData = null;
		drillError = null;
		drillOpen = true;
		void loadDrill(0);
	}

	const drillTitle = $derived(drillItem?.card?.title || drillItem?.title || 'Records');
	const drillSummary = $derived(
		drillLabel ||
			Object.entries(drillSegment)
				.map(
					([field, value]) =>
						`${field.replaceAll('_', ' ')}: ${value === null ? '(none)' : String(value)}`
				)
				.join(' · ') ||
			'All records'
	);
</script>

<div class="space-y-4" data-part="board">
	{#if data?.description}
		<p class="text-sm text-muted-foreground">{data.description}</p>
	{/if}

	{#if data}
		<div class="flex flex-wrap items-start gap-3">
			<div class="min-w-fit flex-1">
				<BoardFilterBar filters={data.filters} {values} onchange={change} />
			</div>
			{#if data.print}
				<Button variant="outline" size="sm" class="print:hidden" onclick={() => void print()}>
					<AppIcon name="printer" class="size-4" />
					Print or save as PDF
				</Button>
			{/if}
		</div>
	{/if}

	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}

	{#if loading && !data}
		<div class="grid gap-4 md:grid-cols-2">
			<Skeleton class="h-56 w-full" />
			<Skeleton class="h-56 w-full" />
		</div>
	{:else if data}
		<div class="board-grid grid grid-cols-1 gap-4 md:grid-cols-12">
			{#each data.items as item (item.id)}
				<div class="min-w-0 md:[grid-column:span_var(--span)]" style="--span: {item.width ?? 6}">
					<BoardCard {item} ondrill={drillFn ? openDrill : undefined} />
				</div>
			{:else}
				<p class="text-sm text-muted-foreground md:col-span-12">Nothing to show yet.</p>
			{/each}
		</div>
	{/if}
</div>

<DrillDialog
	bind:open={drillOpen}
	title={drillTitle}
	summary={drillSummary}
	loading={drillLoading}
	error={drillError}
	data={drillData}
	onpage={(offset) => void loadDrill(offset)}
/>

<style>
	/* The same layout on screen and paper while printing, as wide as A4 or Letter between its margins. */
	:global(html.printing-board [data-part='board']) {
		width: 700px !important;
	}
	:global(html.printing-board .board-grid) {
		grid-template-columns: repeat(12, minmax(0, 1fr)) !important;
	}
	:global(html.printing-board .board-grid > *) {
		grid-column: span var(--span) !important;
		break-inside: avoid;
	}
	:global(html.printing-board .board-grid .overflow-auto) {
		max-height: none !important;
		overflow: visible !important;
	}

	/* Only the board goes on paper: what stands beside it is left out, and no scroll box cuts it off. */
	@media print {
		:global(html.printing-board *:has([data-part='board'])) {
			display: block !important;
			position: static !important;
			height: auto !important;
			max-height: none !important;
			overflow: visible !important;
			margin: 0 !important;
			padding: 0 !important;
		}
		:global(
			html.printing-board
				*:has([data-part='board'])
				> *:not([data-part='board'], :has([data-part='board']))
		) {
			display: none !important;
		}
		:global(html.printing-board [data-part='dashboard.chart']) {
			break-inside: avoid;
		}
	}
</style>
