<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import type { Layout } from '$lib/search/layouts';

	let {
		offered,
		value,
		onChange
	}: { offered: Layout[]; value: Layout; onChange: (layout: Layout) => void } = $props();

	const META: Record<Layout, { label: string; icon: string }> = {
		table: { label: 'Table', icon: 'table' },
		rows: { label: 'Compact rows', icon: 'list' },
		grid: { label: 'Grid of cards', icon: 'layout-grid' },
		gallery: { label: 'Gallery', icon: 'image' },
		list: { label: 'List', icon: 'list-checks' },
		feed: { label: 'Feed', icon: 'newspaper' },
		board: { label: 'Board', icon: 'kanban' },
		timeline: { label: 'Timeline', icon: 'history' }
	};
</script>

{#if offered.length > 1}
	<div
		role="radiogroup"
		aria-label="Layout"
		data-part="list.layout"
		class="inline-flex items-center rounded-md border border-border p-0.5"
	>
		{#each offered as layout (layout)}
			<button
				type="button"
				role="radio"
				aria-checked={value === layout}
				aria-label={META[layout].label}
				title={META[layout].label}
				class="inline-flex size-7 items-center justify-center rounded-sm text-muted-foreground transition-colors hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none {value ===
				layout
					? 'bg-accent text-accent-foreground'
					: ''}"
				onclick={() => onChange(layout)}
			>
				<AppIcon name={META[layout].icon} class="size-4" />
			</button>
		{/each}
	</div>
{/if}
