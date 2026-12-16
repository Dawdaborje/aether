<script lang="ts">
	import { untrack } from 'svelte';
	import { Button } from '$lib/components/ui/button';
	import { ChartView } from '$lib/components/ui/chart';
	import { getPageState, text } from '$lib/pages/pageContext.svelte';
	import type { PageNode } from '$lib/dsl/types';
	import PivotCardView from '../board/PivotCardView.svelte';
	import TableCardView from '../board/TableCardView.svelte';
	import { reportData, seriesCard, type ReportData } from './shape';
	import {
		crossCard,
		dimensionsOf,
		emptyDraft,
		fromQuery,
		tableCard,
		toQuery,
		type Draft
	} from './builder';

	// `<view type="report_builder">`: build a report, keep it, open it again.
	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	const FN = $derived({
		sources: text(node.sources) ?? 'report_sources',
		list: text(node.list) ?? 'list_reports',
		save: text(node.save) ?? 'save_report',
		remove: text(node.delete) ?? 'delete_report',
		run: text(node.run) ?? 'run_report',
		snapshot: text(node.snapshot) ?? 'snapshot_report',
		snapshots: text(node.snapshots) ?? 'report_snapshots',
		submit: text(node.submit) ?? 'submit_report',
		subscribe: text(node.subscribe) ?? 'subscribe_report'
	});

	interface Field {
		name: string;
		label: string | null;
		type: string;
		options: { value: string; label: string }[];
	}
	interface Saved {
		id: string;
		title: string;
		query: unknown;
		view: string;
		visibility: string;
		can_edit: boolean;
		pinned?: boolean;
		every?: string;
	}
	interface Snapshot {
		id: string;
		taken_at: string;
		rows: unknown[];
		total: unknown;
	}

	const PERIODS = [
		'today',
		'this_week',
		'this_month',
		'last_month',
		'this_quarter',
		'this_year',
		'last_year',
		'last_7_days',
		'last_30_days',
		'last_90_days'
	];
	const words = (s: string) => s.replaceAll('_', ' ');

	let sources = $state<{ name: string; fields: Field[] }[]>([]);
	let reports = $state<Saved[]>([]);
	let canShare = $state(false);
	let draft = $state<Draft>(emptyDraft());
	let current = $state<Saved | null>(null);
	let title = $state('');
	let view = $state('table');
	let chart = $state<'bar' | 'line' | 'area' | 'pie'>('bar');
	let visibility = $state('private');
	let pinned = $state(false);
	let every = $state('never');
	let data = $state<ReportData | null>(null);
	let rowTotals = $state<ReportData | null>(null);
	let history = $state<Snapshot[]>([]);
	/** The snapshot being looked at instead of the live figures. */
	let frozen = $state('');
	let error = $state<string | null>(null);
	let notice = $state<string | null>(null);
	let latest = 0;

	const fields = $derived(sources.find((s) => s.name === draft.model)?.fields ?? []);
	const numeric = $derived(fields.filter((f) => /int|float|decimal|number|money/.test(f.type)));
	const temporal = $derived(fields.filter((f) => f.type === 'date' || f.type === 'datetime'));
	const optionsOf = (name: string) => fields.find((f) => f.name === name)?.options ?? [];
	const query = $derived(toQuery(draft));
	const names = $derived(dimensionsOf(draft));
	const measureLabel = $derived(
		draft.fn === 'count' ? 'Count' : `${draft.fn} of ${words(draft.field)}`
	);

	async function call(fn: string, args: Record<string, unknown>) {
		const result = await page!.call(fn, args);
		error = result.ok ? null : (result.error ?? 'That did not work.');
		return result.ok ? ((result.data ?? {}) as Record<string, unknown>) : null;
	}

	async function loadLists() {
		if (!page) return;
		const [s, l] = await Promise.all([call(FN.sources, {}), call(FN.list, {})]);
		sources = (s?.sources as typeof sources) ?? [];
		reports = (l?.reports as Saved[]) ?? [];
		canShare = l?.can_share === true;
	}

	$effect(() => {
		void page?.plugin;
		untrack(() => void loadLists());
	});

	async function preview(payload: Record<string, unknown>) {
		const now = ++latest;
		const answer = await call(FN.run, { query: payload });
		if (now !== latest) return;
		data = answer ? reportData(answer) : null;
		const first = (answer?.subtotals as Record<string, unknown[]> | undefined)?.['1'];
		rowTotals = first ? reportData({ rows: first }) : null;
	}

	$effect(() => {
		const payload = query && $state.snapshot(query);
		if (!payload || frozen) return;
		const timer = setTimeout(() => untrack(() => void preview(payload)), 400);
		return () => clearTimeout(timer);
	});

	async function open(report: Saved | null) {
		current = report;
		draft = report ? fromQuery(report.query) : emptyDraft();
		title = report?.title ?? '';
		view = report?.view ?? 'table';
		visibility = report?.visibility ?? 'private';
		pinned = report?.pinned === true;
		every = report?.every ?? 'never';
		data = null;
		rowTotals = null;
		frozen = '';
		notice = null;
		history = [];
		if (report) await loadHistory(report.id);
	}

	async function loadHistory(id: string) {
		const answer = await call(FN.snapshots, { saved: id });
		history = (answer?.snapshots as Snapshot[]) ?? [];
	}

	function show(id: string) {
		frozen = id;
		const taken = history.find((s) => s.id === id);
		if (!taken) return;
		data = reportData(taken);
		rowTotals = null;
	}

	async function save(asNew = false) {
		if (!query) return;
		const id = !asNew && current?.can_edit ? current.id : undefined;
		const answer = await call(FN.save, {
			id,
			title,
			view,
			visibility,
			pinned,
			query: $state.snapshot(query)
		});
		if (!answer) return;
		notice = 'Saved';
		await loadLists();
		current = reports.find((r) => r.id === (answer.id ?? id)) ?? current;
	}

	async function remove() {
		if (!current || !confirm(`Delete “${current.title}” and its snapshots?`)) return;
		if (!(await call(FN.remove, { id: current.id }))) return;
		await open(null);
		await loadLists();
	}

	async function freeze() {
		if (!current || !(await call(FN.snapshot, { saved: current.id }))) return;
		notice = 'Snapshot taken';
		await loadHistory(current.id);
	}

	async function background() {
		if (current && (await call(FN.submit, { saved: current.id }))) {
			notice = 'Running. You will be notified.';
		}
	}

	async function subscribe() {
		if (!current || !(await call(FN.subscribe, { saved: current.id, every }))) return;
		notice = every === 'never' ? 'No more emails' : `You will get it every ${every}`;
		await loadLists();
	}

	function setSource(model: string) {
		draft = { ...emptyDraft(), model };
		data = null;
		frozen = '';
	}

	const input =
		'h-9 w-full min-w-0 rounded-md border border-input bg-background px-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring';
	const label = 'mb-1 block text-xs font-medium text-muted-foreground';
