<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import * as Table from '$lib/components/ui/table';
	import { formatMs, rowName, sortRows, type FigureRow, type SortKey } from '$lib/requests/api';

	let {
		rows,
		nameLabel,
		countLabel = 'Requests',
		commands = false
	}: {
		rows: FigureRow[];
		nameLabel: string;
		countLabel?: string;
		/** Database commands: they have no database share and no refusals of their own. */
		commands?: boolean;
	} = $props();

	const FIRST = 50;
	let sort = $state<SortKey>('count');
	let all = $state(false);

	const columns = $derived<{ key: SortKey; label: string }[]>([
		{ key: 'name', label: nameLabel },
		{ key: 'count', label: countLabel },
		{ key: 'average_ms', label: 'Average' },
		{ key: 'p95_ms', label: '95% within' },
		{ key: 'max_ms', label: 'Slowest' },
		...(commands
			? []
			: [
					{ key: 'database_ms' as const, label: 'Database' },
					{ key: 'refused' as const, label: 'Refused' }
				]),
		{ key: 'errors', label: commands ? 'Failed' : 'Errors' }
	]);
	const sorted = $derived(sortRows(rows, sort));
	const shown = $derived(all ? sorted : sorted.slice(0, FIRST));

	function cell(row: FigureRow, key: SortKey): string {
		if (key === 'name') return rowName(row.name, row.label);
		if (key.endsWith('_ms')) return formatMs(row[key]);
		return (row[key] ?? 0).toLocaleString();
	}
</script>

{#if rows.length === 0}
	<p class="py-8 text-center text-sm text-muted-foreground">Nothing in this period yet.</p>
{:else}
	<Table.Root>
		<Table.Header>
			<Table.Row>
				{#each columns as column (column.key)}
					<Table.Head
						class={column.key === 'name' ? '' : 'text-right'}
						aria-sort={sort !== column.key
							? 'none'
							: column.key === 'name'
								? 'ascending'
								: 'descending'}
					>
						<button
							type="button"
							class="hover:text-foreground {sort === column.key
								? 'font-semibold text-foreground underline underline-offset-4'
								: ''}"
							onclick={() => (sort = column.key)}
						>
							{column.label}
						</button>
					</Table.Head>
				{/each}
			</Table.Row>
		</Table.Header>
		<Table.Body>
			{#each shown as row (row.name)}
				<Table.Row>
					{#each columns as column (column.key)}
						<Table.Cell
							class={column.key === 'name'
								? 'max-w-md min-w-48 break-words whitespace-normal'
								: `text-right tabular-nums ${column.key === 'errors' && row.errors > 0 ? 'font-medium text-destructive' : ''}`}
						>
							{cell(row, column.key)}
						</Table.Cell>
					{/each}
				</Table.Row>
			{/each}
		</Table.Body>
	</Table.Root>
	{#if sorted.length > FIRST}
		<div class="flex items-center justify-between gap-3 pt-3 text-xs text-muted-foreground">
			<span>Showing {shown.length} of {sorted.length}</span>
			<Button size="sm" variant="outline" onclick={() => (all = !all)}>
				{all ? 'Show fewer' : 'Show all'}
			</Button>
		</div>
	{/if}
{/if}
