<script lang="ts">
	import { createQuery, keepPreviousData } from '@tanstack/svelte-query';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { Button } from '$lib/components/ui/button';
	import ChartView from '$lib/components/ui/chart/ChartView.svelte';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import * as Tabs from '$lib/components/ui/tabs';
	import type { SeriesCard } from '$lib/components/widgets/board/types';
	import { loadFailure } from '$lib/errors/report';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import {
		fetchRequests,
		formatMs,
		formatShare,
		pointLabel,
		type RequestPeriod,
		type RequestReport
	} from '$lib/requests/api';
	import FigureTable from './FigureTable.svelte';
	import SeenTable from './SeenTable.svelte';

	const REFRESH_MS = 15_000;
	const PERIODS: { id: RequestPeriod; label: string }[] = [
		{ id: 'hour', label: 'Last hour' },
		{ id: 'day', label: 'Last 24 hours' },
		{ id: 'week', label: 'Last 7 days' }
	];
	let period = $state<RequestPeriod>('day');
	let tab = $state('routes');

	const query = createQuery(() => ({
		queryKey: ['requests', period],
		queryFn: () => fetchRequests(period),
		refetchInterval: REFRESH_MS,
		staleTime: 0,
		placeholderData: keepPreviousData
	}));
	const report = $derived<RequestReport | null>(query.data ?? null);
	const failed = $derived(
		query.error ? loadFailure(query.error, 'The requests could not be loaded.') : null
	);
	const refresh = async () => {
		await query.refetch();
	};

	const tiles = $derived.by(() => {
		if (!report) return [];
		const { requests: all, database } = report;
		return [
			{
				label: 'Requests',
				value: all.count.toLocaleString(),
				note: `${report.people.toLocaleString()} signed-in ${report.people === 1 ? 'user' : 'users'}`
			},
			{
				label: 'Average response',
				value: formatMs(all.average_ms),
				note: `half within ${formatMs(all.median_ms)}`
			},
			{
				label: '95% answered within',
				value: formatMs(all.p95_ms),
				note: `99% within ${formatMs(all.p99_ms)}, slowest ${formatMs(all.max_ms)}`
			},
			{
				label: 'Database per request',
				value: formatMs(all.database_ms),
				note: `${formatShare(all.database_ms ?? 0, all.average_ms ?? 0)} of the response time`
			},
			{
				label: 'Database answers in',
				value: formatMs(database.average_ms),
				note: `95% within ${formatMs(database.p95_ms)}, ${database.count.toLocaleString()} calls`
			},
			{
				label: 'Errors',
				value: all.errors.toLocaleString(),
				note: `${formatShare(all.errors, all.count)} of requests; ${all.refused.toLocaleString()} refused`,
				bad: all.errors > 0
			}
		];
	});

	/** `null` leaves a gap in a line: a quiet hour is not an answer in 0 ms. */
	function chart(
		kind: 'bar' | 'line',
		title: string,
		series: { name: string; values: (number | null)[] }[]
	): SeriesCard {
		const points = report?.points ?? [];
		return {
			kind,
			title,
			categories: points.map((point) => pointLabel(point.at, period)),
			keys: points.map((point) => point.at),
			series: series.map((one) => ({ ...one, measure: one.name, values: one.values as number[] })),
			dimensions: [null]
		};
	}
	const round = (ms: number | null) => (ms === null ? null : Math.round(ms * 10) / 10);
	const points = $derived(report?.points ?? []);
	const charts = $derived([
		chart('bar', 'Requests', [
			{ name: 'Requests', values: points.map((point) => point.requests.count) }
		]),
		chart('line', 'Response time per request, in ms', [
			{ name: 'Average', values: points.map((point) => round(point.requests.average_ms)) },
			{ name: 'Database part', values: points.map((point) => round(point.requests.database_ms)) }
		]),
		chart('line', 'Slowest 5% take longer than, in ms', [
			{ name: '95% within', values: points.map((point) => round(point.requests.p95_ms)) }
		]),
		chart('bar', 'Errors', [
			{ name: 'Errors', values: points.map((point) => point.requests.errors) }
		])
	]);
	/** Counting began inside the chosen period, so its figures cover less than its name says. */
	const partial = $derived(
		report?.counted_from && report.counted_from > report.from ? report.counted_from : null
	);
