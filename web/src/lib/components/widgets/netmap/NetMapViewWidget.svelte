<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import MapViewWidget from '../map/MapViewWidget.svelte';
	import { navHref } from '$lib/components/layout/nav';
	import { getPageState, interpolate, text } from '$lib/pages/pageContext.svelte';
	import { useLiveTopic } from '$lib/pages/liveTopic.svelte';
	import type { PageNode } from '$lib/dsl/types';

	type Device = {
		id?: unknown;
		name?: string;
		kind?: string;
		what?: string;
		state?: string;
		port?: string | null;
		poe?: boolean | null;
		people?: string | null;
		load?: number | null;
		weak?: boolean;
		warning?: string | null;
	};
	type Router = {
		id?: unknown;
		name?: string;
		place?: string | null;
		model?: string | null;
		state?: string;
		down?: number;
		busy?: number;
		weak?: boolean;
		devices?: Device[];
	};
	type Topo = { up?: number; down?: number; routers?: Router[] };
	type Mode = 'devices' | 'map' | 'heat';

	// shortcut: a fixed "busy" threshold (clients on one router); make it per-plan if clients ask.
	const BUSY = 12;

	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	// Reload whenever something is published on the live topic (same as the other views).
	const live = useLiveTopic(() => node.topic);
	const source = $derived(text(node.source));
	const openTemplate = $derived(text(node.open));
	const placesSource = $derived(text(node.places));
	const mapOpen = $derived(text(node.map_open));

	let mode = $state<Mode>('devices');
	let data = $state<Topo>({});
	let error = $state<string | null>(null);
	let loaded = $state(false);
	let chosen = $state<string | null>(null);
	let search = $state('');
	let latest = 0;

	async function load() {
		const now = ++latest;
		if (!source || !page) {
			loaded = true;
			return;
		}
		const result = await page.call(source, page.args);
		if (now !== latest) return;
		loaded = true;
		if (
			result.ok &&
			result.data &&
			typeof result.data === 'object' &&
			!Array.isArray(result.data)
		) {
			data = result.data as Topo;
			error = null;
		} else {
			error = result.ok ? null : (result.error ?? 'The network map could not be loaded.');
		}
	}

	$effect(() => {
		void [page?.plugin, page?.tick, live.n, source];
		untrack(() => void load());
	});

	const mapNode = $derived({
		type: 'view',
		source: placesSource,
		open: mapOpen,
		place: text(node.place),
		topic: node.topic
	} as PageNode);

	const routers = $derived(data.routers ?? []);
	const filtered = $derived(
		routers.filter((r) => {
			const q = search.trim().toLowerCase();
			return !q || `${r.name ?? ''} ${r.place ?? ''}`.toLowerCase().includes(q);
		})
	);
	// Keep the chosen router if it is still in the list, otherwise fall back to the first.
	const selected = $derived(filtered.find((r) => String(r.id) === chosen) ?? filtered[0]);

	// A customer's own router on a subscription gets its own icon; the rest are our equipment.
	const kindIcon = (kind?: string) =>
		kind === 'switch'
			? 'boxes'
			: kind === 'extender'
				? 'radio'
				: kind === 'subscription'
					? 'building-2'
					: 'wifi';

	const stateHue = (state?: string) =>
		state === 'online'
			? 'var(--success)'
			: state === 'offline'
				? 'var(--destructive)'
				: 'var(--muted-foreground)';

	// Heat: weak signal is the thing to act on, then congestion, then a healthy load, then idle.
	const heatHue = (load?: number | null, weak?: boolean) =>
		weak
			? 'var(--warning)'
			: (load ?? 0) >= BUSY
				? 'var(--destructive)'
				: (load ?? 0) > 0
					? 'var(--success)'
					: 'var(--muted-foreground)';

	const deviceHue = (d: Device) => (mode === 'heat' ? heatHue(d.load, d.weak) : stateHue(d.state));
	const routerHue = (r: Router) => (mode === 'heat' ? heatHue(r.busy, r.weak) : stateHue(r.state));

	const detail = (d: Device) => {
		const bits: string[] = [];
		if (d.people) bits.push(String(d.people));
		if (d.port) bits.push(d.poe ? `${d.port} · PoE` : String(d.port));
		return bits.join(' · ');
	};

	function openDevice(d: Device) {
		if (!openTemplate || d.id == null) return;
		goto(navHref(interpolate(openTemplate, { id: String(d.id) })));
	}

	const modes = $derived<{ id: Mode; label: string }[]>([
		{ id: 'devices', label: 'Devices' },
		...(placesSource ? [{ id: 'map' as Mode, label: 'Map' }] : []),
		{ id: 'heat', label: 'Heat' }
	]);
</script>

