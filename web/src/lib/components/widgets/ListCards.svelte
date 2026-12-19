<script lang="ts">
	import DataTableCheckbox from '$lib/components/ui/data-table/data-table-checkbox.svelte';
	import GroupHeading from '$lib/components/ui/data-table/group-heading.svelte';
	import { groupItems, type Groups } from '$lib/components/ui/data-table/groups';
	import type { PageNode } from '$lib/dsl/types';
	import { filesOf, legacyImageSrc } from '$lib/media/api';
	import MediaImage from '$lib/media/MediaImage.svelte';
	import { CARD_FIELDS, type CardSpec, type Layout } from '$lib/search/layouts';
	import ListViewActions from './ListViewActions.svelte';
	import ListViewCell from './ListViewCell.svelte';

	/** A column of the list, which says how a field of its model is shown. */
	type Column = {
		field: string;
		label: string;
		kind: string;
		labels: Record<string, string>;
		target: string | null;
	};
	type Row = Record<string, unknown>;

	let {
		rows,
		columns,
		cardColumns = [],
		titleField: wantedTitle,
		card,
		layout,
		titles = {},
		titlesReady = true,
		actions = [],
		clickable = false,
		onOpen,
		onRun,
		groups,
		selected = {},
		onSelection
	}: {
		rows: Row[];
		columns: Column[];
		/** Fields only the card shows, typed by the model. */
		cardColumns?: Column[];
		/** The heading field; left out, the first column. */
		titleField?: string;
		card: CardSpec;
		layout: Exclude<Layout, 'table' | 'rows'>;
		/** Titles of the records a link field points at, by field and id. */
		titles?: Record<string, Record<string, string>>;
		/** Until the titles are asked for, a link shows nothing rather than an id. */
		titlesReady?: boolean;
		actions?: PageNode[];
		clickable?: boolean;
		onOpen?: (row: Row) => void;
		onRun?: (action: PageNode, row: Row) => void;
		/** Headings over rows that are already in group order. */
		groups?: Groups<Row>;
		/** Selected rows by id, shared with the table. */
		selected?: Record<string, boolean>;
		/** Given, each card has a checkbox. */
		onSelection?: (next: Record<string, boolean>) => void;
	} = $props();

	const gallery = $derived(layout === 'gallery');
	// The card's own come first: without declared columns, `columns` are untyped guesses from the rows.
	const columnOf = (field: string) =>
		cardColumns.find((column) => column.field === field) ??
		columns.find((column) => column.field === field);

	/** How to show one field of a row: the column's own way when the list declares it, else as text. */
	function part(field: string | undefined, row: Row, kind?: string) {
		if (!field) return null;
		const column = columnOf(field);
		const value = column?.target && !titlesReady ? undefined : row[field];
		return {
			label: column?.label ?? field.replaceAll('_', ' '),
			value,
			kind: kind ?? column?.kind ?? '',
			labels: { ...column?.labels, ...titles[field] }
		};
	}

	const titleField = $derived(wantedTitle ?? columns[0]?.field);
	const extra = $derived((card.fields ?? []).slice(0, CARD_FIELDS));

	function initial(row: Row): string {
		const shown = part(titleField, row);
		const text = shown ? (shown.labels[String(shown.value)] ?? String(shown.value ?? '')) : '';
		return text.trim().charAt(0).toUpperCase() || '·';
	}

	function key(row: Row, index: number): string {
		return String(row.id ?? index);
	}

	const list = $derived(layout === 'list');
	const feed = $derived(layout === 'feed');
	const board = $derived(layout === 'board');
	const entries = $derived(rows.map((row, index) => ({ row, id: key(row, index) })));

	const time = (row: Row) => Date.parse(String(row[card.date ?? ''] ?? '')) || 0;
	const day = (row: Row) => (time(row) ? new Date(time(row)).toLocaleDateString() : 'No date');

	let folded = $state<Record<string, boolean>>({});
	// A timeline is the rows newest first under a heading per day, whatever else the list groups by.
	const items = $derived(
		layout === 'timeline'
			? groupItems(
					[...entries].sort((a, b) => time(b.row) - time(a.row)),
					(entry) => entry.row,
					{
						fields: ['date'],
						title: () => columnOf(card.date ?? '')?.label ?? 'Date',
						value: day
					},
					folded
				)
			: groupItems(entries, (entry) => entry.row, groups, folded)
	);

	/** A column per badge value, in the order of the field's options; records without one come last. */
	// shortcut: a paged list's board holds the page's records only; a `kanban` view is for working a board.
	const lanes = $derived.by(() => {
		if (!board) return [];
		const labels = { ...columnOf(card.badge ?? '')?.labels, ...titles[card.badge ?? ''] };
		const order = Object.keys(labels);
		const found = new Map<string, typeof entries>();
		for (const entry of entries) {
			const value = String(entry.row[card.badge ?? ''] ?? '');
			found.set(value, [...(found.get(value) ?? []), entry]);
		}
		const rank = (value: string) =>
			value === '' ? order.length + 1 : order.includes(value) ? order.indexOf(value) : order.length;
		return [...found]
			.sort(([a], [b]) => rank(a) - rank(b))
			.map(([value, records]) => ({ value, label: labels[value] ?? (value || 'None'), records }));
	});

	const picked = $derived(rows.filter((row, index) => selected[key(row, index)]).length);
	const allPicked = $derived(rows.length > 0 && picked === rows.length);
	function selectAll(value: boolean) {
		onSelection?.(value ? Object.fromEntries(rows.map((row, i) => [key(row, i), true])) : {});
	}
	function select(id: string, value: boolean) {
		const next = { ...selected };
		if (value) next[id] = true;
		else delete next[id];
		onSelection?.(next);
	}