</script>

<div class="space-y-4" data-testid="requests">
	<div class="flex flex-wrap items-center gap-2">
		<div class="flex flex-wrap gap-1" role="group" aria-label="Period">
			{#each PERIODS as one (one.id)}
				<Button
					size="sm"
					variant={period === one.id ? 'default' : 'outline'}
					aria-pressed={period === one.id}
					onclick={() => (period = one.id)}
				>
					{one.label}
				</Button>
			{/each}
		</div>
		<Button
			size="sm"
			variant="outline"
			class="ml-auto"
			onclick={refresh}
			disabled={query.isFetching}
		>
			<AppIcon name="refresh" class="size-3.5" />
			Refresh
		</Button>
	</div>

	{#if failed && !report}
		<LoadFailed message={failed} onRetry={refresh} retrying={query.isFetching} />
	{:else if !report}
		<div class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
			{#each [1, 2, 3, 4, 5, 6] as n (n)}
				<Skeleton class="h-24 w-full" />
			{/each}
		</div>
	{:else}
		{#if failed}
			<p class="text-sm text-destructive" role="alert">{failed} Showing the last result.</p>
		{/if}
		{#if partial}
			<p class="text-sm text-muted-foreground">
				Counting started {new Date(partial * 1000).toLocaleString()}, so this period is not complete
				yet.
			</p>
		{/if}

		<dl class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
			{#each tiles as tile (tile.label)}
				<div class="rounded-md border border-border bg-card p-4">
					<dt class="text-xs text-muted-foreground">{tile.label}</dt>
					<dd class="mt-1 text-2xl font-semibold {tile.bad ? 'text-destructive' : ''}">
						{tile.value}
					</dd>
					<dd class="mt-1 text-xs text-muted-foreground">{tile.note}</dd>
				</div>
			{/each}
		</dl>

		<div class="grid gap-3 xl:grid-cols-2">
			{#each charts as card (card.title)}
				<section class="min-w-0 rounded-md border border-border bg-card p-4">
					<h2 class="mb-2 text-sm font-medium">{card.title}</h2>
					<ChartView {card} />
				</section>
			{/each}
		</div>

		<section class="min-w-0 rounded-md border border-border bg-card p-4">
			<Tabs.Root bind:value={tab}>
				<div class="overflow-x-auto">
					<Tabs.List>
						<Tabs.Trigger value="routes">Requests</Tabs.Trigger>
						<Tabs.Trigger value="users">Users</Tabs.Trigger>
						{#if !orgStore.isSingle}
							<Tabs.Trigger value="orgs">Organizations</Tabs.Trigger>
						{/if}
						<Tabs.Trigger value="database">Database</Tabs.Trigger>
						<Tabs.Trigger value="slowest">Slowest</Tabs.Trigger>
						<Tabs.Trigger value="failures">Failures ({report.failures.length})</Tabs.Trigger>
					</Tabs.List>
				</div>
				<Tabs.Content value="routes">
					<FigureTable rows={report.routes} nameLabel="Request" />
				</Tabs.Content>
				<Tabs.Content value="users">
					<FigureTable rows={report.users} nameLabel="User" />
				</Tabs.Content>
				{#if !orgStore.isSingle}
					<Tabs.Content value="orgs">
						<FigureTable rows={report.orgs} nameLabel="Organization" />
					</Tabs.Content>
				{/if}
				<Tabs.Content value="database">
					<FigureTable
						rows={report.commands}
						nameLabel="App · data · command"
						countLabel="Calls"
						commands
					/>
				</Tabs.Content>
				<Tabs.Content value="slowest"><SeenTable rows={report.slowest} /></Tabs.Content>
				<Tabs.Content value="failures">
					<SeenTable rows={report.failures} failures />
				</Tabs.Content>
			</Tabs.Root>
		</section>

		<p class="max-w-3xl text-xs text-muted-foreground">
			Refreshes every {REFRESH_MS / 1000} seconds while this tab is open. Database times are the reads
			and writes of your apps, with their access checks; Aether's own small lookups are not in them. Refused
			means an answer such as “sign in first” or “not found”. The app's own files are not counted.
		</p>
	{/if}
</div>
