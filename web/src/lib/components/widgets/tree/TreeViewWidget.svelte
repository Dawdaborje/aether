<script lang="ts">
	import { untrack, tick } from 'svelte';
	import { goto } from '$app/navigation';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { navHref } from '$lib/components/layout/nav';
	import { argOf, getPageState, interpolate, keyOf, rowsOf, text } from '$lib/pages/pageContext.svelte';
	import { useLiveTopic } from '$lib/pages/liveTopic.svelte';
	import type { PageNode } from '$lib/dsl/types';
	import PageRenderer from '../PageRenderer.svelte';
	import { canMove, lines, parentOf, type Row, type TreeLine } from './tree';

	let { node }: { node: PageNode } = $props();

	const page = getPageState();
	const live = useLiveTopic(() => node.topic);
	const source = $derived(text(node.source));
	const move = $derived(text(node.move));
	const openTemplate = $derived(text(node.open));
	const field = $derived(text(node.parent) ?? 'parent');
	const columns = $derived((node.children ?? []).filter((c) => c.type === 'field' || c.type === 'column'));
	const names = $derived(
		columns.length
			? columns.map((c) => text(c.name) ?? text(c.field) ?? 'title')
			: [text(node.title_field) ?? 'title']
	);
	const empty = $derived((node.children ?? []).find((c) => c.type === 'empty'));

	let rows = $state<Row[] | null>(null);
	let open = $state(new Set<string>());
	let error = $state<string | null>(null);
	let focused = $state<string | null>(null);
	/** The row picked up with `m` or being dragged, waiting for its new parent. */
	let holding = $state<string | null>(null);
	let list = $state<HTMLElement | null>(null);
	let latest = 0;

	const visible = $derived(lines(rows ?? [], field, open));
	const current = $derived(visible.find((l) => l.id === focused)?.id ?? visible[0]?.id);

	/** The id a function takes: rows are tracked by their short key, the plugin needs the record's. */
	const whole = (key: string) => argOf(rows?.find((r) => keyOf(r.id) === key)?.id ?? key);

	async function fetchRows(under?: string): Promise<Row[] | null> {
		const result = await page!.call(source!, under ? { ...page!.args, under: whole(under) } : page!.args);
		error = result.ok ? null : (result.error ?? 'The records could not be loaded.');
		return result.ok ? (rowsOf(result.data) as Row[]) : null;
	}

	function merge(into: Row[], more: Row[]): Row[] {
		const byId = new Map(into.map((r) => [keyOf(r.id), r]));
		for (const r of more) byId.set(keyOf(r.id), r);
		return [...byId.values()];
	}

	async function load() {
		const now = ++latest;
		if (!source || !page) {
			rows = [];
			return;
		}
		const top = await fetchRows();
		if (now !== latest || !top) {
			rows ??= [];
			return;
		}
		// Branches opened earlier are fetched again, so a change under them shows.
		let all = top;
		for (const id of open) {
			if (all.some((r) => keyOf(r.id) === id && r.has_children === true)) {
				all = merge(all, (await fetchRows(id)) ?? []);
			}
		}
		if (now === latest) rows = all;
	}

	$effect(() => {
		void [page?.plugin, page?.tick, live.n, source];
		untrack(() => void load());
	});

	async function toggle(line: TreeLine) {
		if (!line.branch) return;
		const next = new Set(open);
		if (line.open) next.delete(line.id);
		else next.add(line.id);
		open = next;
		const loaded = rows?.some((r) => parentOf(r, field) === line.id);
		if (!line.open && !loaded) rows = merge(rows ?? [], (await fetchRows(line.id)) ?? []);
	}

	async function drop(target: string | null) {
		const id = holding;
		holding = null;
		if (!id || !move || !canMove(rows ?? [], field, id, target)) return;
		const result = await page!.call(move, {
			...page!.params,
			id: whole(id),
			[field]: target === null ? null : whole(target)
		});
		if (!result.ok) {
			error = result.error ?? 'The record could not be moved.';
			return;
		}
		if (target) open = new Set([...open, target]);
		await load();
	}

	function openRow(line: TreeLine) {
		if (openTemplate) void goto(navHref(interpolate(openTemplate, line.row)));
		else void toggle(line);
	}

	async function focus(id: string | null | undefined) {
		if (!id) return;
		focused = id;
		await tick();
		list?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)?.focus();
	}

	function keydown(event: KeyboardEvent, line: TreeLine, index: number) {
		const key = event.key;
		if (key === 'ArrowDown') void focus(visible[index + 1]?.id);
		else if (key === 'ArrowUp') void focus(visible[index - 1]?.id);
		else if (key === 'Home') void focus(visible[0]?.id);
		else if (key === 'End') void focus(visible.at(-1)?.id);
		else if (key === 'ArrowRight') {
			if (line.branch && !line.open) void toggle(line);
			else if (line.open) void focus(visible[index + 1]?.id);
		} else if (key === 'ArrowLeft') {
			if (line.open) void toggle(line);
			else void focus(line.parent);
		} else if (key === 'm' && move) holding = line.id;
		else if (key === 'Escape') holding = null;
		else if (key === 'Enter' && holding) void drop(event.shiftKey ? null : line.id);
		else if (key === 'Enter' || key === ' ') openRow(line);
		else return;
		event.preventDefault();
	}
