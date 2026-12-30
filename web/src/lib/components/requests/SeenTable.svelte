<script lang="ts">
	import { orgStore } from '$lib/org/orgStore.svelte';
	import * as Table from '$lib/components/ui/table';
	import { formatMs, rowName, type SeenRequest } from '$lib/requests/api';

	let { rows, failures = false }: { rows: SeenRequest[]; failures?: boolean } = $props();
</script>

{#if rows.length === 0}
	<p class="py-8 text-center text-sm text-muted-foreground">
		{failures ? 'Nothing failed in this period.' : 'Nothing in this period yet.'}
	</p>
{:else}
	<Table.Root>
		<Table.Header>
			<Table.Row>
				<Table.Head>When</Table.Head>
				<Table.Head>{failures ? 'What failed' : 'Request'}</Table.Head>
				<Table.Head>Who</Table.Head>
				<Table.Head class="text-right">Answer</Table.Head>
				<Table.Head class="text-right">Time</Table.Head>
				<Table.Head class="text-right">Database</Table.Head>
			</Table.Row>
		</Table.Header>
		<Table.Body>
			{#each rows as row, i (`${row.request_id}:${i}`)}
				<Table.Row>
					<Table.Cell class="align-top whitespace-nowrap tabular-nums">
						{new Date(row.at * 1000).toLocaleString()}
					</Table.Cell>
					<Table.Cell class="max-w-xl min-w-64 align-top break-words whitespace-normal">
						<span class="font-medium">{row.method} {rowName(row.route)}</span>
						{#if row.cause}
							<span class="block text-xs text-destructive">{row.cause}</span>
						{/if}
						<!-- The same id is in the server log and the audit log. -->
						<span class="block font-mono text-xs text-muted-foreground select-all">
							{row.request_id}
						</span>
					</Table.Cell>
					<Table.Cell class="align-top">
						{row.status === 0 ? 'Background job' : rowName(row.user)}
						{#if row.org && !orgStore.isSingle}
							<span class="block text-xs text-muted-foreground">{row.org}</span>
						{/if}
					</Table.Cell>
					<Table.Cell class="text-right align-top tabular-nums">{row.status || '–'}</Table.Cell>
					<Table.Cell class="text-right align-top tabular-nums">
						{row.status === 0 ? '–' : formatMs(row.ms)}
					</Table.Cell>
					<Table.Cell class="text-right align-top tabular-nums">
						{row.status === 0 ? '–' : formatMs(row.db_ms)}
					</Table.Cell>
				</Table.Row>
			{/each}
		</Table.Body>
	</Table.Root>
{/if}
