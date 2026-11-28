<script lang="ts">
	import { cn, type WithElementRef } from '$lib/utils.js';
	import type { HTMLAttributes } from 'svelte/elements';

	let {
		ref = $bindable(null),
		class: className,
		children,
		...restProps
	}: WithElementRef<HTMLAttributes<HTMLDivElement>> = $props();
</script>

<div
	bind:this={ref}
	data-slot="field-title"
	data-part="ui.field.title"
	class={cn(
		'flex w-fit items-center gap-2 type-caption group-data-[disabled=true]/field:opacity-50 in-data-[slot=field-label]:font-semibold',
		className
	)}
	{...restProps}
>
	{@render children?.()}
</div>
