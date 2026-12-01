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
	data-slot="alert-dialog-footer"
	data-part="ui.alert-dialog.footer"
	class={cn(
		'cn-alert-dialog-footer -mx-4 mt-4 flex flex-col-reverse group-data-[size=sm]/alert-dialog-content:grid group-data-[size=sm]/alert-dialog-content:grid-cols-2 *:h-16 *:flex-1 *:items-start *:justify-start *:pt-4 *:pr-16 sm:flex-row',
		className
	)}
	{...restProps}
>
	{@render children?.()}
</div>