</script>

{#if onSelection && rows.length > 0}
	<div class="flex items-center gap-2 text-sm text-muted-foreground">
		<DataTableCheckbox
			checked={allPicked}
			indeterminate={picked > 0 && !allPicked}
			onCheckedChange={selectAll}
			aria-label="Select all"
		/>
		<span aria-hidden="true">Select all</span>
	</div>
{/if}

{#snippet entry(row: Row, id: string)}
		{@const title = part(titleField, row)}
		{@const subtitle = part(card.subtitle, row)}
		{@const badge = part(card.badge, row, columnOf(card.badge ?? '')?.kind || undefined)}
		{@const picture = card.image ? (filesOf(row[card.image])[0] ?? null) : null}
		{@const legacy = card.image ? legacyImageSrc(row[card.image]) : ''}
		<li
			data-state={selected[id] ? 'selected' : undefined}
			class="group relative flex min-w-0 {list
				? 'flex-row items-center'
				: 'flex-col'} data-[state=selected]:border-primary overflow-hidden rounded-lg border border-border bg-card text-card-foreground shadow-xs transition-colors focus-within:ring-2 focus-within:ring-ring hover:border-ring/60"
		>
			{#if onSelection}
				<div class="z-10 flex rounded-sm bg-card p-0.5 {list ? 'ml-2' : 'absolute top-2 left-2'}">
					<DataTableCheckbox
						checked={selected[id] === true}
						onCheckedChange={(value) => select(id, value)}
						aria-label="Select card"
					/>
				</div>
			{/if}
			{#snippet inner()}
				{#if card.image}
					{#if picture || legacy}
						<MediaImage
							file={picture}
							{legacy}
							alt=""
							class="object-cover {list
								? 'm-2 size-12 shrink-0 rounded-md'
								: `w-full ${gallery ? 'aspect-square' : feed ? 'h-56' : 'h-36'}`}"
						/>
					{:else}
						<span
							aria-hidden="true"
							class="flex items-center justify-center bg-muted font-semibold text-muted-foreground {list
								? 'm-2 size-12 shrink-0 rounded-md text-base'
								: `w-full text-2xl ${gallery ? 'aspect-square' : feed ? 'h-56' : 'h-36'}`}"
						>
							{initial(row)}
						</span>
					{/if}
				{/if}
				<span
					class="flex min-w-0 flex-1 flex-col gap-1 p-3 {onSelection && !card.image && !list
						? 'pl-9'
						: ''}"
				>
					<span class="flex items-start justify-between gap-2">
						<span class="min-w-0 truncate text-sm font-medium">
							{#if title}
								<ListViewCell value={title.value} kind={title.kind} labels={title.labels} />
							{/if}
						</span>
						{#if badge && !gallery}
							<span class="shrink-0">
								<ListViewCell
									value={badge.value}
									kind={badge.kind || 'badge'}
									labels={badge.labels}
								/>
							</span>
						{/if}
					</span>
					{#if subtitle}
						<span class="truncate text-xs text-muted-foreground">
							<ListViewCell value={subtitle.value} kind={subtitle.kind} labels={subtitle.labels} />
						</span>
					{/if}
					{#if !gallery && !list}
						{#each extra as field (field)}
							{@const shown = part(field, row)}
							{#if shown && shown.value !== null && shown.value !== undefined && shown.value !== ''}
								<span class="flex min-w-0 items-baseline justify-between gap-2 text-xs">
									<span class="shrink-0 text-muted-foreground">{shown.label}</span>
									<span class="min-w-0 truncate">
										<ListViewCell
											value={shown.value}
											kind={shown.kind}
											labels={shown.labels}
											zoomable={!clickable}
										/>
									</span>
								</span>
							{/if}
						{/each}
					{/if}
				</span>
			{/snippet}
			{#if clickable}
				<button
					type="button"
					class="flex min-w-0 flex-1 cursor-pointer {list
						? 'flex-row items-center'
						: 'flex-col'} text-left focus-visible:outline-none"
					onclick={() => onOpen?.(row)}
				>
					{@render inner()}
				</button>
			{:else}
				<div class="flex min-w-0 flex-1 {list ? 'flex-row items-center' : 'flex-col'}">
					{@render inner()}
				</div>
			{/if}
			{#if actions.length > 0 && onRun}
				<div class="flex justify-end px-2 py-1 {list ? '' : 'border-t border-border'}">
					<ListViewActions {actions} {row} {onRun} compact />
				</div>
			{/if}
		</li>
{/snippet}

{#if board}
	<div data-part="list.cards" data-layout={layout} class="flex items-start gap-3 overflow-x-auto pb-2">
		{#each lanes as lane (lane.value)}
			<section class="flex w-64 shrink-0 flex-col gap-2 rounded-lg bg-muted/40 p-2">
				<h3 class="px-1 text-sm font-medium">
					{lane.label}
					<span class="text-muted-foreground">({lane.records.length})</span>
				</h3>
				<ul class="flex flex-col gap-2">
					{#each lane.records as record (record.id)}
						{@render entry(record.row, record.id)}
					{/each}
				</ul>
			</section>
		{/each}
	</div>
{:else}
	<ul
		data-part="list.cards"
		data-layout={layout}
		class={gallery
			? 'grid grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-3'
			: list
				? 'flex flex-col gap-1.5'
				: feed
					? 'mx-auto flex w-full max-w-2xl flex-col gap-3'
					: layout === 'timeline'
						? 'ml-2 flex flex-col gap-2 border-l-2 border-border pl-4'
						: 'grid grid-cols-[repeat(auto-fill,minmax(15rem,1fr))] gap-3'}
	>
		{#each items as item (item.kind === 'heading' ? `g:${item.id}` : `r:${item.row.id}`)}
			{#if item.kind === 'heading'}
				<li data-part="list.group" class="col-span-full rounded-md bg-muted/40 px-2 py-1.5">
					<GroupHeading
						{item}
						folded={folded[item.id]}
						onToggle={() => (folded = { ...folded, [item.id]: !folded[item.id] })}
					/>
				</li>
			{:else}
				{@render entry(item.row.row, item.row.id)}
			{/if}
		{/each}
	</ul>
{/if}
