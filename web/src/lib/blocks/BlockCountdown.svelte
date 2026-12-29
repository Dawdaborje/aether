<script lang="ts">
	import { formatValue } from './safe';
	import type { Block } from './tree';

	/** Counts down from `seconds`, by the server's clock: a phone's own can be wrong. Nothing is left of it at the end. */
	let { block }: { block: Block } = $props();

	let left = $state(0);
	$effect(() => {
		const end = performance.now() + (Number(block.seconds) || 0) * 1000;
		const look = () => (left = Math.max(0, Math.round((end - performance.now()) / 1000)));
		look();
		const timer = setInterval(look, 1000);
		return () => clearInterval(timer);
	});
</script>

{#if left > 0}
	<p role="timer">
		{typeof block.text === 'string' ? block.text : ''}
		<strong>{formatValue(String(left), 'duration')}</strong>
	</p>
{/if}

<style>
	p {
		margin: 0;
		text-align: center;
	}
	strong {
		font-variant-numeric: tabular-nums;
	}
</style>
