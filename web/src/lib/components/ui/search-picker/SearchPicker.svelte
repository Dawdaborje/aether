<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import * as Popover from '$lib/components/ui/popover';
	import type { SearchPickerItem } from './types';

	const DEFAULT_VISIBLE = 5;
	const SEARCH_VISIBLE = 50;

	let {
		items,
		value = $bindable(null as string | null),
		preferId = null,
		label = '',
		placeholder = 'Select…',
		searchPlaceholder = 'Search…',
		entityLabel = 'items',
		icon = undefined,
		clearable = false,
		creatable = false,
		creating = false,
		id = undefined,
		disabled = false,
		class: className = '',
		onchange,
		onCreate
	}: {
		items: SearchPickerItem[];
		value?: string | null;
		/** Prefer this id near the top of the default list. */
		preferId?: string | null;
		label?: string;
		placeholder?: string;
		searchPlaceholder?: string;
		/** Plural noun used in empty / overflow hints (e.g. "plugins"). */
		entityLabel?: string;
		/** An icon name (see `$lib/icons`). */
		icon?: string;
		/** Show a control to clear the selection. */
		clearable?: boolean;
		/** Offer to create a new item when the search has no exact label match. */
		creatable?: boolean;
		/** True while `onCreate` is in flight. */
		creating?: boolean;
		/** For a `<label for>` outside; that label needs the id `{id}-label`. */
		id?: string;
		disabled?: boolean;
		class?: string;
		onchange?: (id: string) => void;
		onCreate?: (query: string) => void | Promise<void>;
	} = $props();

	let open = $state(false);
	let query = $state('');

	const selected = $derived(items.find((item) => item.id === value) ?? null);

	const ranked = $derived.by(() => {
		const q = query.trim().toLowerCase();
		const matched = q
			? items.filter(
					(item) =>
						item.label.toLowerCase().includes(q) ||
						item.id.toLowerCase().includes(q) ||
						(item.sublabel?.toLowerCase().includes(q) ?? false)
				)
			: [...items];
		matched.sort((a, b) => {
			const score = (item: SearchPickerItem) =>
				(item.id === value ? 0 : 2) + (item.id === preferId ? 1 : 2);
			const byScore = score(a) - score(b);
			if (byScore !== 0) return byScore;
			return a.label.localeCompare(b.label);
		});
		return matched;
	});

	const shown = $derived(ranked.slice(0, query.trim() ? SEARCH_VISIBLE : DEFAULT_VISIBLE));
	const hiddenCount = $derived(Math.max(0, ranked.length - shown.length));
	const createQuery = $derived(query.trim());
	const canCreate = $derived(
		creatable &&
			Boolean(onCreate) &&
			createQuery.length > 0 &&
			!items.some((item) => item.label.toLowerCase() === createQuery.toLowerCase())
	);

	function pick(id: string) {
		value = id;
		open = false;
		query = '';
		onchange?.(id);
	}

	function clear() {
		value = null;
		open = false;
		query = '';
		onchange?.('');
	}

	async function createFromQuery() {
		if (!canCreate || creating || !onCreate) return;
		await onCreate(createQuery);
		open = false;
		query = '';
	}
</script>

<div class="w-full {className}" data-part="ui.search-picker">
	{#if label}
		<span class="mb-1 block text-xs text-muted-foreground">{label}</span>
	{/if}
	<!-- A popover, so the list is drawn over a dialog or a scrolling panel instead of being cut off by it. -->
	<Popover.Root
		bind:open
		onOpenChange={(next) => {
			if (!next) query = '';
		}}
	>
		<Popover.Trigger {id} {disabled}>
			{#snippet child({ props })}
				<Button
					{...props}
					aria-labelledby={id ? `${id}-label ${id}` : undefined}
					type="button"
					variant="ghost"
					class="h-10 w-full justify-between gap-2 border-0 border-b border-border-strong bg-field px-4 font-normal hover:bg-field-hover"
					aria-haspopup="listbox"
				>
					<span class="flex min-w-0 items-center gap-2">
						{#if icon}
							<AppIcon name={icon} class="size-3.5 shrink-0 text-muted-foreground" />
						{/if}
						<span class="truncate">
							{#if selected}
								{selected.label}
							{:else}
								{placeholder}
							{/if}
						</span>
					</span>
					<AppIcon name="chevrons-up-down" class="size-4 shrink-0" />
				</Button>
			{/snippet}
		</Popover.Trigger>
		<Popover.Content
			align="start"
			sideOffset={0}
			class="max-h-(--bits-popover-content-available-height) w-(--bits-popover-anchor-width) gap-0 overflow-hidden p-0"
		>
			<div class="flex min-h-0 flex-col" role="listbox" aria-label={label || entityLabel}>
				<div class="relative border-b border-border p-2">
					<AppIcon
						name="search"
						class="pointer-events-none absolute top-1/2 left-4 size-3.5 -translate-y-1/2 text-muted-foreground"
					/>
					<Input class="h-8 pl-8" placeholder={searchPlaceholder} bind:value={query} autofocus />
				</div>
				<ul class="max-h-64 min-h-0 overflow-y-auto">
					{#if clearable && value}
						<li>
							<button
								type="button"
								class="mb-1 flex min-h-10 w-full items-center px-4 py-2 text-left text-sm text-muted-foreground transition hover:bg-accent"
								onclick={clear}
							>
								Clear selection
							</button>
						</li>
					{/if}
					{#if shown.length === 0 && !canCreate}
						<li class="px-2 py-3 text-center text-sm text-muted-foreground">
							No {entityLabel} match.
						</li>
					{:else}
						{#each shown as item (item.id)}
							<li>
								<button
									type="button"
									role="option"
									aria-selected={item.id === value}
									class="flex min-h-10 w-full items-center gap-2 px-4 py-2 text-left text-sm transition hover:bg-accent"
									onclick={() => pick(item.id)}
								>
									<span class="flex min-w-0 flex-1 flex-col">
										<span class="truncate font-medium">{item.label}</span>
										{#if item.sublabel}
											<span class="truncate font-mono text-xs text-muted-foreground">
												{item.sublabel}
											</span>
										{/if}
									</span>
									{#if item.id === value}
										<AppIcon name="check" class="size-3.5 shrink-0 text-primary" />
									{/if}
								</button>
							</li>
						{/each}
					{/if}
					{#if canCreate}
						<li>
							<button
								type="button"
								class="mt-0.5 flex min-h-10 w-full items-center gap-2 px-4 py-2 text-left text-sm transition hover:bg-accent disabled:opacity-60"
								disabled={creating}
								onclick={() => void createFromQuery()}
							>
								<AppIcon name="plus" class="size-3.5 shrink-0 text-muted-foreground" />
								<span class="truncate">
									{creating ? 'Creating…' : `Create “${createQuery}”`}
								</span>
							</button>
						</li>
					{/if}
				</ul>
				{#if !query.trim() && items.length > DEFAULT_VISIBLE}
					<p class="border-t border-border px-3 py-2 text-xs text-muted-foreground">
						Showing {DEFAULT_VISIBLE} of {items.length}. Type to search.
					</p>
				{:else if query.trim() && hiddenCount > 0}
					<p class="border-t border-border px-3 py-2 text-xs text-muted-foreground">
						{hiddenCount} more match — refine your search.
					</p>
				{/if}
			</div>
		</Popover.Content>
	</Popover.Root>
</div>
