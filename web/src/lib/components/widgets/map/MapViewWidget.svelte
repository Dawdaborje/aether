<script lang="ts">
	import { untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { Button } from '$lib/components/ui/button';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { navHref } from '$lib/components/layout/nav';
	import { getPageState, interpolate, keyOf, rowsOf, text } from '$lib/pages/pageContext.svelte';
	import { useLiveTopic } from '$lib/pages/liveTopic.svelte';
	import type { PageNode } from '$lib/dsl/types';
	import type { Row } from '../tree/tree';
	import { MAX_ZOOM, cluster, fit, project, ring, tiles, unproject } from './map';

	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	const live = useLiveTopic(() => node.topic);
	const source = $derived(text(node.source));
	const openTemplate = $derived(text(node.open));
	// The function that gives something its place: called with { id, lat, lon }.
	const placeFn = $derived(text(node.place));
	const HEIGHT = 420;
	// From here on a marker shows what stands around it.
	const NEAR_ZOOM = 12;
	// More would leave the map.
	const NEAR_MOST = 76;

	type Near = { id: unknown; name?: string; kind?: string; state?: string; href?: string };
	type View = { lat: number; lon: number; zoom: number };

	let width = $state(600);
	let rows = $state<Row[]>([]);
	let error = $state<string | null>(null);
	let view = $state<{ lat: number; lon: number; zoom: number } | null>(null);
	let asTable = $state(false);
	let start = $state<View | null>(null);
	let unplaced = $state<{ id: unknown; label?: string }[]>([]);
	let placing = $state<{ id: unknown; label?: string } | null>(null);
	let latest = 0;

	const places = $derived(
		rows.flatMap((row) => {
			const lat = row.lat === null || row.lat === '' ? NaN : Number(row.lat);
			const lon = row.lon === null || row.lon === '' ? NaN : Number(row.lon);
			if (!Number.isFinite(lat) || !Number.isFinite(lon)) return [];
			const id = keyOf(row.id);
			return [
				{ id, lat, lon, label: String(row.label ?? id), group: String(row.group ?? ''), row }
			];
		})
	);
	const groups = $derived([...new Set(places.map((p) => p.group).filter(Boolean))]);
	const colour = (group: string) => `var(--chart-${(Math.max(0, groups.indexOf(group)) % 8) + 1})`;

	async function load() {
		const now = ++latest;
		if (!source || !page) return;
		const result = await page.call(source, page.args);
		if (now !== latest) return;
		if (result.ok) {
			rows = rowsOf(result.data) as Row[];
			const more = result.data as { start?: View; unplaced?: typeof unplaced } | null;
			start = more?.start ?? null;
			unplaced = more?.unplaced ?? [];
		}
		error = result.ok ? null : (result.error ?? 'The places could not be loaded.');
	}

	$effect(() => {
		void [page?.plugin, page?.tick, live.n, source];
		untrack(() => void load());
	});

	// The first places set the view; panning and zooming keep it from then on.
	$effect(() => {
		if (!view && places.length) view = fit(places, width, HEIGHT);
	});

	const shown = $derived(view ?? start ?? { lat: 20, lon: 0, zoom: 1 });
	const origin = $derived.by(() => {
		const c = project(shown.lat, shown.lon, shown.zoom);
		return { x: c.x - width / 2, y: c.y - HEIGHT / 2 };
	});
	const markers = $derived(cluster(places, shown.zoom));

	function pan(dx: number, dy: number) {
		const c = project(shown.lat, shown.lon, shown.zoom);
		view = { ...unproject({ x: c.x + dx, y: c.y + dy }, shown.zoom), zoom: shown.zoom };
	}
	function zoom(by: number, lat = shown.lat, lon = shown.lon) {
		view = { lat, lon, zoom: Math.max(1, Math.min(MAX_ZOOM, shown.zoom + by)) };
	}

	const nearOf = (row: Row) =>
		shown.zoom >= NEAR_ZOOM && Array.isArray(row.near)
			? (row.near as Near[]).slice(0, NEAR_MOST)
			: [];
	const nearIcon = (kind?: string) =>
		kind === 'internet'
			? 'globe'
			: kind === 'switch'
				? 'boxes'
				: kind === 'extender'
					? 'radio'
					: kind === 'subscription'
						? 'building-2'
						: 'wifi';
	const nearHue = (state?: string) =>
		state === 'online'
			? 'var(--success)'
			: state === 'offline'
				? 'var(--destructive)'
				: state === 'warning'
					? 'var(--warning)'
					: 'var(--muted-foreground)';
	const nearSays = (state?: string) =>
		state === 'online'
			? 'up'
			: state === 'offline'
				? 'down'
				: state === 'warning'
					? 'losing data'
					: 'unknown';

	async function put(lat: number, lon: number) {
		if (!placing || !page || !placeFn) return;
		const { id } = placing;
		placing = null;
		const result = await page.call(placeFn, { id, lat, lon });
		if (!result.ok) {
			error = result.error ?? 'The place could not be saved.';
			return;
		}
		view = { lat, lon, zoom: Math.max(shown.zoom, 15) };
		await load();
	}
	function pressed(event: MouseEvent) {
		// The end of a drag is no choice of a place.
		if (!placing || dragged || (event.target as HTMLElement).closest('button, a')) return;
		const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
		const at = { x: origin.x + event.clientX - box.left, y: origin.y + event.clientY - box.top };
		const { lat, lon } = unproject(at, shown.zoom);
		void put(lat, lon);
	}

	let last: { x: number; y: number } | null = null;
	let down = { x: 0, y: 0 };
	let dragged = false;
	function press(event: PointerEvent) {
		if ((event.target as HTMLElement).closest('button, a')) return;
		(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
		last = { x: event.clientX, y: event.clientY };
		down = last;
		dragged = false;
	}
	function moved(event: PointerEvent) {
		if (!last) return;
		if (Math.hypot(event.clientX - down.x, event.clientY - down.y) > 5) dragged = true;
		pan(last.x - event.clientX, last.y - event.clientY);
		last = { x: event.clientX, y: event.clientY };
	}

	function keydown(event: KeyboardEvent) {
		const key = event.key;
		if (key === 'ArrowLeft') pan(-80, 0);
		else if (key === 'ArrowRight') pan(80, 0);
		else if (key === 'ArrowUp') pan(0, -80);
		else if (key === 'ArrowDown') pan(0, 80);
		else if (key === '+' || key === '=') zoom(1);
		else if (key === '-') zoom(-1);
		else return;
		event.preventDefault();
	}

	function open(row: Row) {
		if (openTemplate) void goto(navHref(interpolate(openTemplate, row)));
	}
</script>

<div class="space-y-2" data-part="map">
	<div class="flex items-center gap-1">
		<Button size="sm" variant="outline" aria-label="Zoom in" onclick={() => zoom(1)}>+</Button>
		<Button size="sm" variant="outline" aria-label="Zoom out" onclick={() => zoom(-1)}>−</Button>
		<Button
			size="sm"
			variant="outline"
			onclick={() => (view = places.length ? fit(places, width, HEIGHT) : null)}
		>
			Show all
		</Button>
		<Button size="sm" variant="outline" aria-pressed={asTable} onclick={() => (asTable = !asTable)}>
			Table
		</Button>
	</div>

	{#if placing}
		<div class="flex flex-wrap items-center gap-2 text-sm" role="status">
			<span>Press the map where <strong>{placing.label}</strong> stands.</span>
			<Button size="sm" variant="outline" onclick={() => put(shown.lat, shown.lon)}>
				Use the middle of the map
			</Button>
			<Button size="sm" variant="ghost" onclick={() => (placing = null)}>Cancel</Button>
		</div>
	{:else if placeFn && unplaced.length}
		<div class="flex flex-wrap items-center gap-2 text-sm">
			<span class="text-muted-foreground">Not on the map yet:</span>
			{#each unplaced as item (keyOf(item.id))}
				<Button
					size="sm"
					variant="outline"
					onclick={() => {
						asTable = false;
						placing = item;
					}}>Place {item.label}</Button
				>
			{/each}
		</div>
	{/if}

	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}

	{#if asTable}
		<div class="max-h-96 overflow-auto rounded-md border border-border">
			<table class="w-full text-sm">
				<thead class="bg-muted/70 text-left text-xs text-muted-foreground">
					<tr>
						{#each ['Place', 'Group', 'Latitude', 'Longitude'] as head (head)}
							<th class="px-3 py-2 font-medium">{head}</th>
						{/each}
					</tr>
				</thead>
				<tbody>
					{#each places as place (place.id)}
						<tr class="border-t border-border">
							<th class="px-3 py-1.5 text-left font-normal">
								{#if openTemplate}
									<button type="button" class="hover:underline" onclick={() => open(place.row)}>
										{place.label}
									</button>
								{:else}
									{place.label}
								{/if}
							</th>
							<td class="px-3 py-1.5">{place.group}</td>
							<td class="px-3 py-1.5 tabular-nums">{place.lat}</td>
							<td class="px-3 py-1.5 tabular-nums">{place.lon}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</div>
	{:else}
		<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
		<div
			class="relative {placing
				? 'cursor-crosshair'
				: 'cursor-grab'} touch-none overflow-hidden rounded-md border border-border bg-muted outline-none focus-visible:ring-2 focus-visible:ring-ring"
			style="height: {HEIGHT}px"
			bind:clientWidth={width}
			role="application"
			aria-label="Map of {places.length} places. Arrow keys move it, plus and minus zoom."
			tabindex="0"
			onpointerdown={press}
			onpointermove={moved}
			onpointerup={() => (last = null)}
			onpointercancel={() => (last = null)}
			ondblclick={() => zoom(1)}
			onclick={pressed}
			onkeydown={keydown}
		>
			{#each tiles(origin, width, HEIGHT, shown.zoom) as t (t.key)}
				<img
					src={t.src}
					alt=""
					draggable="false"
					class="absolute size-64 max-w-none select-none"
					style="left: {t.left}px; top: {t.top}px"
				/>
			{/each}
			{#each markers as marker (marker.items[0].id)}
				{@const first = marker.items[0]}
				{@const many = marker.items.length > 1}
				{@const near = many ? [] : nearOf(first.row)}
				{@const spots = ring(near.length)}
				{@const x = marker.at.x - origin.x}
				{@const y = marker.at.y - origin.y}
				{#if near.length}
					<svg class="pointer-events-none absolute inset-0 size-full" aria-hidden="true">
						{#each near as n, i (String(n.id))}
							<line
								x1={x}
								y1={y}
								x2={x + spots[i].x}
								y2={y + spots[i].y}
								stroke={nearHue(n.state)}
								stroke-width={n.kind === 'internet' ? 3 : 1.5}
							/>
						{/each}
					</svg>
					{#each near as n, i (String(n.id))}
						<a
							href={n.href ? navHref(n.href) : undefined}
							class="absolute flex size-7 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border border-border bg-background shadow"
							style="left: {x + spots[i].x}px; top: {y + spots[i].y}px"
							title="{n.name}: {nearSays(n.state)}"
							aria-label="{n.name}: {nearSays(n.state)}"
						>
							<AppIcon name={nearIcon(n.kind)} class="size-4" style="color: {nearHue(n.state)}" />
						</a>
					{/each}
				{/if}
				<button
					type="button"
					class="absolute flex -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-full border-2 border-background text-xs font-medium text-background shadow {many
						? 'size-8'
						: 'size-4'}"
					style="left: {x}px; top: {y}px; background: {colour(first.group)}"
					title={many ? `${marker.items.length} places` : first.label}
					aria-label={many ? `${marker.items.length} places, zoom in` : first.label}
					onclick={() => (many ? zoom(2, first.lat, first.lon) : open(first.row))}
				>
					{many ? marker.items.length : ''}
				</button>
			{/each}
			<span class="absolute right-0 bottom-0 bg-background/80 px-1 text-[10px]">
				© OpenStreetMap contributors
			</span>
		</div>
		{#if groups.length}
			<ul class="flex flex-wrap gap-3 text-xs">
				{#each groups as group (group)}
					<li class="flex items-center gap-1">
						<span class="size-3 rounded-full" style="background: {colour(group)}"></span>{group}
					</li>
				{/each}
			</ul>
		{/if}
	{/if}
</div>
