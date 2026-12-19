<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { TableSkeleton, DetailSkeleton } from '$lib/components/ui/skeleton';
	import { Loading } from '$lib/components/ui/loading';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { loadFailure } from '$lib/errors/report';
	import { onDestroy } from 'svelte';
	import { browser } from '$app/environment';
	import { createQuery, keepPreviousData, useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '$lib/components/ui/button';
	import { Badge } from '$lib/components/ui/badge';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import {
		fetchMantleOrg,
		fetchMantleOrgs,
		fetchMantleStats,
		formatBytes,
		type MantleOrgPage,
		type MantleOrgSort,
		type MantleStatsResponse,
		type MantleSystemStats,
		type OrgMantleStats
	} from '$lib/mantle/api';
	import { mantleHealth } from '$lib/mantle/health';

	const PAGE = 25;

	let query = $state('');
	let sort = $state<MantleOrgSort>('bytes');
	let offset = $state(0);

	let expanded = $state<string | null>(null);

	let searchTimer: ReturnType<typeof setTimeout> | null = null;
	/** The search as last applied: typing waits for a pause, since each search is a request. */
	let searched = $state('');
	const REFRESH_MS = 10_000;

	const client = useQueryClient();
	const statsQuery = createQuery(() => ({
		queryKey: ['mantle', 'stats'],
		queryFn: fetchMantleStats,
		refetchInterval: REFRESH_MS
	}));
	const orgsQuery = createQuery(() => ({
		queryKey: ['mantle', 'orgs', searched, sort, offset],
		queryFn: () => fetchMantleOrgs({ q: searched, sort, offset, limit: PAGE }),
		refetchInterval: REFRESH_MS,
		placeholderData: keepPreviousData
	}));
	const detailQuery = createQuery(() => ({
		queryKey: ['mantle', 'org', expanded],
		queryFn: () => fetchMantleOrg(expanded!),
		enabled: browser && !!expanded,
		refetchInterval: REFRESH_MS
	}));

	const stats = $derived<MantleStatsResponse | null>(statsQuery.data ?? null);
	const failed = $derived(
		statsQuery.error ? loadFailure(statsQuery.error, 'Mantle stats could not be loaded.') : null
	);
	const page = $derived<MantleOrgPage | null>(orgsQuery.data ?? null);
	const pageError = $derived(
		orgsQuery.error ? loadFailure(orgsQuery.error, 'The databases could not be loaded.') : null
	);
	const detail = $derived<OrgMantleStats | null>(expanded ? (detailQuery.data ?? null) : null);
	const detailError = $derived(
		detailQuery.error
			? loadFailure(detailQuery.error, 'The database could not be loaded.')
			: null
	);
	const loading = $derived(statsQuery.isFetching || orgsQuery.isFetching);

	async function refresh() {
		await client.invalidateQueries({ queryKey: ['mantle'] });
	}

	async function loadOrgs() {
		await orgsQuery.refetch();
	}

	onDestroy(() => {
		if (searchTimer) clearTimeout(searchTimer);
	});

	/** Search as you type, but wait for a pause: each search is a request. */
	function onSearch() {
		if (searchTimer) clearTimeout(searchTimer);
		searchTimer = setTimeout(() => {
			offset = 0;
			searched = query;
		}, 250);
	}

	function onSort(value: MantleOrgSort) {
		sort = value;
		offset = 0;
	}

	function go(next: number) {
		offset = Math.max(0, next);
	}

	function toggle(org: string) {
		expanded = expanded === org ? null : org;
	}

	function percent(used: number, max: number): number {
		return max ? Math.min(100, (used / max) * 100) : 0;
	}

	function hitRate(system: MantleSystemStats): string {
		const total = system.hits + system.misses;
		return total === 0 ? '—' : `${Math.round((system.hits / total) * 100)}%`;
	}

	/** What each kind of cached data is, in words. */
	const KIND_NAMES: Record<string, string> = {
		row: 'Single records',
		list: 'Lists',
		agg: 'Totals and counts',
		meta: 'Definitions'
	};
	const kindName = (kind: string) => KIND_NAMES[kind] ?? kind;

	/** The three warm-set tiers, by what they make fast. */
	const TIERS = [
		{ id: 'a', title: 'Sign-in and access', hint: 'Checked on every request' },
		{ id: 'b', title: 'Pages and menus', hint: 'Used to draw each screen' },
		{ id: 'c', title: 'Settings and admin', hint: 'Used by settings and integrations' }
	] as const;

	const kindEntries = $derived(
		Object.entries(stats?.system?.kind_bytes ?? {}).sort((a, b) => b[1] - a[1])
	);
	const kindTotal = $derived(kindEntries.reduce((sum, [, bytes]) => sum + bytes, 0));
	const KIND_SHADES = [
		'bg-primary',
		'bg-primary/70',
		'bg-primary/50',
		'bg-primary/35',
		'bg-primary/20'
	];

	const first = $derived(page && page.total > 0 ? page.offset + 1 : 0);
	const last = $derived(page ? Math.min(page.offset + page.limit, page.total) : 0);
</script>

<div class="flex flex-col gap-4">
	<div class="flex flex-wrap items-center justify-between gap-3">
		<p class="max-w-2xl min-w-0 flex-1 text-sm text-muted-foreground">
			Mantle keeps frequently used data in memory, so pages load without a trip to the database.
			{stats && !stats.system
				? 'This page shows what your organization keeps there.'
				: 'This page shows how full that memory is, how often it saves a database trip, and who uses it most.'}
			It refreshes every 10 seconds.
		</p>
		<Button size="sm" variant="outline" onclick={() => void refresh()} disabled={loading}>
			<AppIcon name="refresh" class="size-4 {loading ? 'animate-spin' : ''}" />
			Refresh
		</Button>
	</div>

	{#if failed && !stats}
		<LoadFailed message={failed} onRetry={refresh} retrying={loading} />
	{:else if !stats}
		<DetailSkeleton fields={6} label="Loading Mantle…" />
	{:else}
		{#if stats.system}
			{@const system = stats.system}
			{@const used = percent(system.bytes_used, system.bytes_max)}
			{@const verdict = mantleHealth(system)}

			<section
				class="flex items-start gap-3 rounded-xl border border-border bg-card p-4"
				aria-label="Status"
			>
				<span
					class="mt-1.5 inline-block size-2.5 shrink-0 rounded-full {verdict.tone === 'good'
						? 'bg-success'
						: verdict.tone === 'warn'
							? 'bg-warning'
							: 'bg-muted-foreground'}"
					aria-hidden="true"
				></span>
				<div class="min-w-0">
					<p class="font-medium">{verdict.title}</p>
					<p class="text-sm text-muted-foreground">{verdict.detail}</p>
				</div>
			</section>

			<section class="grid gap-3 sm:grid-cols-2 xl:grid-cols-4" aria-label="Summary">
				<div class="rounded-xl border border-border bg-card p-4">
					<div class="flex items-center justify-between gap-2">
						<p class="text-xs text-muted-foreground">Memory used</p>
						<Badge variant="secondary" title="Where the cached data is kept">
							{system.backend}{system.l2_redis ? ' + Redis' : ''}
						</Badge>
					</div>
					<p class="mt-1 text-2xl font-semibold tabular-nums">{formatBytes(system.bytes_used)}</p>
					<div
						class="mt-2 h-1.5 overflow-hidden rounded-full bg-muted"
						role="progressbar"
						aria-valuenow={Math.round(used)}
						aria-valuemin={0}
						aria-valuemax={100}
						aria-label="Cache memory in use"
					>
						<div
							class="h-full rounded-full {used > 90 ? 'bg-destructive' : 'bg-primary'}"
							style={`width: ${used}%`}
						></div>
					</div>
					<p class="mt-1.5 text-xs text-muted-foreground">
						{Math.round(used)}% of the {formatBytes(system.bytes_max)} limit
						{#if system.bytes_target != null && system.bytes_target !== system.bytes_max}
							· aiming for {formatBytes(system.bytes_target)}
						{/if}
					</p>
				</div>
				<div class="rounded-xl border border-border bg-card p-4">
					<p class="text-xs text-muted-foreground">Answered from memory</p>
					<p class="mt-1 text-2xl font-semibold tabular-nums">{hitRate(system)}</p>
					<p class="mt-3 text-xs text-muted-foreground tabular-nums">
						{system.hits.toLocaleString()} of {(system.hits + system.misses).toLocaleString()} lookups ·
						{system.misses.toLocaleString()} went to the database
					</p>
					{#if system.ghost_hits > 0}
						<p class="mt-1 text-xs text-muted-foreground tabular-nums">
							{system.ghost_hits.toLocaleString()} were asked for again soon after being dropped
						</p>
					{/if}
				</div>
				<div class="rounded-xl border border-border bg-card p-4">
					<p class="text-xs text-muted-foreground">Items stored</p>
					<p class="mt-1 text-2xl font-semibold tabular-nums">{system.entries.toLocaleString()}</p>
					<p class="mt-3 text-xs text-muted-foreground tabular-nums">
						{system.evictions.toLocaleString()} dropped so far to make room
						{#if system.session_entries != null}
							· {system.session_entries.toLocaleString()} are sign-in sessions
						{/if}
					</p>
				</div>
				<div class="rounded-xl border border-border bg-card p-4">
					<p class="text-xs text-muted-foreground">Who is using it</p>
					<dl class="mt-1 grid grid-cols-2 gap-2">
						<div>
							<dt class="text-xs text-muted-foreground">System</dt>
							<dd class="text-lg font-semibold tabular-nums">{formatBytes(system.kernel_bytes)}</dd>
						</div>
						<div>
							<dt class="text-xs text-muted-foreground">Apps</dt>
							<dd class="text-lg font-semibold tabular-nums">{formatBytes(system.plugin_bytes)}</dd>
						</div>
					</dl>
					<p class="mt-1.5 text-xs text-muted-foreground tabular-nums">
						{#if system.warmup && system.warmup.pending > 0}
							Preloading {system.warmup.pending.toLocaleString()} popular items…
						{:else}
							Across {stats.org_count.toLocaleString()} {stats.org_count === 1 ? 'database' : 'databases'}
						{/if}
					</p>
				</div>
			</section>

			{#if kindEntries.length}
				<section class="rounded-xl border border-border bg-card p-4">
					<h2 class="text-sm font-medium">What's in memory</h2>
					<p class="mb-3 text-xs text-muted-foreground">How the stored data splits by type.</p>
					<div class="flex h-2.5 overflow-hidden rounded-full bg-muted">
						{#each kindEntries as [kind, bytes], i (kind)}
							<div
								class={KIND_SHADES[Math.min(i, KIND_SHADES.length - 1)]}
								style={`width: ${kindTotal ? (bytes / kindTotal) * 100 : 0}%`}
								title={`${kindName(kind)}: ${formatBytes(bytes)}`}
							></div>
						{/each}
					</div>
					<ul class="mt-3 flex flex-wrap gap-x-5 gap-y-1.5 text-xs">
						{#each kindEntries as [kind, bytes], i (kind)}
							<li class="flex items-center gap-1.5">
								<span class="size-2 rounded-full {KIND_SHADES[Math.min(i, KIND_SHADES.length - 1)]}"
								></span>
								<span class="font-medium">{kindName(kind)}</span>
								<span class="text-muted-foreground tabular-nums">{formatBytes(bytes)}</span>
							</li>
						{/each}
					</ul>
				</section>
			{/if}

			<section class="rounded-xl border border-border bg-card p-4">
				<h2 class="text-sm font-medium">Always-loaded data</h2>
				<p class="mb-3 text-xs text-muted-foreground">
					Data that rarely changes but almost every request needs, kept in memory ahead of time.
					Something not loaded yet is fetched the first time it is needed.
				</p>
				<div class="grid gap-4 md:grid-cols-3">
					{#each TIERS as tier (tier.id)}
						{@const keys = system.tiers[tier.id]}
						{@const present = keys.filter((key) => key.present).length}
						<div class="rounded-lg border border-border p-3">
							<div class="flex items-start justify-between gap-2">
								<div class="min-w-0">
									<p class="text-sm font-medium">{tier.title}</p>
									<p class="text-xs text-muted-foreground">{tier.hint}</p>
								</div>
								<Badge
									variant={keys.length > 0 && present === keys.length ? 'secondary' : 'outline'}
									class="shrink-0 tabular-nums"
								>
									{keys.length === 0 ? 'None' : `${present} of ${keys.length} loaded`}
								</Badge>
							</div>
							{#if keys.length > 0}
								<details class="mt-2">
									<summary class="cursor-pointer text-xs text-muted-foreground hover:text-foreground">
										Show items
									</summary>
									<ul class="mt-1.5 space-y-1">
										{#each keys as key (key.key)}
											<li class="flex items-center gap-2 font-mono text-xs">
												<span
													class="inline-block size-2 shrink-0 rounded-full {key.present
														? 'bg-success'
														: 'bg-muted-foreground/40'}"
													title={key.present ? 'Loaded' : 'Not loaded yet'}
												></span>
												<span class="truncate">{key.key}</span>
											</li>
										{/each}
									</ul>
								</details>
							{/if}
						</div>
					{/each}
				</div>
			</section>

		{/if}

		<section class="rounded-xl border border-border bg-card">
			<div class="flex flex-wrap items-center gap-3 border-b border-border p-3">
				<h2 class="text-sm font-medium">
					Databases
					<span class="ml-1 font-normal text-muted-foreground tabular-nums">
						{stats.org_count.toLocaleString()}
					</span>
				</h2>
				<div class="ml-auto flex flex-wrap items-center gap-2">
					<div class="relative w-56">
						<AppIcon
							name="search"
							class="pointer-events-none absolute top-1/2 left-2.5 z-10 size-4 -translate-y-1/2 text-muted-foreground"
						/>
						<Input
							bind:value={query}
							oninput={onSearch}
							type="search"
							placeholder="Find a database…"
							aria-label="Find a database"
							class="pl-8"
						/>
					</div>
					<NativeSelect
						class="w-40"
						aria-label="Sort databases"
						value={sort}
						onchange={(event) => onSort(event.currentTarget.value as MantleOrgSort)}
					>
						<NativeSelectOption value="bytes">Largest first</NativeSelectOption>
						<NativeSelectOption value="entries">Most entries</NativeSelectOption>
						<NativeSelectOption value="name">Name</NativeSelectOption>
					</NativeSelect>
				</div>
			</div>

			{#if pageError && !page}
				<LoadFailed message={pageError} onRetry={loadOrgs} />
			{:else if !page}
				<TableSkeleton rows={5} columns={3} label="Loading databases…" class="border-0" />
			{:else if page.orgs.length === 0}
				<p class="px-4 py-8 text-center text-sm text-muted-foreground">
					{#if query.trim()}
						No database matches “{query.trim()}”.
					{:else}
						No database has used the cache yet. Traffic fills this in.
					{/if}
				</p>
			{:else}
				<ul class="divide-y divide-border">
					{#each page.orgs as org (org.org)}
						{@const open = expanded === org.org}
						<li>
							<button
								type="button"
								class="flex w-full items-center gap-3 px-4 py-2.5 text-left hover:bg-muted/40"
								aria-expanded={open}
								onclick={() => toggle(org.org)}
							>
								<AppIcon
									name="chevron-down"
									class="size-4 shrink-0 text-muted-foreground transition-transform {open
										? ''
										: '-rotate-90'}"
								/>
								<span class="min-w-0 flex-1 truncate font-mono text-sm">{org.org}</span>
								<span class="shrink-0 text-xs text-muted-foreground tabular-nums">
									{formatBytes(org.bytes)} · {org.entries.toLocaleString()} items
								</span>
							</button>
							{#if open}
								<div class="border-t border-border bg-muted/20 px-4 py-3">
									{#if detailError}
										<p class="text-sm text-destructive" role="alert">{detailError}</p>
									{:else if !detail}
										<Loading label="Loading…" class="py-4" />
									{:else}
										<div class="grid gap-4 md:grid-cols-2">
											<div>
												<h3
													class="mb-2 text-xs font-medium tracking-wide text-muted-foreground uppercase"
												>
													Most used apps
												</h3>
												{#if detail.hot_plugins.length === 0}
													<p class="text-xs text-muted-foreground">No recent use yet.</p>
												{:else}
													<ul class="space-y-1">
														{#each detail.hot_plugins as plugin (plugin.plugin)}
															<li class="flex justify-between gap-2 text-xs">
																<span class="truncate">{plugin.app ?? plugin.plugin}</span>
																<span class="shrink-0 text-muted-foreground tabular-nums">
																	{plugin.hits.toLocaleString()} lookups · {formatBytes(
																		plugin.bytes
																	)}
																</span>
															</li>
														{/each}
													</ul>
												{/if}
											</div>
											<div>
												<h3
													class="mb-2 text-xs font-medium tracking-wide text-muted-foreground uppercase"
												>
													Most used data
												</h3>
												{#if detail.hot_models.length === 0}
													<p class="text-xs text-muted-foreground">No recent use yet.</p>
												{:else}
													<ul class="space-y-1">
														{#each detail.hot_models as model (`${model.plugin}/${model.model}:${model.kind}`)}
															<li class="flex justify-between gap-2 text-xs">
																<span class="truncate">
																	{model.model.replaceAll('_', ' ')}
																	<span class="text-muted-foreground">
																		· {kindName(model.kind).toLowerCase()} · {model.plugin}
																	</span>
																</span>
																<span class="shrink-0 text-muted-foreground tabular-nums">
																	{model.hits.toLocaleString()} lookups · {formatBytes(model.bytes)}
																</span>
															</li>
														{/each}
													</ul>
												{/if}
											</div>
										</div>
										{#if detail.heat_updated_at}
											<p class="mt-3 text-xs text-muted-foreground">
												Usage figures cover recent activity, last updated {new Date(
													detail.heat_updated_at
												).toLocaleString()}
											</p>
										{/if}
									{/if}
								</div>
							{/if}
						</li>
					{/each}
				</ul>
				<div class="flex items-center justify-between gap-2 border-t border-border px-4 py-2.5">
					<p class="text-xs text-muted-foreground tabular-nums">
						{first.toLocaleString()}–{last.toLocaleString()} of {page.total.toLocaleString()}
					</p>
					<div class="flex gap-2">
						<Button
							size="sm"
							variant="outline"
							disabled={page.offset === 0}
							onclick={() => go(page!.offset - PAGE)}
						>
							Previous
						</Button>
						<Button
							size="sm"
							variant="outline"
							disabled={last >= page.total}
							onclick={() => go(page!.offset + PAGE)}
						>
							Next
						</Button>
					</div>
				</div>
			{/if}
		</section>
	{/if}
</div>
