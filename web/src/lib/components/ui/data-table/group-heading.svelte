<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import type { GroupHeadingItem } from './groups';

	let {
		item,
		folded = false,
		onToggle
	}: { item: GroupHeadingItem; folded?: boolean; onToggle: () => void } = $props();
</script>

<button
	type="button"
	class="flex w-full items-center gap-1.5 text-left text-sm font-medium"
	style="padding-left: {item.depth * 1.25}rem"
	aria-expanded={!folded}
	onclick={onToggle}
>
	<AppIcon name={folded ? 'chevron-right' : 'chevron-down'} class="size-4 shrink-0" />
	<span class="text-muted-foreground">{item.title}:</span>
	<span>{item.label}</span>
	<span class="ml-1 rounded-chip bg-muted px-1.5 text-xs text-muted-foreground">
		{item.count}
	</span>
</button>