</script>

<div class="grid gap-4 lg:grid-cols-[14rem_18rem_1fr]" data-part="report_builder">
	<nav aria-label="Saved reports" class="space-y-1">
		<Button size="sm" variant="outline" class="w-full" onclick={() => void open(null)}>
			New report
		</Button>
		<ul>
			{#each reports as report (report.id)}
				<li>
					<button
						type="button"
						class="w-full truncate rounded px-2 py-1 text-left text-sm hover:bg-accent {current?.id ===
						report.id
							? 'bg-accent font-medium'
							: ''}"
						aria-current={current?.id === report.id ? 'page' : undefined}
						onclick={() => void open(report)}>{report.title}</button
					>
				</li>
			{:else}
				<li class="px-2 py-1 text-sm text-muted-foreground">Nothing saved yet.</li>
			{/each}
		</ul>
	</nav>

	<div class="space-y-3">
		<label class="block">
			<span class={label}>Data</span>
			<select class={input} value={draft.model} onchange={(e) => setSource(e.currentTarget.value)}>
				<option value="">Choose…</option>
				{#each sources as source (source.name)}
					<option value={source.name}>{words(source.name)}</option>
				{/each}
			</select>
		</label>

		{#if draft.model}
			{#each draft.dimensions as dim, i (i)}
				<div class="flex gap-1">
					<label class="min-w-0 flex-1">
						<span class={label}>{i ? 'Across' : 'Group by'}</span>
						<select class={input} bind:value={dim.field} onchange={() => (dim.grain = '')}>
							<option value="">{i ? 'None' : 'Choose…'}</option>
							{#each fields as f (f.name)}
								<option value={f.name}>{f.label ?? words(f.name)}</option>
							{/each}
						</select>
					</label>
					{#if temporal.some((f) => f.name === dim.field)}
						<label class="w-24">
							<span class={label}>Per</span>
							<select class={input} bind:value={dim.grain}>
								{#each ['', 'day', 'week', 'month', 'quarter', 'year'] as grain (grain)}
									<option value={grain}>{grain || 'exact'}</option>
								{/each}
							</select>
						</label>
					{/if}
				</div>
			{/each}
			{#if draft.dimensions.length < 2}
				<Button
					size="sm"
					variant="ghost"
					onclick={() => draft.dimensions.push({ field: '', grain: '' })}>Add a second group</Button
				>
			{/if}

			<div class="flex gap-1">
				<label class="w-28">
					<span class={label}>Measure</span>
					<select class={input} bind:value={draft.fn}>
						{#each ['count', 'sum', 'avg', 'min', 'max'] as fn (fn)}
							<option value={fn}>{fn}</option>
						{/each}
					</select>
				</label>
				{#if draft.fn !== 'count'}
					<label class="min-w-0 flex-1">
						<span class={label}>Of</span>
						<select class={input} bind:value={draft.field}>
							<option value="">Choose…</option>
							{#each numeric as f (f.name)}
								<option value={f.name}>{f.label ?? words(f.name)}</option>
							{/each}
						</select>
					</label>
				{/if}
			</div>

			{#each draft.conditions as condition, i (i)}
				<div class="flex gap-1">
					<select class={input} aria-label="Field" bind:value={condition.field}>
						<option value="">Field…</option>
						{#each fields as f (f.name)}
							<option value={f.name}>{f.label ?? words(f.name)}</option>
						{/each}
					</select>
					{#if optionsOf(condition.field).length}
						<select class={input} aria-label="Value" bind:value={condition.value}>
							{#each optionsOf(condition.field) as option (option.value)}
								<option value={option.value}>{option.label}</option>
							{/each}
						</select>
					{:else}
						<input class={input} aria-label="Value" bind:value={condition.value} />
					{/if}
					<Button
						size="sm"
						variant="ghost"
						aria-label="Remove condition"
						onclick={() => draft.conditions.splice(i, 1)}>×</Button
					>
				</div>
			{/each}
			<Button
				size="sm"
				variant="ghost"
				onclick={() => draft.conditions.push({ field: '', value: '' })}>Add a condition</Button
			>

			{#if temporal.length}
				<div class="flex gap-1">
					<label class="min-w-0 flex-1">
						<span class={label}>Dated by</span>
						<select class={input} bind:value={draft.dateField}>
							<option value="">—</option>
							{#each temporal as f (f.name)}
								<option value={f.name}>{f.label ?? words(f.name)}</option>
							{/each}
						</select>
					</label>
					<label class="min-w-0 flex-1">
						<span class={label}>Period</span>
						<select class={input} bind:value={draft.period}>
							<option value="">All time</option>
							{#each PERIODS as period (period)}
								<option value={period}>{words(period)}</option>
							{/each}
						</select>
					</label>
				</div>
			{/if}

			<label class="block">
				<span class={label}>Show as</span>
				<select class={input} bind:value={view}>
					<option value="table">Table</option>
					<option value="pivot">Pivot</option>
					<option value="graph">Graph</option>
				</select>
			</label>
			{#if view === 'graph'}
				<label class="block">
					<span class={label}>Chart</span>
					<select class={input} bind:value={chart}>
						{#each ['bar', 'line', 'area', 'pie'] as kind (kind)}
							<option value={kind}>{kind}</option>
						{/each}
					</select>
				</label>
			{/if}

			<label class="block">
				<span class={label}>Name</span>
				<input class={input} bind:value={title} maxlength="120" />
			</label>
			{#if canShare}
				<label class="block">
					<span class={label}>Who sees it (private, org or role:name)</span>
					<input class={input} bind:value={visibility} />
				</label>
			{/if}
			<label class="flex items-center gap-2 text-sm">
				<input type="checkbox" bind:checked={pinned} />
				Pin to the board
			</label>
			{#if current}
				<label class="block">
					<span class={label}>Email me the saved report</span>
					<select class={input} bind:value={every} onchange={() => void subscribe()}>
						<option value="never">Never</option>
						<option value="day">Every day</option>
						<option value="week">Every week</option>
						<option value="month">Every month</option>
					</select>
				</label>
			{/if}
			<div class="flex flex-wrap items-center gap-1">
				<Button
					size="sm"
					disabled={!query || !title.trim() || (current !== null && !current.can_edit)}
					onclick={() => void save()}>Save</Button
				>
				{#if current}
					<Button
						size="sm"
						variant="outline"
						disabled={!query || !title.trim()}
						onclick={() => void save(true)}>Save a copy</Button
					>
					<Button size="sm" variant="outline" onclick={() => void freeze()}>Snapshot</Button>
					<Button size="sm" variant="outline" onclick={() => void background()}>
						Run in background
					</Button>
					{#if current.can_edit}
						<Button size="sm" variant="ghost" onclick={() => void remove()}>Delete</Button>
					{/if}
				{/if}
				<span class="text-sm text-muted-foreground" aria-live="polite">{notice ?? ''}</span>
			</div>
		{/if}
	</div>

	<div class="min-w-0 space-y-3">
		{#if error}
			<p class="text-sm text-destructive" role="alert">{error}</p>
		{/if}
		{#if history.length}
			<label class="flex items-center gap-2 text-xs text-muted-foreground">
				Figures
				<select class="{input} w-auto" value={frozen} onchange={(e) => show(e.currentTarget.value)}>
					<option value="">Now</option>
					{#each history as taken (taken.id)}
						<option value={taken.id}>As of {new Date(taken.taken_at).toLocaleString()}</option>
					{/each}
				</select>
			</label>
		{/if}
		{#if !data}
			<p class="text-sm text-muted-foreground">Choose the data and what to group it by.</p>
		{:else if view === 'graph'}
			<ChartView
				card={seriesCard(data, chart, names[0], names[1] ?? '', [
					{ name: 'value', label: measureLabel }
				])}
			/>
		{:else if view === 'pivot'}
			<PivotCardView card={crossCard(data, rowTotals, names, draft)} />
		{:else}
			<TableCardView card={tableCard(data, names, measureLabel)} />
		{/if}
	</div>
</div>