</script>

<div class="space-y-2" data-part="tree">
	{#if error}
		<p class="text-sm text-destructive" role="alert">{error}</p>
	{/if}
	{#if rows === null}
		<Skeleton class="h-64 w-full" />
	{:else if rows.length === 0 && empty}
		<PageRenderer node={empty} />
	{:else}
		{#if move}
			<p class="text-xs text-muted-foreground" aria-live="polite">
				{holding
					? 'Press Enter on the new parent, Shift+Enter for the top level, or Escape.'
					: 'Drag a row onto its new parent, or press M on it.'}
			</p>
		{/if}
		<ul role="tree" class="rounded-md border border-border py-1" bind:this={list}>
			{#each visible as line, index (line.id)}
				<li
					role="treeitem"
					data-id={line.id}
					tabindex={line.id === current ? 0 : -1}
					aria-level={line.depth + 1}
					aria-expanded={line.branch ? line.open : undefined}
					aria-selected={line.id === holding}
					draggable={Boolean(move)}
					class="flex cursor-pointer items-center gap-2 px-2 py-1 text-sm outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring {line.id ===
					holding
						? 'opacity-50'
						: ''}"
					style="padding-left: {line.depth * 1.25 + 0.5}rem"
					onclick={() => {
						focused = line.id;
						openRow(line);
					}}
					onkeydown={(e) => keydown(e, line, index)}
					ondragstart={() => (holding = line.id)}
					ondragend={() => (holding = null)}
					ondragover={(e) => holding && e.preventDefault()}
					ondrop={(e) => {
						e.preventDefault();
						void drop(line.id);
					}}
				>
					<!-- The arrow keys do this for the keyboard. -->
					<button
						type="button"
						tabindex="-1"
						class="flex size-4 shrink-0 items-center justify-center {line.branch ? '' : 'invisible'}"
						aria-label={line.open ? 'Collapse' : 'Expand'}
						onclick={(e) => {
							e.stopPropagation();
							void toggle(line);
						}}
					>
						<AppIcon name="chevron-right" class="size-4 {line.open ? 'rotate-90' : ''}" />
					</button>
					{#each names as name, i (name)}
						<span class={i === 0 ? 'min-w-0 flex-1 truncate' : 'shrink-0 text-muted-foreground'}>
							{String(line.row[name] ?? '')}
						</span>
					{/each}
				</li>
			{/each}
		</ul>
		{#if move && holding}
			<div
				role="presentation"
				class="rounded-md border border-dashed border-border p-2 text-center text-xs text-muted-foreground"
				ondragover={(e) => e.preventDefault()}
				ondrop={(e) => {
					e.preventDefault();
					void drop(null);
				}}
			>
				Drop here for the top level
			</div>
		{/if}
	{/if}
</div>
