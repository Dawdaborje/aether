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
		layout: Extract<Layout, 'grid' | 'gallery'>;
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

	let folded = $state<Record<string, boolean>>({});
	const items = $derived(
		groupItems(
			rows.map((row, index) => ({ row, id: key(row, index) })),
			(entry) => entry.row,
			groups,
			folded
		)
	);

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

<ul
	data-part="list.cards"
	data-layout={layout}
	class={gallery
		? 'grid grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-3'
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
		{@const row = item.row.row}
		{@const id = item.row.id}
		{@const title = part(titleField, row)}
		{@const subtitle = part(card.subtitle, row)}
		{@const badge = part(card.badge, row, columnOf(card.badge ?? '')?.kind || undefined)}
		{@const picture = card.image ? (filesOf(row[card.image])[0] ?? null) : null}
		{@const legacy = card.image ? legacyImageSrc(row[card.image]) : ''}
		<li
			data-state={selected[id] ? 'selected' : undefined}
			class="group relative flex min-w-0 flex-col data-[state=selected]:border-primary overflow-hidden rounded-lg border border-border bg-card text-card-foreground shadow-xs transition-colors focus-within:ring-2 focus-within:ring-ring hover:border-ring/60"
		>
			{#if onSelection}
				<div class="absolute top-2 left-2 z-10 flex rounded-sm bg-card p-0.5">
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
							class="w-full object-cover {gallery ? 'aspect-square' : 'h-36'}"
						/>
					{:else}
						<span
							aria-hidden="true"
							class="flex w-full items-center justify-center bg-muted text-2xl font-semibold text-muted-foreground {gallery
								? 'aspect-square'
								: 'h-36'}"
						>
							{initial(row)}
						</span>
					{/if}
				{/if}
				<span
					class="flex min-w-0 flex-col gap-1 p-3 {onSelection && !card.image ? 'pl-9' : ''}"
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
					{#if !gallery}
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
					class="flex min-w-0 flex-1 cursor-pointer flex-col text-left focus-visible:outline-none"
					onclick={() => onOpen?.(row)}
				>
					{@render inner()}
				</button>
			{:else}
				<div class="flex min-w-0 flex-1 flex-col">{@render inner()}</div>
			{/if}
			{#if actions.length > 0 && onRun}
				<div class="flex justify-end border-t border-border px-2 py-1">
					<ListViewActions {actions} {row} {onRun} />
				</div>
			{/if}
		</li>
		{/if}
	{/each}
</ul>
