<script lang="ts">
	import { Handle, Position, type NodeProps } from '@xyflow/svelte';

	let { id, data }: NodeProps = $props();
	const step = $derived(
		data as {
			label: string;
			summary: string;
			error?: string;
			selected: boolean;
			pick: (id: string) => void;
		}
	);
</script>

<Handle type="target" position={Position.Top} isConnectable={false} />
<button
	type="button"
	class="nopan nodrag w-64 cursor-pointer rounded-md border bg-card p-3 text-left text-card-foreground shadow-xs aria-expanded:border-primary data-invalid:border-destructive"
	data-step={id}
	aria-expanded={step.selected}
	data-invalid={step.error ? 'true' : undefined}
	onclick={() => step.pick(id)}
>
	<span class="block text-sm font-medium">{step.label}</span>
	{#if step.summary}
		<span class="block truncate text-xs text-muted-foreground">{step.summary}</span>
	{/if}
	{#if step.error}
		<span class="block text-xs text-destructive">{step.error}</span>
	{/if}
</button>
<Handle type="source" position={Position.Bottom} isConnectable={false} />
