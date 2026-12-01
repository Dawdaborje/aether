<script lang="ts">
	import { Tooltip } from 'layerchart';
</script>

<!-- The text that `hover()` in marks.ts handed to the chart's manual tooltip. -->
<Tooltip.Root variant="none">
	{#snippet children({ data })}
		<div
			class="rounded-tooltip border border-border/50 bg-background px-2.5 py-1.5 text-xs shadow-xl"
		>
			{(data as { tip?: string })?.tip}
		</div>
	{/snippet}
</Tooltip.Root>
