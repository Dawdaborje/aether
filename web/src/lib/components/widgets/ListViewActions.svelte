<script lang="ts">
	import type { PageNode } from '$lib/dsl/types';
	import { Button } from '$lib/components/ui/button';
	import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
	import AppIcon from '$lib/icons/AppIcon.svelte';

	let {
		actions,
		row,
		onRun,
		compact = false
	}: {
		actions: PageNode[];
		row: Record<string, unknown>;
		onRun: (action: PageNode, row: Record<string, unknown>) => void;
		/** Where room is short, as on a card: two or more actions go into one menu. */
		compact?: boolean;
	} = $props();

	/**
	 * A condition on the row: `field` is true when the row's field is set (not false, empty or
	 * missing), `!field` when it is not. Several, separated by commas, are an OR.
	 * Used by `<action disabled_when="is_default">` and `hidden_when`.
	 */
	function holds(rule: unknown): boolean {
		if (typeof rule !== 'string' || !rule.trim()) return false;
		return rule.split(',').some((part) => {
			const term = part.trim();
			if (!term) return false;
			const negate = term.startsWith('!');
			const field = negate ? term.slice(1).trim() : term;
			const value = row[field];
			const set =
				value !== undefined && value !== null && value !== false && value !== '' && value !== 0;
			return negate ? !set : set;
		});
	}

	const rule = (action: PageNode, snake: string, camel: string) =>
		(action as Record<string, unknown>)[snake] ?? (action as Record<string, unknown>)[camel];

	const visible = $derived(
		actions.filter((action) => !holds(rule(action, 'hidden_when', 'hiddenWhen')))
	);
</script>

{#snippet label(action: PageNode)}
	{String(action.label ?? action.name ?? 'Action')}
{/snippet}

<div class="flex justify-end gap-1">
	{#if compact && visible.length > 1}
		<DropdownMenu.Root>
			<DropdownMenu.Trigger>
				{#snippet child({ props })}
					<Button {...props} size="sm" variant="ghost" aria-label="Actions">
						<AppIcon name="more-horizontal" class="size-4" />
					</Button>
				{/snippet}
			</DropdownMenu.Trigger>
			<DropdownMenu.Content align="end">
				{#each visible as action (action.name ?? action.function)}
					<DropdownMenu.Item
						variant={action.danger ? 'destructive' : 'default'}
						disabled={holds(rule(action, 'disabled_when', 'disabledWhen'))}
						onSelect={() => onRun(action, row)}
					>
						{@render label(action)}
					</DropdownMenu.Item>
				{/each}
			</DropdownMenu.Content>
		</DropdownMenu.Root>
	{:else}
		{#each visible as action (action.name ?? action.function)}
			<Button
				size="sm"
				variant={action.danger ? 'destructive' : 'outline'}
				disabled={holds(rule(action, 'disabled_when', 'disabledWhen'))}
				onclick={(event: MouseEvent) => {
					event.stopPropagation();
					onRun(action, row);
				}}
			>
				{@render label(action)}
			</Button>
		{/each}
	{/if}
</div>
