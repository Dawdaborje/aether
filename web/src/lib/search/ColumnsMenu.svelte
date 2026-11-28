<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Button } from '$lib/components/ui/button';
	import * as Popover from '$lib/components/ui/popover';
	import type { ColumnChoice, PageChrome } from '$lib/pages/pageChrome.svelte';
	import { uiPrefs } from '$lib/theme/uiPrefs.svelte';
	import { choiceFor, columnsPrefKey } from './columns';

	/**
	 * Show, hide and reorder the primary list's columns. The choice is the person's own for the
	 * model (kept with their preferences) until a saved view sets another.
	 */
	let { chrome, model }: { chrome: PageChrome; model: string } = $props();

	let open = $state(false);
	const entries = $derived(choiceFor(chrome.columnOptions, chrome.columns));
	const labels = $derived(
		Object.fromEntries(chrome.columnOptions.map((option) => [option.field, option.label]))
	);
	const visibleCount = $derived(entries.filter((entry) => entry.visible).length);

	function save(next: ColumnChoice[] | null) {
		chrome.setColumns(next);
		uiPrefs.set(columnsPrefKey(model), next);
	}

	function toggle(field: string) {
		save(
			entries.map((entry) =>
				entry.field === field ? { ...entry, visible: !entry.visible } : entry
			)
		);
	}

	function move(index: number, step: -1 | 1) {
		const target = index + step;
		if (target < 0 || target >= entries.length) return;
		const next = [...entries];
		[next[index], next[target]] = [next[target], next[index]];
		save(next);
	}
</script>

<Popover.Root bind:open>
	<Popover.Trigger>
		{#snippet child({ props })}
			<Button variant="ghost" size="sm" title="Columns" aria-label="Choose columns" {...props}>
				<AppIcon name="table" class="size-4" />
			</Button>
		{/snippet}
	</Popover.Trigger>
	<Popover.Content class="w-64 space-y-2 p-3" align="end">
		<p class="text-xs font-medium text-muted-foreground">Columns</p>
		<ul class="max-h-72 space-y-0.5 overflow-y-auto">
			{#each entries as entry, index (entry.field)}
				<li class="flex items-center gap-1">
					<label
						class="flex min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-md px-2 py-1 text-sm hover:bg-muted"
					>
						<input
							type="checkbox"
							class="size-4 accent-primary"
							checked={entry.visible}
							disabled={entry.visible && visibleCount === 1}
							onchange={() => toggle(entry.field)}
						/>
						<span class="truncate">{labels[entry.field] ?? entry.field}</span>
					</label>
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label={`Move ${labels[entry.field] ?? entry.field} up`}
						disabled={index === 0}
						onclick={() => move(index, -1)}>↑</Button
					>
					<Button
						variant="ghost"
						size="icon-xs"
						aria-label={`Move ${labels[entry.field] ?? entry.field} down`}
						disabled={index === entries.length - 1}
						onclick={() => move(index, 1)}>↓</Button
					>
				</li>
			{/each}
		</ul>
		{#if chrome.columns}
			<div class="border-t border-border pt-2">
				<Button variant="ghost" size="sm" class="w-full" onclick={() => save(null)}>
					Back to the page's columns
				</Button>
			</div>
		{/if}
	</Popover.Content>
</Popover.Root>
