<script lang="ts" generics="TData">
	import type { Table as TanStackTable } from '@tanstack/table-core';
	import * as Table from '$lib/components/ui/table/index.js';
	import { cn } from '$lib/utils.js';
	import FlexRender from './flex-render.svelte';
	import GroupHeading from './group-heading.svelte';
	import { groupItems, type Groups } from './groups';

	let {
		table,
		onRowClick,
		rowClass,
		groups,
		class: className
	}: {
		table: TanStackTable<TData>;
		onRowClick?: (row: TData) => void;
		/** Extra classes for a body row (e.g. cursor when clickable). */
		rowClass?: (row: TData) => string | undefined;
		/** Headings over rows that are already in group order. */
		groups?: Groups<TData>;
		class?: string;
	} = $props();

	let folded = $state<Record<string, boolean>>({});
	const visible = $derived(
		groupItems(table.getRowModel().rows, (row) => row.original, groups, folded)
	);
</script>

<div
	data-part="list.table"
	class={cn('overflow-x-auto rounded-card bg-card', className)}
>
	<Table.Root>
		<Table.Header>
			{#each table.getHeaderGroups() as headerGroup (headerGroup.id)}
				<Table.Row>
					{#each headerGroup.headers as header (header.id)}
						<Table.Head
							class={header.id === 'select'
								? 'w-10'
								: header.id === 'actions'
									? 'w-[1%] text-right'
									: undefined}
						>
							{#if header.id === 'actions'}
								<span class="sr-only">Actions</span>
							{:else if !header.isPlaceholder}
								<FlexRender
									content={header.column.columnDef.header}
									context={header.getContext()}
								/>
							{/if}
						</Table.Head>
					{/each}
				</Table.Row>
			{/each}
		</Table.Header>
		<Table.Body>
			{#each visible as item (item.kind === 'heading' ? `g:${item.id}` : item.row.id)}
				{#if item.kind === 'heading'}
					<Table.Row data-part="list.group" class="bg-muted/40 hover:bg-muted/40">
						<Table.Cell colspan={table.getVisibleLeafColumns().length} class="py-1.5">
							<GroupHeading
								{item}
								folded={folded[item.id]}
								onToggle={() => (folded = { ...folded, [item.id]: !folded[item.id] })}
							/>
						</Table.Cell>
					</Table.Row>
				{:else}
					{@const row = item.row}
					<Table.Row
						data-part="list.row"
						data-state={row.getIsSelected() ? 'selected' : undefined}
						class={cn(
							onRowClick && !rowClass ? 'cursor-pointer' : undefined,
							rowClass?.(row.original)
						)}
						tabindex={onRowClick ? 0 : undefined}
						onclick={() => onRowClick?.(row.original)}
						onkeydown={(event) => {
							if (!onRowClick) return;
							if (event.key === 'Enter' || event.key === ' ') {
								event.preventDefault();
								onRowClick(row.original);
							}
						}}
					>
						{#each row.getVisibleCells() as cell (cell.id)}
							<Table.Cell class={cell.column.id === 'actions' ? 'text-right' : undefined}>
								<FlexRender content={cell.column.columnDef.cell} context={cell.getContext()} />
							</Table.Cell>
						{/each}
					</Table.Row>
				{/if}
			{/each}
		</Table.Body>
	</Table.Root>
</div>