<div class="space-y-3">
	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}

	<div class="flex gap-1" role="tablist" aria-label="Map view">
		{#each modes as m (m.id)}
			<button
				type="button"
				role="tab"
				aria-selected={mode === m.id}
				onclick={() => (mode = m.id)}
				class="rounded-md border border-border px-3 py-1 text-sm hover:bg-muted/60 aria-selected:bg-muted aria-selected:font-medium"
			>
				{m.label}
			</button>
		{/each}
	</div>

	{#if mode === 'map'}
		<MapViewWidget node={mapNode} />
	{:else if loaded && routers.length === 0 && !error}
		<div class="rounded-md border border-border bg-muted/20 p-6 text-center">
			<p class="text-sm font-medium">No routers yet</p>
			<p class="text-sm text-muted-foreground">Add a router to see it on the map.</p>
		</div>
	{:else}
		<div class="grid gap-4 sm:grid-cols-[minmax(0,220px)_minmax(0,1fr)]">
			<div class="space-y-2">
				<div class="flex gap-2">
					<span
						class="flex-1 rounded-md px-2 py-1 text-center text-xs font-medium text-success"
						style="background: color-mix(in srgb, var(--success) 14%, transparent)"
						>{data.up ?? 0} up</span
					>
					<span
						class="flex-1 rounded-md px-2 py-1 text-center text-xs font-medium text-destructive"
						style="background: color-mix(in srgb, var(--destructive) 14%, transparent)"
						>{data.down ?? 0} down</span
					>
				</div>

				<label class="sr-only" for="netmap-search">Find a router</label>
				<input
					id="netmap-search"
					type="search"
					placeholder="Find a router"
					bind:value={search}
					class="w-full rounded-md border border-border bg-background px-2 py-1.5 text-sm"
				/>

				<ul class="space-y-1">
					{#each filtered as r (String(r.id))}
						<li>
							<button
								type="button"
								onclick={() => (chosen = String(r.id))}
								aria-pressed={!!selected && String(selected.id) === String(r.id)}
								class="flex w-full items-center gap-2 rounded-md px-2 py-2 text-left text-sm hover:bg-muted/60"
								class:bg-muted={!!selected && String(selected.id) === String(r.id)}
							>
								<span
									class="size-2 shrink-0 rounded-full"
									style="background: {routerHue(r)}"
									aria-hidden="true"
								></span>
								<span class="min-w-0 flex-1 truncate">
									{r.name}
									{#if r.place}<span class="text-muted-foreground"> · {r.place}</span>{/if}
								</span>
								{#if mode === 'heat'}
									<span class="shrink-0 text-xs text-muted-foreground">{r.busy ?? 0}</span>
								{:else if (r.down ?? 0) > 0}
									<span class="shrink-0 text-xs text-destructive">{r.down} down</span>
								{:else}
									<span class="shrink-0 text-xs text-muted-foreground"
										>{(r.devices ?? []).length}</span
									>
								{/if}
							</button>
						</li>
					{/each}
				</ul>
			</div>

			<div class="rounded-md border border-border bg-card p-3">
				{#if selected}
					<div class="mb-3 flex items-center gap-2 border-b border-border pb-3">
						<AppIcon name="network" class="size-5" style="color: {routerHue(selected)}" />
						<div class="min-w-0">
							<p class="truncate text-sm font-medium">{selected.name}</p>
							<p class="truncate text-xs text-muted-foreground">
								{selected.model ?? 'Router'}{selected.place ? ` · ${selected.place}` : ''}
							</p>
						</div>
					</div>

					{#if (selected.devices ?? []).length === 0}
						<p class="py-6 text-center text-sm text-muted-foreground">
							Nothing is hanging off this router yet.
						</p>
					{:else}
						<div class="grid grid-cols-[repeat(auto-fill,minmax(110px,1fr))] gap-2">
							{#snippet tile(d: Device)}
								<AppIcon name={kindIcon(d.kind)} class="size-6" style="color: {deviceHue(d)}" />
								<span class="w-full truncate text-xs font-medium">{d.name}</span>
								<span class="w-full truncate text-xs text-muted-foreground">{d.what}</span>
								{#if detail(d)}
									<span class="w-full truncate text-xs text-muted-foreground">{detail(d)}</span>
								{/if}
								{#if mode === 'heat' && d.weak}
									<span class="text-xs text-warning">weak signal</span>
								{:else if d.warning}
									<AppIcon name="warning" class="size-4 text-warning" />
								{/if}
							{/snippet}
							{#each selected.devices ?? [] as d (String(d.id))}
								{#if openTemplate}
									<button
										type="button"
										onclick={() => openDevice(d)}
										title={d.warning ?? undefined}
										class="flex flex-col items-center gap-1 rounded-md border border-border p-3 text-center hover:bg-muted/60"
									>
										{@render tile(d)}
									</button>
								{:else}
									<div
										title={d.warning ?? undefined}
										class="flex flex-col items-center gap-1 rounded-md border border-border p-3 text-center"
									>
										{@render tile(d)}
									</div>
								{/if}
							{/each}
						</div>
					{/if}
				{:else if loaded}
					<p class="py-6 text-center text-sm text-muted-foreground">
						No router matches your search.
					</p>
				{/if}
			</div>
		</div>

		<div class="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
			{#if mode === 'heat'}
				<span class="flex items-center gap-1"
					><span class="size-2 rounded-full" style="background: var(--success)"></span>in use</span
				>
				<span class="flex items-center gap-1"
					><span class="size-2 rounded-full" style="background: var(--destructive)"></span>busy ({BUSY}+)</span
				>
				<span class="flex items-center gap-1"
					><span class="size-2 rounded-full" style="background: var(--warning)"></span>weak signal</span
				>
				<span class="flex items-center gap-1"
					><span class="size-2 rounded-full" style="background: var(--muted-foreground)"
					></span>idle</span
				>
			{:else}
				<span class="flex items-center gap-1"
					><span class="size-2 rounded-full" style="background: var(--success)"></span>up</span
				>
				<span class="flex items-center gap-1"
					><span class="size-2 rounded-full" style="background: var(--destructive)"
					></span>down</span
				>
				<span class="flex items-center gap-1"
					><span class="size-2 rounded-full" style="background: var(--muted-foreground)"
					></span>unknown</span
				>
			{/if}
		</div>
	{/if}
</div>
